//! The search: finds the best move by looking ahead.
//!
//! Main ideas, roughly in order of importance:
//! * Negamax alpha-beta with principal variation search (PVS).
//! * Iterative deepening: search 1 move deep, then 2, then 3... until time runs out.
//! * Quiescence search: at the end of the line keep looking at captures, so the
//!   engine never stops in the middle of an exchange.
//! * Transposition table: remembers positions already searched.
//! * Move ordering: best move from the table, good captures, killer moves, history.
//! * Pruning/reductions: null move, reverse futility, futility, late move
//!   pruning and late move reductions (LMR), plus check extensions.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::board::Board;
use crate::eval::evaluate;
use crate::movegen::{generate, MoveList, MAX_MOVES};
use crate::tt::*;
use crate::types::*;

pub const INF: i32 = 32_000;
pub const MATE: i32 = 31_000;
/// Scores beyond this are "mate in N".
pub const MATE_BOUND: i32 = MATE - 1_000;
pub const MAX_PLY: usize = 128;
const MAX_DEPTH: i32 = 100;
/// Safety margin for talking to the GUI, in milliseconds.
const MOVE_OVERHEAD_MS: u64 = 30;

/// Piece values used by static exchange evaluation and move ordering.
const SEE_VALUE: [i32; 6] = [100, 320, 330, 500, 900, 20_000];

#[derive(Clone, Default, Debug)]
pub struct Limits {
    pub wtime: Option<u64>,
    pub btime: Option<u64>,
    pub winc: Option<u64>,
    pub binc: Option<u64>,
    pub movestogo: Option<u64>,
    pub movetime: Option<u64>,
    pub depth: Option<i32>,
    pub nodes: Option<u64>,
    pub infinite: bool,
}

pub struct SearchResult {
    pub best_move: Move,
    pub score: i32,
    pub depth: i32,
    pub nodes: u64,
}

/// Static exchange evaluation: the material result of a capture sequence on
/// the target square, assuming both sides always recapture with their
/// cheapest piece and may stop whenever continuing would lose material.
pub fn see(b: &Board, m: Move) -> i32 {
    if m.is_promotion() {
        return SEE_VALUE[QUEEN] - SEE_VALUE[PAWN];
    }
    let to = m.to();
    let from = m.from();
    let mut occ = b.occupied();
    let mut gain = [0i32; 32];
    let mut d = 0usize;

    gain[0] = if m.flags() == EP_CAPTURE {
        let victim = if b.side == WHITE { to - 8 } else { to + 8 };
        occ ^= bit(victim);
        SEE_VALUE[PAWN]
    } else if b.squares[to] != NO_PIECE {
        SEE_VALUE[piece_kind(b.squares[to])]
    } else {
        0
    };

    let diag = b.pieces[WHITE][BISHOP] | b.pieces[BLACK][BISHOP] | b.pieces[WHITE][QUEEN] | b.pieces[BLACK][QUEEN];
    let straight = b.pieces[WHITE][ROOK] | b.pieces[BLACK][ROOK] | b.pieces[WHITE][QUEEN] | b.pieces[BLACK][QUEEN];

    let mut attackers = b.attackers_to(to, occ);
    let mut from_set = bit(from);
    let mut kind = piece_kind(b.squares[from]);
    let mut side = b.side;

    loop {
        d += 1;
        // If the piece now on `to` gets captured, the other side gains its value.
        gain[d] = SEE_VALUE[kind] - gain[d - 1];
        attackers &= !from_set;
        occ ^= from_set;
        // Pieces behind the one that just moved may now see the square.
        attackers |= (crate::attacks::bishop_attacks(to, occ) & diag) | (crate::attacks::rook_attacks(to, occ) & straight);
        attackers &= occ;
        side ^= 1;

        let mine = attackers & b.colors[side];
        if mine == 0 || d >= 31 {
            break;
        }
        for k in PAWN..=KING {
            let bb = mine & b.pieces[side][k];
            if bb != 0 {
                from_set = bb & bb.wrapping_neg();
                kind = k;
                break;
            }
        }
    }
    while d > 1 {
        d -= 1;
        gain[d - 1] = -(-gain[d - 1]).max(gain[d]);
    }
    gain[0]
}

pub struct Searcher {
    pub tt: TranspositionTable,
    killers: [[Move; 2]; MAX_PLY + 1],
    history: [[[i32; 64]; 64]; 2],
    lmr: [[i32; 64]; 64],
    pv: [[Move; MAX_PLY + 1]; MAX_PLY + 1],
    pv_len: [usize; MAX_PLY + 1],
    eval_stack: [i32; MAX_PLY + 1],
    hashes: Vec<u64>,
    nodes: u64,
    seldepth: usize,
    stop: Arc<AtomicBool>,
    stopped: bool,
    start: Instant,
    soft_ms: u64,
    hard_ms: u64,
    node_limit: u64,
    root_depth: i32,
    root_best: Move,
    pub verbose: bool,
}

impl Searcher {
    pub fn new(hash_mb: usize, stop: Arc<AtomicBool>) -> Box<Searcher> {
        let mut lmr = [[0i32; 64]; 64];
        for (d, row) in lmr.iter_mut().enumerate().skip(1) {
            for (m, cell) in row.iter_mut().enumerate().skip(1) {
                *cell = (0.75 + (d as f64).ln() * (m as f64).ln() / 2.25) as i32;
            }
        }
        Box::new(Searcher {
            tt: TranspositionTable::new(hash_mb),
            killers: [[Move::NULL; 2]; MAX_PLY + 1],
            history: [[[0; 64]; 64]; 2],
            lmr,
            pv: [[Move::NULL; MAX_PLY + 1]; MAX_PLY + 1],
            pv_len: [0; MAX_PLY + 1],
            eval_stack: [0; MAX_PLY + 1],
            hashes: Vec::with_capacity(1024),
            nodes: 0,
            seldepth: 0,
            stop,
            stopped: false,
            start: Instant::now(),
            soft_ms: u64::MAX,
            hard_ms: u64::MAX,
            node_limit: u64::MAX,
            root_depth: 0,
            root_best: Move::NULL,
            verbose: true,
        })
    }

    /// Forget everything learned (for a new game).
    pub fn clear(&mut self) {
        self.tt.clear();
        self.history = [[[0; 64]; 64]; 2];
        self.killers = [[Move::NULL; 2]; MAX_PLY + 1];
    }

    fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn set_time_limits(&mut self, b: &Board, l: &Limits) {
        self.soft_ms = u64::MAX;
        self.hard_ms = u64::MAX;
        self.node_limit = l.nodes.unwrap_or(u64::MAX);
        if l.infinite {
            return;
        }
        if let Some(mt) = l.movetime {
            let t = mt.saturating_sub(MOVE_OVERHEAD_MS).max(1);
            self.soft_ms = t;
            self.hard_ms = t;
            return;
        }
        let (time, inc) = if b.side == WHITE { (l.wtime, l.winc) } else { (l.btime, l.binc) };
        if let Some(time) = time {
            let inc = inc.unwrap_or(0);
            let moves_to_go = l.movestogo.unwrap_or(30).clamp(1, 50);
            let available = time.saturating_sub(MOVE_OVERHEAD_MS).max(1);
            let soft = (available / moves_to_go + inc * 3 / 4).min(available / 2).max(1);
            let hard = (soft * 3).min(available * 3 / 5).max(soft);
            self.soft_ms = soft;
            self.hard_ms = hard;
        }
    }

    fn check_limits(&mut self) {
        // Always finish depth 1 so there is a move to play.
        if self.root_depth <= 1 {
            return;
        }
        if self.stop.load(Ordering::Relaxed) || self.elapsed_ms() >= self.hard_ms || self.nodes >= self.node_limit {
            self.stopped = true;
        }
    }

    /// Searches `board` and returns the best move found.
    /// `game_hashes` holds the hashes of earlier positions in the game
    /// (for spotting repetitions); the current position may be the last one.
    pub fn search(&mut self, board: &Board, game_hashes: &[u64], limits: &Limits) -> SearchResult {
        self.start = Instant::now();
        self.nodes = 0;
        self.seldepth = 0;
        self.stopped = false;
        self.root_best = Move::NULL;
        self.tt.new_search();
        self.set_time_limits(board, limits);
        self.killers = [[Move::NULL; 2]; MAX_PLY + 1];
        for side in self.history.iter_mut() {
            for row in side.iter_mut() {
                for h in row.iter_mut() {
                    *h /= 2;
                }
            }
        }
        self.hashes.clear();
        self.hashes.extend_from_slice(game_hashes);
        if self.hashes.last() != Some(&board.hash) {
            self.hashes.push(board.hash);
        }

        let legal = board.legal_moves();
        let mut result = SearchResult {
            best_move: legal.first().copied().unwrap_or(Move::NULL),
            score: 0,
            depth: 0,
            nodes: 0,
        };
        if legal.is_empty() {
            result.score = if board.in_check() { -MATE } else { 0 };
            return result;
        }
        let timed = self.soft_ms != u64::MAX;
        let max_depth = limits.depth.unwrap_or(MAX_DEPTH).clamp(1, MAX_DEPTH);

        for depth in 1..=max_depth {
            self.root_depth = depth;
            let mut delta = 20;
            let (mut alpha, mut beta) = if depth >= 4 {
                ((result.score - delta).max(-INF), (result.score + delta).min(INF))
            } else {
                (-INF, INF)
            };

            let mut score;
            loop {
                score = self.negamax(board, alpha, beta, depth, 0, false);
                if self.stopped {
                    break;
                }
                if score <= alpha {
                    beta = (alpha + beta) / 2;
                    alpha = (score - delta).max(-INF);
                } else if score >= beta {
                    beta = (score + delta).min(INF);
                } else {
                    break;
                }
                delta += delta;
            }
            if self.stopped {
                break;
            }

            if self.pv_len[0] > 0 && !self.pv[0][0].is_null() {
                result.best_move = self.pv[0][0];
            }
            self.root_best = result.best_move;
            result.score = score;
            result.depth = depth;
            result.nodes = self.nodes;

            if self.verbose {
                self.print_info(depth, score);
            }

            // With only one legal move there is nothing to think about.
            if timed && legal.len() == 1 {
                break;
            }
            // A mate has been found and searched well past its length:
            // looking deeper will not change anything.
            if score.abs() >= MATE_BOUND && depth >= 2 * (MATE - score.abs()) + 4 {
                break;
            }
            // Don't start a new iteration that we probably can't finish.
            if timed && self.elapsed_ms() >= self.soft_ms / 2 {
                break;
            }
            if self.nodes >= self.node_limit {
                break;
            }
        }

        // In "go infinite" mode the GUI expects us to wait for "stop".
        if limits.infinite {
            while !self.stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        result.nodes = self.nodes;
        result
    }

    fn print_info(&self, depth: i32, score: i32) {
        let ms = self.elapsed_ms();
        let nps = self.nodes * 1000 / ms.max(1);
        let pv: Vec<String> = self.pv[0][..self.pv_len[0]].iter().map(|m| m.to_uci()).collect();
        println!(
            "info depth {} seldepth {} score {} nodes {} nps {} hashfull {} time {} pv {}",
            depth,
            self.seldepth,
            score_to_uci(score),
            self.nodes,
            nps,
            self.tt.hashfull(),
            ms,
            pv.join(" ")
        );
    }

    fn is_repetition(&self, b: &Board) -> bool {
        let n = self.hashes.len();
        let limit = (b.halfmove as usize).min(n - 1);
        let mut i = 4;
        while i <= limit {
            if self.hashes[n - 1 - i] == b.hash {
                return true;
            }
            i += 2;
        }
        false
    }

    fn score_moves(&self, b: &Board, list: &MoveList, scores: &mut [i32; MAX_MOVES], tt_move: Move, ply: usize) {
        for i in 0..list.len {
            let m = list.moves[i];
            scores[i] = if m == tt_move {
                10_000_000
            } else if m.is_promotion() {
                if m.promo_kind() == QUEEN {
                    2_000_000
                } else {
                    -2_000_000
                }
            } else if m.is_capture() {
                let victim = if m.flags() == EP_CAPTURE { PAWN } else { piece_kind(b.squares[m.to()]) };
                let attacker = piece_kind(b.squares[m.from()]);
                let mvv_lva = (victim as i32 + 1) * 16 - attacker as i32;
                if SEE_VALUE[victim] >= SEE_VALUE[attacker] || see(b, m) >= 0 {
                    1_000_000 + mvv_lva
                } else {
                    -1_000_000 + mvv_lva
                }
            } else if m == self.killers[ply][0] {
                900_000
            } else if m == self.killers[ply][1] {
                800_000
            } else {
                self.history[b.side][m.from()][m.to()]
            };
        }
    }

    fn update_history(&mut self, side: usize, m: Move, bonus: i32) {
        let h = &mut self.history[side][m.from()][m.to()];
        // "Gravity": keeps values within +-16384.
        *h += bonus - *h * bonus.abs() / 16_384;
    }

    fn negamax(&mut self, b: &Board, mut alpha: i32, mut beta: i32, mut depth: i32, ply: usize, after_null: bool) -> i32 {
        self.pv_len[ply] = ply;
        if self.nodes & 2047 == 0 {
            self.check_limits();
        }
        if self.stopped {
            return 0;
        }

        let root = ply == 0;
        let pv_node = beta - alpha > 1;
        let in_check = b.in_check();
        if in_check {
            depth += 1; // check extension
        }
        if depth <= 0 {
            return self.qsearch(b, alpha, beta, ply);
        }
        self.nodes += 1;
        self.seldepth = self.seldepth.max(ply);

        if !root {
            if b.halfmove >= 100 || b.insufficient_material() || self.is_repetition(b) {
                return 0;
            }
            if ply >= MAX_PLY - 1 {
                return if in_check { 0 } else { evaluate(b) };
            }
            // Mate distance pruning: no point looking for a longer mate than one we have.
            alpha = alpha.max(-MATE + ply as i32);
            beta = beta.min(MATE - ply as i32 - 1);
            if alpha >= beta {
                return alpha;
            }
        }

        // Transposition table lookup.
        let mut tt_move = Move::NULL;
        if let Some(e) = self.tt.probe(b.hash) {
            tt_move = e.mv;
            if !pv_node && e.depth as i32 >= depth {
                let s = score_from_tt(e.score as i32, ply);
                if e.bound == BOUND_EXACT
                    || (e.bound == BOUND_LOWER && s >= beta)
                    || (e.bound == BOUND_UPPER && s <= alpha)
                {
                    return s;
                }
            }
        }
        if root && tt_move.is_null() {
            tt_move = self.root_best;
        }

        let static_eval = if in_check { -INF } else { evaluate(b) };
        self.eval_stack[ply] = static_eval;
        let improving = !in_check && ply >= 2 && static_eval > self.eval_stack[ply - 2];

        if !pv_node && !in_check {
            // Reverse futility pruning: we are so far ahead that a shallow
            // search will not change the verdict.
            let margin = 75 * depth - if improving { 50 } else { 0 };
            if depth <= 7 && static_eval - margin >= beta && static_eval.abs() < MATE_BOUND {
                return static_eval;
            }

            // Null move pruning: if passing still keeps us above beta, the
            // position is good enough to cut off.
            if !after_null && depth >= 3 && static_eval >= beta && b.has_non_pawn_material(b.side) {
                let r = 3 + depth / 4 + ((static_eval - beta) / 200).min(3);
                let mut nb = *b;
                nb.make_null();
                self.hashes.push(nb.hash);
                let s = -self.negamax(&nb, -beta, -beta + 1, depth - 1 - r, ply + 1, true);
                self.hashes.pop();
                if self.stopped {
                    return 0;
                }
                if s >= beta {
                    return if s >= MATE_BOUND { beta } else { s };
                }
            }
        }

        // Internal iterative reduction: without a hash move, ordering is poor,
        // so search a bit shallower.
        if depth >= 4 && tt_move.is_null() {
            depth -= 1;
        }

        let mut list = MoveList::new();
        generate(b, &mut list, false);
        let mut scores = [0i32; MAX_MOVES];
        self.score_moves(b, &list, &mut scores, tt_move, ply);

        let orig_alpha = alpha;
        let mut best_score = -INF;
        let mut best_move = Move::NULL;
        let mut legal = 0i32;
        let mut quiets = [Move::NULL; 64];
        let mut n_quiets = 0;

        for i in 0..list.len {
            let m = pick_move(&mut list, &mut scores, i);
            let is_quiet = !m.is_capture() && !m.is_promotion();

            let mut nb = *b;
            nb.make_move(m);
            if nb.is_attacked(nb.king_sq(b.side), nb.side) {
                continue; // illegal: our king would be in check
            }
            legal += 1;
            let gives_check = nb.in_check();

            // Shallow depth pruning of moves that are very unlikely to matter.
            if !root && !pv_node && !in_check && !gives_check && best_score > -MATE_BOUND {
                if is_quiet {
                    let lmp_limit = (3 + depth * depth) / if improving { 1 } else { 2 };
                    if depth <= 5 && legal > lmp_limit {
                        continue;
                    }
                    if depth <= 6 && static_eval + 100 + 90 * depth <= alpha {
                        continue;
                    }
                } else if depth <= 4 && scores[i] < 0 && see(b, m) < -100 * depth {
                    continue;
                }
            }

            self.hashes.push(nb.hash);
            let new_depth = depth - 1;
            let mut score;
            if legal == 1 {
                score = -self.negamax(&nb, -beta, -alpha, new_depth, ply + 1, false);
            } else {
                // Late move reductions: later moves are probably worse, so
                // search them shallower first and re-search if they surprise us.
                let mut r = 0;
                if depth >= 3 && is_quiet && legal > 1 + pv_node as i32 {
                    r = self.lmr[(depth as usize).min(63)][(legal as usize).min(63)];
                    if !pv_node {
                        r += 1;
                    }
                    if gives_check || in_check {
                        r -= 1;
                    }
                    if m == self.killers[ply][0] || m == self.killers[ply][1] {
                        r -= 1;
                    }
                    r -= self.history[b.side][m.from()][m.to()] / 6_000;
                    r = r.clamp(0, (new_depth - 1).max(0));
                }
                score = -self.negamax(&nb, -alpha - 1, -alpha, new_depth - r, ply + 1, false);
                if score > alpha && r > 0 {
                    score = -self.negamax(&nb, -alpha - 1, -alpha, new_depth, ply + 1, false);
                }
                if score > alpha && score < beta {
                    score = -self.negamax(&nb, -beta, -alpha, new_depth, ply + 1, false);
                }
            }
            self.hashes.pop();
            if self.stopped {
                return 0;
            }

            if score > best_score {
                best_score = score;
                if score > alpha {
                    alpha = score;
                    best_move = m;
                    self.pv[ply][ply] = m;
                    let child_len = self.pv_len[ply + 1].max(ply + 1);
                    for j in (ply + 1)..child_len {
                        self.pv[ply][j] = self.pv[ply + 1][j];
                    }
                    self.pv_len[ply] = child_len;

                    if score >= beta {
                        if is_quiet {
                            if self.killers[ply][0] != m {
                                self.killers[ply][1] = self.killers[ply][0];
                                self.killers[ply][0] = m;
                            }
                            let bonus = (32 * depth * depth).min(2_000);
                            self.update_history(b.side, m, bonus);
                            for &q in &quiets[..n_quiets] {
                                self.update_history(b.side, q, -bonus);
                            }
                        }
                        break;
                    }
                }
            }
            if is_quiet && n_quiets < quiets.len() {
                quiets[n_quiets] = m;
                n_quiets += 1;
            }
        }

        if legal == 0 {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }

        let bound = if best_score >= beta {
            BOUND_LOWER
        } else if alpha > orig_alpha {
            BOUND_EXACT
        } else {
            BOUND_UPPER
        };
        self.tt.store(b.hash, best_move, score_to_tt(best_score, ply), depth, bound);
        best_score
    }

    /// Quiescence search: only captures (or check evasions), until the
    /// position is quiet enough to trust the static evaluation.
    fn qsearch(&mut self, b: &Board, mut alpha: i32, beta: i32, ply: usize) -> i32 {
        self.pv_len[ply] = ply;
        if self.nodes & 2047 == 0 {
            self.check_limits();
        }
        if self.stopped {
            return 0;
        }
        self.nodes += 1;
        self.seldepth = self.seldepth.max(ply);
        if ply >= MAX_PLY - 1 {
            return evaluate(b);
        }

        let in_check = b.in_check();
        let stand_pat;
        let mut best;
        if in_check {
            stand_pat = -INF;
            best = -MATE + ply as i32;
        } else {
            stand_pat = evaluate(b);
            if stand_pat >= beta {
                return stand_pat;
            }
            alpha = alpha.max(stand_pat);
            best = stand_pat;
        }

        let mut list = MoveList::new();
        generate(b, &mut list, !in_check);
        let mut scores = [0i32; MAX_MOVES];
        for i in 0..list.len {
            let m = list.moves[i];
            scores[i] = if m.is_capture() {
                let victim = if m.flags() == EP_CAPTURE { PAWN } else { piece_kind(b.squares[m.to()]) };
                1_000 + (victim as i32 + 1) * 16 - piece_kind(b.squares[m.from()]) as i32
            } else if m.is_promotion() {
                900
            } else {
                0
            };
        }

        for i in 0..list.len {
            let m = pick_move(&mut list, &mut scores, i);
            if !in_check && !m.is_promotion() {
                let victim = if m.flags() == EP_CAPTURE { PAWN } else { piece_kind(b.squares[m.to()]) };
                // Delta pruning: even winning this piece cannot reach alpha.
                if stand_pat + SEE_VALUE[victim] + 200 < alpha {
                    continue;
                }
                // Skip captures that lose material.
                if SEE_VALUE[victim] < SEE_VALUE[piece_kind(b.squares[m.from()])] && see(b, m) < 0 {
                    continue;
                }
            }
            let mut nb = *b;
            nb.make_move(m);
            if nb.is_attacked(nb.king_sq(b.side), nb.side) {
                continue;
            }
            let score = -self.qsearch(&nb, -beta, -alpha, ply + 1);
            if self.stopped {
                return 0;
            }
            if score > best {
                best = score;
                if score > alpha {
                    alpha = score;
                    if score >= beta {
                        break;
                    }
                }
            }
        }
        best
    }
}

/// Selection sort step: brings the highest-scored remaining move to index `i`.
#[inline]
fn pick_move(list: &mut MoveList, scores: &mut [i32; MAX_MOVES], i: usize) -> Move {
    let mut best = i;
    for j in (i + 1)..list.len {
        if scores[j] > scores[best] {
            best = j;
        }
    }
    list.moves.swap(i, best);
    scores.swap(i, best);
    list.moves[i]
}

/// Mate scores are stored relative to the current node, not the root.
fn score_to_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_BOUND {
        score + ply as i32
    } else if score <= -MATE_BOUND {
        score - ply as i32
    } else {
        score
    }
}

fn score_from_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_BOUND {
        score - ply as i32
    } else if score <= -MATE_BOUND {
        score + ply as i32
    } else {
        score
    }
}

pub fn score_to_uci(score: i32) -> String {
    if score >= MATE_BOUND {
        format!("mate {}", (MATE - score + 1) / 2)
    } else if score <= -MATE_BOUND {
        format!("mate -{}", (MATE + score) / 2)
    } else {
        format!("cp {score}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best_move(fen: &str, depth: i32) -> (String, i32) {
        let b = Board::from_fen(fen).unwrap();
        let mut s = Searcher::new(16, Arc::new(AtomicBool::new(false)));
        s.verbose = false;
        let limits = Limits { depth: Some(depth), ..Default::default() };
        let r = s.search(&b, &[b.hash], &limits);
        (r.best_move.to_uci(), r.score)
    }

    #[test]
    fn see_values() {
        // Pawn takes a knight defended by a pawn: win 320, lose 100.
        let b = Board::from_fen("4k3/8/2p5/3n4/4P3/8/8/4K3 w - - 0 1").unwrap();
        let m = b.parse_move("e4d5").unwrap();
        assert_eq!(see(&b, m), 220);
        // Queen takes a pawn defended by a pawn: loses the queen for a pawn.
        let b = Board::from_fen("4k3/8/2p5/3p4/8/8/3Q4/4K3 w - - 0 1").unwrap();
        let m = b.parse_move("d2d5").unwrap();
        assert_eq!(see(&b, m), 100 - 900);
    }

    #[test]
    fn finds_mate_in_one() {
        // Back-rank mate.
        let (mv, score) = best_move("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", 4);
        assert_eq!(mv, "a1a8");
        assert_eq!(score, MATE - 1);
    }

    #[test]
    fn finds_mate_in_two() {
        // Smothered mate: 1.Qg8+ Rxg8 (the knight stops Kxg8) 2.Nf7#
        let (mv, score) = best_move("3r3k/6pp/7N/8/2Q5/8/8/6K1 w - - 0 1", 6);
        assert_eq!(mv, "c4g8");
        assert_eq!(score, MATE - 3);
    }

    #[test]
    fn wins_hanging_queen() {
        let (mv, _) = best_move("4k3/8/8/3q4/8/8/8/3RK3 w - - 0 1", 5);
        assert_eq!(mv, "d1d5");
    }

    #[test]
    fn mates_instead_of_stalemating() {
        // Qc7 or Qf4 would be stalemate; Qc8 is mate.
        let (mv, score) = best_move("k7/8/1K6/8/8/8/8/2Q5 w - - 0 1", 6);
        assert_eq!(mv, "c1c8");
        assert_eq!(score, MATE - 1);
    }

    #[test]
    fn finds_perpetual_check_when_losing() {
        // White is a rook down but Qe8+ Kh7 Qh5+ Kg8 Qe8+ ... repeats forever.
        let (_, score) = best_move("6k1/6p1/8/2K5/8/8/4Q3/qr6 w - - 0 1", 8);
        assert_eq!(score, 0);
    }
}
