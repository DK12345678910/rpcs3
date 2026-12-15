//! Pre-computed attack tables. Everything here is built at compile time.
//!
//! Sliding pieces (bishops, rooks, queens) use the "classical" ray method:
//! walk a ray until the first blocker and cut the ray off there.

use crate::types::*;

const fn gen_leaper(deltas: &[(i32, i32)]) -> [u64; 64] {
    let mut table = [0u64; 64];
    let mut sq = 0;
    while sq < 64 {
        let r = (sq / 8) as i32;
        let f = (sq % 8) as i32;
        let mut i = 0;
        while i < deltas.len() {
            let nr = r + deltas[i].0;
            let nf = f + deltas[i].1;
            if nr >= 0 && nr < 8 && nf >= 0 && nf < 8 {
                table[sq] |= 1u64 << (nr * 8 + nf) as u32;
            }
            i += 1;
        }
        sq += 1;
    }
    table
}

pub static KNIGHT_ATTACKS: [u64; 64] = gen_leaper(&[
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
]);

pub static KING_ATTACKS: [u64; 64] = gen_leaper(&[
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
]);

/// PAWN_ATTACKS[colour][sq]: squares a pawn of that colour on `sq` attacks.
pub static PAWN_ATTACKS: [[u64; 64]; 2] = [
    gen_leaper(&[(1, -1), (1, 1)]),
    gen_leaper(&[(-1, -1), (-1, 1)]),
];

// Ray directions as (rank step, file step).
// The first four increase the square index, the last four decrease it.
const DIRS: [(i32, i32); 8] = [
    (1, 0),   // 0: N
    (1, 1),   // 1: NE
    (0, 1),   // 2: E
    (1, -1),  // 3: NW
    (-1, 0),  // 4: S
    (-1, -1), // 5: SW
    (0, -1),  // 6: W
    (-1, 1),  // 7: SE
];

const fn gen_rays() -> [[u64; 64]; 8] {
    let mut table = [[0u64; 64]; 8];
    let mut d = 0;
    while d < 8 {
        let mut sq = 0;
        while sq < 64 {
            let mut r = (sq / 8) as i32 + DIRS[d].0;
            let mut f = (sq % 8) as i32 + DIRS[d].1;
            while r >= 0 && r < 8 && f >= 0 && f < 8 {
                table[d][sq] |= 1u64 << (r * 8 + f) as u32;
                r += DIRS[d].0;
                f += DIRS[d].1;
            }
            sq += 1;
        }
        d += 1;
    }
    table
}

static RAYS: [[u64; 64]; 8] = gen_rays();

#[inline(always)]
fn positive_ray(dir: usize, sq: usize, occ: u64) -> u64 {
    let ray = RAYS[dir][sq];
    let blockers = ray & occ;
    if blockers != 0 {
        ray ^ RAYS[dir][blockers.trailing_zeros() as usize]
    } else {
        ray
    }
}

#[inline(always)]
fn negative_ray(dir: usize, sq: usize, occ: u64) -> u64 {
    let ray = RAYS[dir][sq];
    let blockers = ray & occ;
    if blockers != 0 {
        ray ^ RAYS[dir][63 - blockers.leading_zeros() as usize]
    } else {
        ray
    }
}

#[inline(always)]
pub fn rook_attacks(sq: usize, occ: u64) -> u64 {
    positive_ray(0, sq, occ)
        | positive_ray(2, sq, occ)
        | negative_ray(4, sq, occ)
        | negative_ray(6, sq, occ)
}

#[inline(always)]
pub fn bishop_attacks(sq: usize, occ: u64) -> u64 {
    positive_ray(1, sq, occ)
        | positive_ray(3, sq, occ)
        | negative_ray(5, sq, occ)
        | negative_ray(7, sq, occ)
}

#[inline(always)]
pub fn queen_attacks(sq: usize, occ: u64) -> u64 {
    rook_attacks(sq, occ) | bishop_attacks(sq, occ)
}

// ---------------------------------------------------------------------------
// Masks used by the evaluation.
// ---------------------------------------------------------------------------

pub const FILE_A: u64 = 0x0101_0101_0101_0101;

const fn gen_files() -> [u64; 8] {
    let mut t = [0u64; 8];
    let mut f = 0;
    while f < 8 {
        t[f] = FILE_A << f;
        f += 1;
    }
    t
}

const fn gen_ranks() -> [u64; 8] {
    let mut t = [0u64; 8];
    let mut r = 0;
    while r < 8 {
        t[r] = 0xFFu64 << (8 * r);
        r += 1;
    }
    t
}

pub static FILE_MASKS: [u64; 8] = gen_files();
pub static RANK_MASKS: [u64; 8] = gen_ranks();

const fn gen_adjacent_files() -> [u64; 8] {
    let files = gen_files();
    let mut t = [0u64; 8];
    let mut f = 0;
    while f < 8 {
        if f > 0 {
            t[f] |= files[f - 1];
        }
        if f < 7 {
            t[f] |= files[f + 1];
        }
        f += 1;
    }
    t
}

/// Files next to a file (not including the file itself).
pub static ADJACENT_FILES: [u64; 8] = gen_adjacent_files();

const fn gen_passed() -> [[u64; 64]; 2] {
    let mut t = [[0u64; 64]; 2];
    let mut sq = 0;
    while sq < 64 {
        let r = (sq / 8) as i32;
        let f = (sq % 8) as i32;
        let mut rr = 0;
        while rr < 8 {
            let mut ff = f - 1;
            while ff <= f + 1 {
                if ff >= 0 && ff < 8 {
                    let s = (rr * 8 + ff) as u32;
                    if rr > r {
                        t[WHITE][sq] |= 1u64 << s;
                    }
                    if rr < r {
                        t[BLACK][sq] |= 1u64 << s;
                    }
                }
                ff += 1;
            }
            rr += 1;
        }
        sq += 1;
    }
    t
}

/// Squares in front of a pawn (same and adjacent files) that enemy pawns must
/// not occupy for the pawn to count as passed.
pub static PASSED_MASKS: [[u64; 64]; 2] = gen_passed();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_stop_at_blockers() {
        // Rook on a1 with a blocker on a4 and d1.
        let occ = bit(24) | bit(3);
        let att = rook_attacks(0, occ);
        assert_eq!(att, bit(8) | bit(16) | bit(24) | bit(1) | bit(2) | bit(3));
        // Bishop on d4 on an empty board sees 13 squares.
        assert_eq!(bishop_attacks(27, 0).count_ones(), 13);
        assert_eq!(KNIGHT_ATTACKS[0].count_ones(), 2);
        assert_eq!(KING_ATTACKS[27].count_ones(), 8);
    }
}
