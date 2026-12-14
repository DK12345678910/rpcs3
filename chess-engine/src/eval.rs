//! Static evaluation: how good is this position for the side to move?
//!
//! The core is a "tapered" piece-square evaluation using the published PeSTO
//! tables (by Ronald Friederich). Each piece gets a value that depends on its
//! square, once for the middlegame and once for the endgame, and the two are
//! blended by how much material is left. On top of that come a few classic
//! terms: pawn structure, passed pawns, mobility, rooks on open files,
//! the bishop pair, king safety and endgame helpers.
//!
//! Scores are in centipawns (100 = one pawn).

use crate::attacks::*;
use crate::board::Board;
use crate::types::*;

const MG_VALUE: [i32; 6] = [82, 337, 365, 477, 1025, 0];
const EG_VALUE: [i32; 6] = [94, 281, 297, 512, 936, 0];

/// How much each piece type counts towards the "middlegame-ness" (max 24).
const PHASE_INC: [i32; 6] = [0, 1, 1, 2, 4, 0];

// PeSTO tables, written from White's point of view with a8 first
// (so they read like a board diagram).
#[rustfmt::skip]
const MG_PST: [[i32; 64]; 6] = [
    [ // pawn
          0,   0,   0,   0,   0,   0,  0,   0,
         98, 134,  61,  95,  68, 126, 34, -11,
         -6,   7,  26,  31,  65,  56, 25, -20,
        -14,  13,   6,  21,  23,  12, 17, -23,
        -27,  -2,  -5,  12,  17,   6, 10, -25,
        -26,  -4,  -4, -10,   3,   3, 33, -12,
        -35,  -1, -20, -23, -15,  24, 38, -22,
          0,   0,   0,   0,   0,   0,  0,   0,
    ],
    [ // knight
        -167, -89, -34, -49,  61, -97, -15, -107,
         -73, -41,  72,  36,  23,  62,   7,  -17,
         -47,  60,  37,  65,  84, 129,  73,   44,
          -9,  17,  19,  53,  37,  69,  18,   22,
         -13,   4,  16,  13,  28,  19,  21,   -8,
         -23,  -9,  12,  10,  19,  17,  25,  -16,
         -29, -53, -12,  -3,  -1,  18, -14,  -19,
        -105, -21, -58, -33, -17, -28, -19,  -23,
    ],
    [ // bishop
        -29,   4, -82, -37, -25, -42,   7,  -8,
        -26,  16, -18, -13,  30,  59,  18, -47,
        -16,  37,  43,  40,  35,  50,  37,  -2,
         -4,   5,  19,  50,  37,  37,   7,  -2,
         -6,  13,  13,  26,  34,  12,  10,   4,
          0,  15,  15,  15,  14,  27,  18,  10,
          4,  15,  16,   0,   7,  21,  33,   1,
        -33,  -3, -14, -21, -13, -12, -39, -21,
    ],
    [ // rook
         32,  42,  32,  51, 63,  9,  31,  43,
         27,  32,  58,  62, 80, 67,  26,  44,
         -5,  19,  26,  36, 17, 45,  61,  16,
        -24, -11,   7,  26, 24, 35,  -8, -20,
        -36, -26, -12,  -1,  9, -7,   6, -23,
        -45, -25, -16, -17,  3,  0,  -5, -33,
        -44, -16, -20,  -9, -1, 11,  -6, -71,
        -19, -13,   1,  17, 16,  7, -37, -26,
    ],
    [ // queen
        -28,   0,  29,  12,  59,  44,  43,  45,
        -24, -39,  -5,   1, -16,  57,  28,  54,
        -13, -17,   7,   8,  29,  56,  47,  57,
        -27, -27, -16, -16,  -1,  17,  -2,   1,
         -9, -26,  -9, -10,  -2,  -4,   3,  -3,
        -14,   2, -11,  -2,  -5,   2,  14,   5,
        -35,  -8,  11,   2,   8,  15,  -3,   1,
         -1, -18,  -9,  10, -15, -25, -31, -50,
    ],
    [ // king
        -65,  23,  16, -15, -56, -34,   2,  13,
         29,  -1, -20,  -7,  -8,  -4, -38, -29,
         -9,  24,   2, -16, -20,   6,  22, -22,
        -17, -20, -12, -27, -30, -25, -14, -36,
        -49,  -1, -27, -39, -46, -44, -33, -51,
        -14, -14, -22, -46, -44, -30, -15, -27,
          1,   7,  -8, -64, -43, -16,   9,   8,
        -15,  36,  12, -54,   8, -28,  24,  14,
    ],
];

#[rustfmt::skip]
const EG_PST: [[i32; 64]; 6] = [
    [ // pawn
          0,   0,   0,   0,   0,   0,   0,   0,
        178, 173, 158, 134, 147, 132, 165, 187,
         94, 100,  85,  67,  56,  53,  82,  84,
         32,  24,  13,   5,  -2,   4,  17,  17,
         13,   9,  -3,  -7,  -7,  -8,   3,  -1,
          4,   7,  -6,   1,   0,  -5,  -1,  -8,
         13,   8,   8,  10,  13,   0,   2,  -7,
          0,   0,   0,   0,   0,   0,   0,   0,
    ],
    [ // knight
        -58, -38, -13, -28, -31, -27, -63, -99,
        -25,  -8, -25,  -2,  -9, -25, -24, -52,
        -24, -20,  10,   9,  -1,  -9, -19, -41,
        -17,   3,  22,  22,  22,  11,   8, -18,
        -18,  -6,  16,  25,  16,  17,   4, -18,
        -23,  -3,  -1,  15,  10,  -3, -20, -22,
        -42, -20, -10,  -5,  -2, -20, -23, -44,
        -29, -51, -23, -15, -22, -18, -50, -64,
    ],
    [ // bishop
        -14, -21, -11,  -8, -7,  -9, -17, -24,
         -8,  -4,   7, -12, -3, -13,  -4, -14,
          2,  -8,   0,  -1, -2,   6,   0,   4,
         -3,   9,  12,   9, 14,  10,   3,   2,
         -6,   3,  13,  19,  7,  10,  -3,  -9,
        -12,  -3,   8,  10, 13,   3,  -7, -15,
        -14, -18,  -7,  -1,  4,  -9, -15, -27,
        -23,  -9, -23,  -5, -9, -16,  -5, -17,
    ],
    [ // rook
        13, 10, 18, 15, 12,  12,   8,   5,
        11, 13, 13, 11, -3,   3,   8,   3,
         7,  7,  7,  5,  4,  -3,  -5,  -3,
         4,  3, 13,  1,  2,   1,  -1,   2,
         3,  5,  8,  4, -5,  -6,  -8, -11,
        -4,  0, -5, -1, -7, -12,  -8, -16,
        -6, -6,  0,  2, -9,  -9, -11,  -3,
        -9,  2,  3, -1, -5, -13,   4, -20,
    ],
    [ // queen
         -9,  22,  22,  27,  27,  19,  10,  20,
        -17,  20,  32,  41,  58,  25,  30,   0,
        -20,   6,   9,  49,  47,  35,  19,   9,
          3,  22,  24,  45,  57,  40,  57,  36,
        -18,  28,  19,  47,  31,  34,  39,  23,
        -16, -27,  15,   6,   9,  17,  10,   5,
        -22, -23, -30, -16, -16, -23, -36, -32,
        -33, -28, -22, -43,  -5, -32, -20, -41,
    ],
    [ // king
        -74, -35, -18, -18, -11,  15,   4, -17,
        -12,  17,  14,  17,  17,  38,  23,  11,
         10,  17,  23,  15,  20,  45,  44,  13,
         -8,  22,  24,  27,  26,  33,  26,   3,
        -18,  -4,  21,  24,  27,  23,   9, -11,
        -19,  -3,  11,  21,  23,  16,   7,  -9,
        -27, -11,   4,  13,  14,   4,  -5, -17,
        -53, -34, -21, -11, -28, -14, -24, -43,
    ],
];

/// Combines material and square bonus into one table per piece code (0..11),
/// indexed by our square numbering (a1 = 0).
const fn build_table(values: [i32; 6], pst: [[i32; 64]; 6]) -> [[i32; 64]; 12] {
    let mut out = [[0; 64]; 12];
    let mut k = 0;
    while k < 6 {
        let mut sq = 0;
        while sq < 64 {
            // The tables have a8 at index 0, so White flips the rank.
            out[k][sq] = values[k] + pst[k][sq ^ 56];
            out[6 + k][sq] = values[k] + pst[k][sq];
            sq += 1;
        }
        k += 1;
    }
    out
}

static MG_TABLE: [[i32; 64]; 12] = build_table(MG_VALUE, MG_PST);
static EG_TABLE: [[i32; 64]; 12] = build_table(EG_VALUE, EG_PST);

// Extra terms (middlegame, endgame).
const PASSED_MG: [i32; 8] = [0, 2, 5, 10, 20, 35, 55, 0];
const PASSED_EG: [i32; 8] = [0, 5, 10, 20, 35, 60, 90, 0];
const ISOLATED: (i32, i32) = (10, 15);
const DOUBLED: (i32, i32) = (10, 20);
const BISHOP_PAIR: (i32, i32) = (30, 50);
const ROOK_OPEN: (i32, i32) = (25, 10);
const ROOK_SEMI_OPEN: (i32, i32) = (12, 6);
const SHIELD_MISSING: i32 = 14;
const TEMPO: i32 = 10;

// Mobility: (typical number of squares, mg weight, eg weight) per piece type.
const MOBILITY: [(i32, i32, i32); 6] = [(0, 0, 0), (4, 4, 4), (6, 5, 5), (7, 2, 4), (13, 1, 2), (0, 0, 0)];
// How dangerous one attacked square next to the enemy king is, per piece type.
const KING_ATTACK_WEIGHT: [i32; 6] = [0, 2, 2, 3, 5, 0];

/// Material values used for endgame decisions (simple 1/3/3/5/9 scale).
const SIMPLE_VALUE: [i32; 6] = [100, 300, 300, 500, 900, 0];

fn non_pawn_material(b: &Board, c: usize) -> i32 {
    (KNIGHT..=QUEEN)
        .map(|k| b.pieces[c][k].count_ones() as i32 * SIMPLE_VALUE[k])
        .sum()
}

/// Distance from the centre, 0 (centre) to 6 (corner).
fn centre_distance(sq: usize) -> i32 {
    let f = (sq % 8) as i32;
    let r = (sq / 8) as i32;
    (3 - f).max(f - 4) + (3 - r).max(r - 4)
}

fn king_distance(a: usize, b: usize) -> i32 {
    let df = ((a % 8) as i32 - (b % 8) as i32).abs();
    let dr = ((a / 8) as i32 - (b / 8) as i32).abs();
    df + dr
}

/// Evaluates the position from the point of view of the side to move.
pub fn evaluate(b: &Board) -> i32 {
    let occ = b.occupied();
    let pawns = [b.pieces[WHITE][PAWN], b.pieces[BLACK][PAWN]];

    // Squares attacked by each side's pawns (pieces avoid these when moving).
    let pawn_attacks = [
        ((pawns[WHITE] << 7) & !FILE_MASKS[7]) | ((pawns[WHITE] << 9) & !FILE_MASKS[0]),
        ((pawns[BLACK] >> 9) & !FILE_MASKS[7]) | ((pawns[BLACK] >> 7) & !FILE_MASKS[0]),
    ];
    let king_sq = [b.king_sq(WHITE), b.king_sq(BLACK)];
    let king_zone = [
        KING_ATTACKS[king_sq[WHITE]] | bit(king_sq[WHITE]),
        KING_ATTACKS[king_sq[BLACK]] | bit(king_sq[BLACK]),
    ];

    let mut mg = [0i32; 2];
    let mut eg = [0i32; 2];
    let mut phase = 0;
    // attack_units[c]: pressure colour c puts on the enemy king.
    let mut attack_units = [0i32; 2];
    let mut attackers = [0i32; 2];

    for c in [WHITE, BLACK] {
        let them = c ^ 1;
        let own = b.colors[c];
        let safe = !own & !pawn_attacks[them];

        for kind in PAWN..=KING {
            let mut bb = b.pieces[c][kind];
            while bb != 0 {
                let sq = pop_lsb(&mut bb);
                let code = c * 6 + kind;
                mg[c] += MG_TABLE[code][sq];
                eg[c] += EG_TABLE[code][sq];
                phase += PHASE_INC[kind];

                let attacks = match kind {
                    PAWN => {
                        let file = sq % 8;
                        if pawns[c] & ADJACENT_FILES[file] == 0 {
                            mg[c] -= ISOLATED.0;
                            eg[c] -= ISOLATED.1;
                        }
                        if PASSED_MASKS[c][sq] & pawns[them] == 0 {
                            let rel_rank = if c == WHITE { sq / 8 } else { 7 - sq / 8 };
                            mg[c] += PASSED_MG[rel_rank];
                            eg[c] += PASSED_EG[rel_rank];
                        }
                        continue;
                    }
                    KNIGHT => KNIGHT_ATTACKS[sq],
                    BISHOP => bishop_attacks(sq, occ),
                    ROOK => {
                        let file = FILE_MASKS[sq % 8];
                        if file & pawns[c] == 0 {
                            if file & pawns[them] == 0 {
                                mg[c] += ROOK_OPEN.0;
                                eg[c] += ROOK_OPEN.1;
                            } else {
                                mg[c] += ROOK_SEMI_OPEN.0;
                                eg[c] += ROOK_SEMI_OPEN.1;
                            }
                        }
                        rook_attacks(sq, occ)
                    }
                    QUEEN => queen_attacks(sq, occ),
                    _ => continue,
                };

                let (typical, w_mg, w_eg) = MOBILITY[kind];
                let count = (attacks & safe).count_ones() as i32;
                mg[c] += (count - typical) * w_mg;
                eg[c] += (count - typical) * w_eg;

                let near_king = (attacks & king_zone[them]).count_ones() as i32;
                if near_king > 0 {
                    attackers[c] += 1;
                    attack_units[c] += near_king * KING_ATTACK_WEIGHT[kind];
                }
            }
        }

        // Doubled pawns.
        for file in 0..8 {
            let n = (pawns[c] & FILE_MASKS[file]).count_ones() as i32;
            if n > 1 {
                mg[c] -= DOUBLED.0 * (n - 1);
                eg[c] -= DOUBLED.1 * (n - 1);
            }
        }

        if b.pieces[c][BISHOP].count_ones() >= 2 {
            mg[c] += BISHOP_PAIR.0;
            eg[c] += BISHOP_PAIR.1;
        }

        // Pawn shield in front of a castled-looking king.
        let ksq = king_sq[c];
        let rel_rank = if c == WHITE { ksq / 8 } else { 7 - ksq / 8 };
        if rel_rank <= 1 {
            let kf = ksq % 8;
            let shield_ranks = if c == WHITE {
                RANK_MASKS[rel_rank + 1] | RANK_MASKS[rel_rank + 2]
            } else {
                RANK_MASKS[6 - rel_rank] | RANK_MASKS[5 - rel_rank]
            };
            for f in kf.saturating_sub(1)..=(kf + 1).min(7) {
                if pawns[c] & FILE_MASKS[f] & shield_ranks == 0 {
                    mg[c] -= SHIELD_MISSING;
                }
            }
        }
    }

    // King safety: several pieces aiming at the king (with a queen around)
    // is much worse than one, so the penalty grows with the square.
    for c in [WHITE, BLACK] {
        if attackers[c] >= 2 && b.pieces[c][QUEEN] != 0 {
            let u = attack_units[c].min(50);
            mg[c] += (u * u * 18 / 100).min(450);
        }
    }

    let mg_score = mg[WHITE] - mg[BLACK];
    let eg_score = eg[WHITE] - eg[BLACK];
    let mg_phase = phase.min(24);
    let mut score = (mg_score * mg_phase + eg_score * (24 - mg_phase)) / 24;

    score = endgame_adjust(b, score);

    let relative = if b.side == WHITE { score } else { -score };
    relative + TEMPO
}

/// Endgame knowledge: drawish material, and "mop-up" to help finish off a
/// lone king (push it to the edge and bring our own king closer).
fn endgame_adjust(b: &Board, score: i32) -> i32 {
    if score == 0 {
        return 0;
    }
    let strong = if score > 0 { WHITE } else { BLACK };
    let weak = strong ^ 1;
    let strong_np = non_pawn_material(b, strong);
    let weak_np = non_pawn_material(b, weak);

    if b.pieces[strong][PAWN] == 0 {
        // Without pawns you need about a rook more to win.
        if strong_np - weak_np < 400 {
            return score / 8;
        }
        // Two knights cannot force mate.
        if b.pieces[weak][PAWN] == 0
            && weak_np == 0
            && strong_np == 600
            && b.pieces[strong][KNIGHT].count_ones() == 2
        {
            return score / 16;
        }
    }

    // Mop-up against a bare king.
    if b.colors[weak] == b.pieces[weak][KING] && strong_np >= 500 {
        let wk = b.king_sq(weak);
        let sk = b.king_sq(strong);
        let bonus = 10 * centre_distance(wk) + 4 * (14 - king_distance(wk, sk));
        return if strong == WHITE { score + bonus } else { score - bonus };
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_position_is_balanced() {
        let b = Board::startpos();
        assert_eq!(evaluate(&b), TEMPO);
    }

    #[test]
    fn evaluation_is_symmetric() {
        // The same position with colours swapped should score the same for the side to move.
        let pairs = [
            (
                "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
                "rnbqkb1r/pppp1ppp/5n2/4p3/4P3/2N5/PPPP1PPP/R1BQKBNR b KQkq - 2 3",
            ),
            ("8/5k2/8/3P4/8/8/5K2/8 w - - 0 1", "8/5k2/8/8/3p4/8/5K2/8 b - - 0 1"),
        ];
        for (a, b) in pairs {
            let ea = evaluate(&Board::from_fen(a).unwrap());
            let eb = evaluate(&Board::from_fen(b).unwrap());
            assert_eq!(ea, eb, "{a} vs {b}");
        }
    }

    #[test]
    fn extra_queen_is_winning() {
        let b = Board::from_fen("4k3/8/8/8/8/8/8/3QK3 w - - 0 1").unwrap();
        assert!(evaluate(&b) > 800);
    }
}
