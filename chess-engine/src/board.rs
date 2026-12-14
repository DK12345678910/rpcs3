//! The chess position: bitboards, a mailbox, FEN parsing and making moves.
//!
//! Moves are made on a copy of the board ("copy-make"). The search copies the
//! board, plays the move on the copy and throws the copy away afterwards, so
//! there is no "unmake" step to get wrong.

use crate::attacks::*;
use crate::movegen::{generate, MoveList};
use crate::types::*;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

// ---------------------------------------------------------------------------
// Zobrist hashing: every position gets a (nearly) unique 64-bit number.
// ---------------------------------------------------------------------------

pub struct Zobrist {
    pub pieces: [[u64; 64]; 12],
    pub castling: [u64; 16],
    pub ep_file: [u64; 8],
    pub side: u64,
}

const fn splitmix64(state: u64) -> (u64, u64) {
    let s = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (s, z ^ (z >> 31))
}

const fn gen_zobrist() -> Zobrist {
    let mut z = Zobrist {
        pieces: [[0; 64]; 12],
        castling: [0; 16],
        ep_file: [0; 8],
        side: 0,
    };
    let mut state: u64 = 0x5EED_C0DE_F00D_1234;
    let mut p = 0;
    while p < 12 {
        let mut sq = 0;
        while sq < 64 {
            let (s, v) = splitmix64(state);
            state = s;
            z.pieces[p][sq] = v;
            sq += 1;
        }
        p += 1;
    }
    let mut c = 0;
    while c < 16 {
        let (s, v) = splitmix64(state);
        state = s;
        z.castling[c] = v;
        c += 1;
    }
    let mut f = 0;
    while f < 8 {
        let (s, v) = splitmix64(state);
        state = s;
        z.ep_file[f] = v;
        f += 1;
    }
    let (_, v) = splitmix64(state);
    z.side = v;
    z
}

pub static ZOBRIST: Zobrist = gen_zobrist();

/// Castling rights that survive a move touching each square.
const fn gen_castle_mask() -> [u8; 64] {
    let mut m = [15u8; 64];
    m[0] = 15 & !CASTLE_WQ; // a1 rook
    m[7] = 15 & !CASTLE_WK; // h1 rook
    m[4] = 15 & !(CASTLE_WK | CASTLE_WQ); // e1 king
    m[56] = 15 & !CASTLE_BQ; // a8 rook
    m[63] = 15 & !CASTLE_BK; // h8 rook
    m[60] = 15 & !(CASTLE_BK | CASTLE_BQ); // e8 king
    m
}

static CASTLE_MASK: [u8; 64] = gen_castle_mask();

#[derive(Clone, Copy)]
pub struct Board {
    /// pieces[colour][kind]
    pub pieces: [[u64; 6]; 2],
    /// All pieces of each colour.
    pub colors: [u64; 2],
    /// Piece code on each square, or NO_PIECE.
    pub squares: [u8; 64],
    pub side: usize,
    pub castling: u8,
    /// En-passant target square, only set when a capture is actually possible.
    pub ep: u8,
    pub halfmove: u16,
    pub fullmove: u16,
    pub hash: u64,
}

impl Board {
    fn empty() -> Board {
        Board {
            pieces: [[0; 6]; 2],
            colors: [0; 2],
            squares: [NO_PIECE; 64],
            side: WHITE,
            castling: 0,
            ep: NO_SQ,
            halfmove: 0,
            fullmove: 1,
            hash: 0,
        }
    }

    pub fn startpos() -> Board {
        Board::from_fen(START_FEN).expect("start position is valid")
    }

    pub fn from_fen(fen: &str) -> Result<Board, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() < 4 {
            return Err("a FEN needs at least 4 fields".into());
        }
        let mut b = Board::empty();

        let mut rank: i32 = 7;
        let mut file: i32 = 0;
        for ch in parts[0].chars() {
            match ch {
                '/' => {
                    rank -= 1;
                    file = 0;
                }
                '1'..='8' => file += ch as i32 - '0' as i32,
                _ => {
                    let code = PIECE_CHARS
                        .iter()
                        .position(|&c| c as char == ch)
                        .ok_or_else(|| format!("bad piece letter '{ch}'"))?;
                    if !(0..8).contains(&rank) || !(0..8).contains(&file) {
                        return Err("piece placement runs off the board".into());
                    }
                    let sq = (rank * 8 + file) as usize;
                    if piece_kind(code as u8) == PAWN && (rank == 0 || rank == 7) {
                        return Err("pawns cannot stand on the first or last rank".into());
                    }
                    b.put(code as u8, sq);
                    file += 1;
                }
            }
        }

        b.side = match parts[1] {
            "w" => WHITE,
            "b" => BLACK,
            other => return Err(format!("bad side to move '{other}'")),
        };

        if parts[2] != "-" {
            for ch in parts[2].chars() {
                b.castling |= match ch {
                    'K' => CASTLE_WK,
                    'Q' => CASTLE_WQ,
                    'k' => CASTLE_BK,
                    'q' => CASTLE_BQ,
                    other => return Err(format!("bad castling letter '{other}'")),
                };
            }
        }

        if parts[3] != "-" {
            let sq = parse_square(parts[3]).ok_or("bad en-passant square")?;
            let us = b.side;
            // Keep the square only if one of our pawns can really capture there.
            if PAWN_ATTACKS[us ^ 1][sq] & b.pieces[us][PAWN] != 0 {
                b.ep = sq as u8;
            }
        }

        b.halfmove = parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
        b.fullmove = parts.get(5).and_then(|s| s.parse().ok()).unwrap_or(1);

        for c in [WHITE, BLACK] {
            if b.pieces[c][KING].count_ones() != 1 {
                return Err("each side needs exactly one king".into());
            }
        }
        if b.is_attacked(b.king_sq(b.side ^ 1), b.side) {
            return Err("the side not to move is in check".into());
        }

        b.hash = b.compute_hash();
        Ok(b)
    }

    pub fn to_fen(&self) -> String {
        let mut s = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                let p = self.squares[rank * 8 + file];
                if p == NO_PIECE {
                    empty += 1;
                } else {
                    if empty > 0 {
                        s.push_str(&empty.to_string());
                        empty = 0;
                    }
                    s.push(PIECE_CHARS[p as usize] as char);
                }
            }
            if empty > 0 {
                s.push_str(&empty.to_string());
            }
            if rank > 0 {
                s.push('/');
            }
        }
        s.push_str(if self.side == WHITE { " w " } else { " b " });
        if self.castling == 0 {
            s.push('-');
        } else {
            for (flag, ch) in [(CASTLE_WK, 'K'), (CASTLE_WQ, 'Q'), (CASTLE_BK, 'k'), (CASTLE_BQ, 'q')] {
                if self.castling & flag != 0 {
                    s.push(ch);
                }
            }
        }
        s.push(' ');
        if self.ep == NO_SQ {
            s.push('-');
        } else {
            s.push_str(&square_name(self.ep as usize));
        }
        s.push_str(&format!(" {} {}", self.halfmove, self.fullmove));
        s
    }

    pub fn compute_hash(&self) -> u64 {
        let mut h = 0;
        for sq in 0..64 {
            let p = self.squares[sq];
            if p != NO_PIECE {
                h ^= ZOBRIST.pieces[p as usize][sq];
            }
        }
        h ^= ZOBRIST.castling[self.castling as usize];
        if self.ep != NO_SQ {
            h ^= ZOBRIST.ep_file[(self.ep % 8) as usize];
        }
        if self.side == BLACK {
            h ^= ZOBRIST.side;
        }
        h
    }

    #[inline(always)]
    fn put(&mut self, piece: u8, sq: usize) {
        let c = piece_color(piece);
        let k = piece_kind(piece);
        self.pieces[c][k] |= bit(sq);
        self.colors[c] |= bit(sq);
        self.squares[sq] = piece;
        self.hash ^= ZOBRIST.pieces[piece as usize][sq];
    }

    #[inline(always)]
    fn remove(&mut self, sq: usize) {
        let piece = self.squares[sq];
        let c = piece_color(piece);
        let k = piece_kind(piece);
        self.pieces[c][k] &= !bit(sq);
        self.colors[c] &= !bit(sq);
        self.squares[sq] = NO_PIECE;
        self.hash ^= ZOBRIST.pieces[piece as usize][sq];
    }

    #[inline(always)]
    pub fn occupied(&self) -> u64 {
        self.colors[WHITE] | self.colors[BLACK]
    }

    #[inline(always)]
    pub fn king_sq(&self, color: usize) -> usize {
        self.pieces[color][KING].trailing_zeros() as usize
    }

    /// Is `sq` attacked by any piece of colour `by`?
    #[inline]
    pub fn is_attacked(&self, sq: usize, by: usize) -> bool {
        let p = &self.pieces[by];
        if PAWN_ATTACKS[by ^ 1][sq] & p[PAWN] != 0
            || KNIGHT_ATTACKS[sq] & p[KNIGHT] != 0
            || KING_ATTACKS[sq] & p[KING] != 0
        {
            return true;
        }
        let occ = self.occupied();
        bishop_attacks(sq, occ) & (p[BISHOP] | p[QUEEN]) != 0
            || rook_attacks(sq, occ) & (p[ROOK] | p[QUEEN]) != 0
    }

    /// Every piece (of both colours) attacking `sq`, given occupancy `occ`.
    pub fn attackers_to(&self, sq: usize, occ: u64) -> u64 {
        let w = &self.pieces[WHITE];
        let b = &self.pieces[BLACK];
        (PAWN_ATTACKS[BLACK][sq] & w[PAWN])
            | (PAWN_ATTACKS[WHITE][sq] & b[PAWN])
            | (KNIGHT_ATTACKS[sq] & (w[KNIGHT] | b[KNIGHT]))
            | (KING_ATTACKS[sq] & (w[KING] | b[KING]))
            | (bishop_attacks(sq, occ) & (w[BISHOP] | b[BISHOP] | w[QUEEN] | b[QUEEN]))
            | (rook_attacks(sq, occ) & (w[ROOK] | b[ROOK] | w[QUEEN] | b[QUEEN]))
    }

    /// Is the side to move in check?
    #[inline]
    pub fn in_check(&self) -> bool {
        self.is_attacked(self.king_sq(self.side), self.side ^ 1)
    }

    /// Plays a pseudo-legal move. The caller must check afterwards that the
    /// mover's king is not left in check.
    pub fn make_move(&mut self, m: Move) {
        let us = self.side;
        let them = us ^ 1;
        let from = m.from();
        let to = m.to();
        let flags = m.flags();
        let piece = self.squares[from];

        if self.ep != NO_SQ {
            self.hash ^= ZOBRIST.ep_file[(self.ep % 8) as usize];
            self.ep = NO_SQ;
        }
        self.halfmove += 1;
        if us == BLACK {
            self.fullmove += 1;
        }

        if flags == EP_CAPTURE {
            let victim = if us == WHITE { to - 8 } else { to + 8 };
            self.remove(victim);
        } else if m.is_capture() {
            self.remove(to);
            self.halfmove = 0;
        }

        self.remove(from);
        let placed = if m.is_promotion() {
            make_piece(us, m.promo_kind())
        } else {
            piece
        };
        self.put(placed, to);

        match piece_kind(piece) {
            PAWN => {
                self.halfmove = 0;
                if flags == DOUBLE_PUSH {
                    let ep_sq = if us == WHITE { from + 8 } else { from - 8 };
                    if PAWN_ATTACKS[us][ep_sq] & self.pieces[them][PAWN] != 0 {
                        self.ep = ep_sq as u8;
                        self.hash ^= ZOBRIST.ep_file[ep_sq % 8];
                    }
                }
            }
            KING => {
                if flags == KING_CASTLE {
                    let (rf, rt) = if us == WHITE { (7, 5) } else { (63, 61) };
                    let rook = self.squares[rf];
                    self.remove(rf);
                    self.put(rook, rt);
                } else if flags == QUEEN_CASTLE {
                    let (rf, rt) = if us == WHITE { (0, 3) } else { (56, 59) };
                    let rook = self.squares[rf];
                    self.remove(rf);
                    self.put(rook, rt);
                }
            }
            _ => {}
        }

        let rights = self.castling & CASTLE_MASK[from] & CASTLE_MASK[to];
        if rights != self.castling {
            self.hash ^= ZOBRIST.castling[self.castling as usize] ^ ZOBRIST.castling[rights as usize];
            self.castling = rights;
        }

        self.side = them;
        self.hash ^= ZOBRIST.side;
    }

    /// "Passes" the turn. Used by null-move pruning in the search.
    pub fn make_null(&mut self) {
        if self.ep != NO_SQ {
            self.hash ^= ZOBRIST.ep_file[(self.ep % 8) as usize];
            self.ep = NO_SQ;
        }
        // A null move breaks repetition chains, so reset the clock.
        self.halfmove = 0;
        self.side ^= 1;
        self.hash ^= ZOBRIST.side;
    }

    /// Does `color` have any piece other than pawns and the king?
    pub fn has_non_pawn_material(&self, color: usize) -> bool {
        let p = &self.pieces[color];
        (p[KNIGHT] | p[BISHOP] | p[ROOK] | p[QUEEN]) != 0
    }

    /// King vs king, or king and a single minor piece vs king: nobody can win.
    pub fn insufficient_material(&self) -> bool {
        let w = &self.pieces[WHITE];
        let b = &self.pieces[BLACK];
        if (w[PAWN] | b[PAWN] | w[ROOK] | b[ROOK] | w[QUEEN] | b[QUEEN]) != 0 {
            return false;
        }
        let minors = (w[KNIGHT] | b[KNIGHT] | w[BISHOP] | b[BISHOP]).count_ones();
        minors <= 1
    }

    /// All fully legal moves in this position.
    pub fn legal_moves(&self) -> Vec<Move> {
        let mut list = MoveList::new();
        generate(self, &mut list, false);
        list.as_slice()
            .iter()
            .copied()
            .filter(|&m| {
                let mut nb = *self;
                nb.make_move(m);
                !nb.is_attacked(nb.king_sq(self.side), nb.side)
            })
            .collect()
    }

    /// Turns a UCI move string such as "e2e4" or "a7a8q" into a legal move.
    pub fn parse_move(&self, text: &str) -> Option<Move> {
        let text = text.trim().to_ascii_lowercase();
        self.legal_moves().into_iter().find(|m| m.to_uci() == text)
    }

    /// A simple text picture of the board, from White's side or Black's side.
    pub fn pretty(&self, from_black_side: bool) -> String {
        let mut out = String::new();
        let ranks: Vec<usize> = if from_black_side { (0..8).collect() } else { (0..8).rev().collect() };
        let files: Vec<usize> = if from_black_side { (0..8).rev().collect() } else { (0..8).collect() };
        out.push_str("   +-----------------+\n");
        for &r in &ranks {
            out.push_str(&format!(" {} | ", r + 1));
            for &f in &files {
                let p = self.squares[r * 8 + f];
                let ch = if p == NO_PIECE { '.' } else { PIECE_CHARS[p as usize] as char };
                out.push(ch);
                out.push(' ');
            }
            out.push_str("|\n");
        }
        out.push_str("   +-----------------+\n     ");
        for &f in &files {
            out.push((b'a' + f as u8) as char);
            out.push(' ');
        }
        out.push('\n');
        out
    }
}
