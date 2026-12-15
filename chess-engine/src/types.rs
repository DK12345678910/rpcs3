//! Basic chess types: colours, pieces, squares and moves.
//!
//! Squares are numbered 0..63 with a1 = 0, b1 = 1, ..., h1 = 7, a2 = 8, ..., h8 = 63.

pub const WHITE: usize = 0;
pub const BLACK: usize = 1;

pub const PAWN: usize = 0;
pub const KNIGHT: usize = 1;
pub const BISHOP: usize = 2;
pub const ROOK: usize = 3;
pub const QUEEN: usize = 4;
pub const KING: usize = 5;

/// Mailbox value for an empty square.
pub const NO_PIECE: u8 = 12;
/// "No square", used for the en-passant field when there is none.
pub const NO_SQ: u8 = 64;

pub const CASTLE_WK: u8 = 1;
pub const CASTLE_WQ: u8 = 2;
pub const CASTLE_BK: u8 = 4;
pub const CASTLE_BQ: u8 = 8;

/// FEN letters, indexed by piece code (colour * 6 + kind).
pub const PIECE_CHARS: &[u8; 12] = b"PNBRQKpnbrqk";

#[inline(always)]
pub const fn make_piece(color: usize, kind: usize) -> u8 {
    (color * 6 + kind) as u8
}

#[inline(always)]
pub const fn piece_color(p: u8) -> usize {
    p as usize / 6
}

#[inline(always)]
pub const fn piece_kind(p: u8) -> usize {
    p as usize % 6
}

#[inline(always)]
pub const fn bit(sq: usize) -> u64 {
    1u64 << sq
}

/// Removes the lowest set bit from `bb` and returns its square.
#[inline(always)]
pub fn pop_lsb(bb: &mut u64) -> usize {
    let sq = bb.trailing_zeros() as usize;
    *bb &= *bb - 1;
    sq
}

pub fn square_name(sq: usize) -> String {
    let file = (b'a' + (sq % 8) as u8) as char;
    let rank = (b'1' + (sq / 8) as u8) as char;
    format!("{file}{rank}")
}

pub fn parse_square(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() != 2 {
        return None;
    }
    let f = b[0].wrapping_sub(b'a');
    let r = b[1].wrapping_sub(b'1');
    if f < 8 && r < 8 {
        Some((r * 8 + f) as usize)
    } else {
        None
    }
}

// Move flags (stored in the top 4 bits of a move).
pub const QUIET: u16 = 0;
pub const DOUBLE_PUSH: u16 = 1;
pub const KING_CASTLE: u16 = 2;
pub const QUEEN_CASTLE: u16 = 3;
pub const CAPTURE: u16 = 4;
pub const EP_CAPTURE: u16 = 5;
/// Promotion bit. The low two bits pick the piece: 0 knight, 1 bishop, 2 rook, 3 queen.
pub const PROMO: u16 = 8;

/// A move packed into 16 bits: from (6 bits), to (6 bits), flags (4 bits).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Move(pub u16);

impl Move {
    /// a1a1 can never be a real move, so it doubles as "no move".
    pub const NULL: Move = Move(0);

    #[inline(always)]
    pub const fn new(from: usize, to: usize, flags: u16) -> Move {
        Move(from as u16 | ((to as u16) << 6) | (flags << 12))
    }

    #[inline(always)]
    pub const fn from(self) -> usize {
        (self.0 & 63) as usize
    }

    #[inline(always)]
    pub const fn to(self) -> usize {
        ((self.0 >> 6) & 63) as usize
    }

    #[inline(always)]
    pub const fn flags(self) -> u16 {
        self.0 >> 12
    }

    #[inline(always)]
    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn is_capture(self) -> bool {
        self.flags() & CAPTURE != 0
    }

    #[inline(always)]
    pub const fn is_promotion(self) -> bool {
        self.flags() & PROMO != 0
    }

    /// Piece kind a pawn promotes to (only meaningful for promotions).
    #[inline(always)]
    pub const fn promo_kind(self) -> usize {
        KNIGHT + (self.flags() & 3) as usize
    }

    /// Long algebraic notation as used by UCI, e.g. "e2e4" or "e7e8q".
    pub fn to_uci(self) -> String {
        if self.is_null() {
            return "0000".to_string();
        }
        let mut s = square_name(self.from()) + &square_name(self.to());
        if self.is_promotion() {
            s.push(b"nbrq"[(self.flags() & 3) as usize] as char);
        }
        s
    }
}
