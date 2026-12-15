//! Pseudo-legal move generation. "Pseudo-legal" means the moves follow the
//! piece rules but might leave our own king in check; the caller filters
//! those out after making the move.

use crate::attacks::*;
use crate::board::Board;
use crate::types::*;

pub const MAX_MOVES: usize = 256;

pub struct MoveList {
    pub moves: [Move; MAX_MOVES],
    pub len: usize,
}

impl MoveList {
    pub fn new() -> MoveList {
        MoveList {
            moves: [Move::NULL; MAX_MOVES],
            len: 0,
        }
    }

    #[inline(always)]
    pub fn push(&mut self, m: Move) {
        self.moves[self.len] = m;
        self.len += 1;
    }

    pub fn as_slice(&self) -> &[Move] {
        &self.moves[..self.len]
    }
}

impl Default for MoveList {
    fn default() -> Self {
        Self::new()
    }
}

#[inline(always)]
fn add_promotions(list: &mut MoveList, from: usize, to: usize, capture: bool, noisy_only: bool) {
    let base = PROMO | if capture { CAPTURE } else { 0 };
    list.push(Move::new(from, to, base | 3)); // queen first
    if !noisy_only {
        list.push(Move::new(from, to, base)); // knight
        list.push(Move::new(from, to, base | 2)); // rook
        list.push(Move::new(from, to, base | 1)); // bishop
    }
}

/// Generates moves for the side to move.
/// With `noisy_only` it produces only captures and queen promotions
/// (what the quiescence search needs).
pub fn generate(b: &Board, list: &mut MoveList, noisy_only: bool) {
    let us = b.side;
    let them = us ^ 1;
    let own = b.colors[us];
    let enemy = b.colors[them];
    let occ = own | enemy;
    let empty = !occ;

    // Pawns.
    let (forward, start_rank, promo_rank): (i32, usize, usize) =
        if us == WHITE { (8, 1, 6) } else { (-8, 6, 1) };
    let mut pawns = b.pieces[us][PAWN];
    while pawns != 0 {
        let from = pop_lsb(&mut pawns);
        let rank = from / 8;

        let mut caps = PAWN_ATTACKS[us][from] & enemy;
        while caps != 0 {
            let to = pop_lsb(&mut caps);
            if rank == promo_rank {
                add_promotions(list, from, to, true, noisy_only);
            } else {
                list.push(Move::new(from, to, CAPTURE));
            }
        }

        if b.ep != NO_SQ && PAWN_ATTACKS[us][from] & bit(b.ep as usize) != 0 {
            list.push(Move::new(from, b.ep as usize, EP_CAPTURE));
        }

        let one = (from as i32 + forward) as usize;
        if empty & bit(one) != 0 {
            if rank == promo_rank {
                add_promotions(list, from, one, false, noisy_only);
            } else if !noisy_only {
                list.push(Move::new(from, one, QUIET));
                if rank == start_rank {
                    let two = (one as i32 + forward) as usize;
                    if empty & bit(two) != 0 {
                        list.push(Move::new(from, two, DOUBLE_PUSH));
                    }
                }
            }
        }
    }

    // Knights, bishops, rooks, queens and the king.
    let targets = if noisy_only { enemy } else { !own };
    for kind in KNIGHT..=KING {
        let mut bb = b.pieces[us][kind];
        while bb != 0 {
            let from = pop_lsb(&mut bb);
            let attacks = match kind {
                KNIGHT => KNIGHT_ATTACKS[from],
                BISHOP => bishop_attacks(from, occ),
                ROOK => rook_attacks(from, occ),
                QUEEN => queen_attacks(from, occ),
                _ => KING_ATTACKS[from],
            };
            let mut t = attacks & targets;
            while t != 0 {
                let to = pop_lsb(&mut t);
                let flag = if enemy & bit(to) != 0 { CAPTURE } else { QUIET };
                list.push(Move::new(from, to, flag));
            }
        }
    }

    // Castling: the squares between king and rook must be empty, and the king
    // may not start on, pass through or land on an attacked square.
    if !noisy_only && b.castling != 0 {
        let king = make_piece(us, KING);
        let rook = make_piece(us, ROOK);
        let (ks_flag, qs_flag, base) = if us == WHITE {
            (CASTLE_WK, CASTLE_WQ, 0)
        } else {
            (CASTLE_BK, CASTLE_BQ, 56)
        };
        let e = base + 4;
        if b.squares[e] == king {
            if b.castling & ks_flag != 0
                && b.squares[base + 7] == rook
                && occ & (bit(base + 5) | bit(base + 6)) == 0
                && !b.is_attacked(e, them)
                && !b.is_attacked(base + 5, them)
                && !b.is_attacked(base + 6, them)
            {
                list.push(Move::new(e, base + 6, KING_CASTLE));
            }
            if b.castling & qs_flag != 0
                && b.squares[base] == rook
                && occ & (bit(base + 1) | bit(base + 2) | bit(base + 3)) == 0
                && !b.is_attacked(e, them)
                && !b.is_attacked(base + 3, them)
                && !b.is_attacked(base + 2, them)
            {
                list.push(Move::new(e, base + 2, QUEEN_CASTLE));
            }
        }
    }
}

/// Counts leaf positions `depth` moves deep. Used to prove the move
/// generator correct against published numbers.
pub fn perft(b: &Board, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut list = MoveList::new();
    generate(b, &mut list, false);
    let mut nodes = 0;
    for &m in list.as_slice() {
        let mut nb = *b;
        nb.make_move(m);
        if nb.is_attacked(nb.king_sq(b.side), nb.side) {
            continue;
        }
        nodes += if depth == 1 { 1 } else { perft(&nb, depth - 1) };
    }
    nodes
}

/// Perft split by first move (handy for hunting bugs).
pub fn perft_divide(b: &Board, depth: u32) -> Vec<(Move, u64)> {
    b.legal_moves()
        .into_iter()
        .map(|m| {
            let mut nb = *b;
            nb.make_move(m);
            (m, if depth <= 1 { 1 } else { perft(&nb, depth - 1) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(fen: &str, expected: &[u64]) {
        let b = Board::from_fen(fen).unwrap();
        for (i, &want) in expected.iter().enumerate() {
            let depth = i as u32 + 1;
            assert_eq!(perft(&b, depth), want, "perft({depth}) of {fen}");
        }
    }

    // Reference numbers from https://www.chessprogramming.org/Perft_Results

    #[test]
    fn perft_start_position() {
        check(
            crate::board::START_FEN,
            &[20, 400, 8_902, 197_281, 4_865_609],
        );
    }

    #[test]
    fn perft_kiwipete() {
        check(
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            &[48, 2_039, 97_862, 4_085_603],
        );
    }

    #[test]
    fn perft_position_3() {
        check(
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            &[14, 191, 2_812, 43_238, 674_624],
        );
    }

    #[test]
    fn perft_position_4() {
        check(
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            &[6, 264, 9_467, 422_333],
        );
    }

    #[test]
    fn perft_position_5() {
        check(
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            &[44, 1_486, 62_379, 2_103_487],
        );
    }

    #[test]
    fn perft_position_6() {
        check(
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            &[46, 2_079, 89_890, 3_894_594],
        );
    }

    #[test]
    fn hash_matches_after_moves() {
        // The incrementally updated hash must equal a hash computed from scratch.
        let mut b = Board::from_fen(
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        )
        .unwrap();
        for _ in 0..40 {
            let moves = b.legal_moves();
            if moves.is_empty() {
                break;
            }
            // Pick a varied but deterministic move.
            let m = moves[(b.hash % moves.len() as u64) as usize];
            b.make_move(m);
            assert_eq!(b.hash, b.compute_hash());
            let again = Board::from_fen(&b.to_fen()).unwrap();
            assert_eq!(again.hash, b.hash, "FEN round trip changed the hash");
        }
    }
}
