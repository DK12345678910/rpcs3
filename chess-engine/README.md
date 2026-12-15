# Ferrum

Ferrum is a chess engine written in Rust. It plays full, legal chess
(castling, en passant, promotion, draws by repetition and the 50-move rule)
and is strong enough to beat a 1500-rated player comfortably.

It speaks **UCI**, the standard language chess programs use to talk to
engines, so you can load it into any chess GUI. It also has a simple
built-in mode for playing it in a terminal.

## How strong is it?

Ferrum was tested against Stockfish 16 with Stockfish's strength turned
down using its `UCI_Elo` setting. Each match used 20 different openings,
played once with each colour.

| Opponent                  | Time control      | Games | Ferrum won | Drawn | Lost | Score |
|---------------------------|-------------------|------:|-----------:|------:|-----:|------:|
| Stockfish at 1500 Elo     | 10 s + 0.1 s/move |    40 |         40 |     0 |    0 |  100% |
| Stockfish at 2000 Elo     | 10 s + 0.1 s/move |    40 |         40 |     0 |    0 |  100% |
| Stockfish at 2500 Elo     | 10 s + 0.1 s/move |    40 |         31 |     6 |    3 |   85% |
| Stockfish at 1500 Elo     | 60 s + 0.6 s/move |    12 |         12 |     0 |    0 |  100% |

An 85% score means Ferrum is roughly 300 Elo stronger than the 2500
setting at that speed. Every one of the 52 games against the 1500 setting
ended with Ferrum delivering checkmate. The last row uses the slower time
control that Stockfish's Elo setting is calibrated at.

Two honest caveats:

* Stockfish's Elo setting is tuned against computer rating lists, not
  human ratings, so "Stockfish at 1500" is a stand-in for a 1500 human,
  not an exact copy of one.
* Human ratings differ between sites (FIDE, chess.com, Lichess), but the
  margin here is big enough that this does not change the answer.

You can rerun these matches yourself; see "Testing" below.

## Building it

1. Install Rust from <https://rustup.rs> (one command on Linux and macOS,
   an installer on Windows).
2. In this folder, run:

   ```
   cargo build --release
   ```

The engine is then at `target/release/ferrum` (`ferrum.exe` on Windows).

## Playing against it

### In a terminal

```
cargo run --release -- play                 # you play White
cargo run --release -- play --black         # you play Black
cargo run --release -- play --time 5        # give Ferrum 5 seconds a move
```

Type moves as the start square followed by the end square, for example
`e2e4` or `g1f3`. To castle, move the king two squares (`e1g1`).
To promote, add the piece letter (`e7e8q` for a queen). Type `help` to
list your legal moves, `undo` to take a move back and `quit` to stop.
Capital letters on the board are White's pieces, small letters are Black's.

### In a chess GUI (nicer)

Any UCI chess GUI works, for example
[En Croissant](https://encroissant.org),
[Cute Chess](https://cutechess.com) or
[Arena](http://www.playwitharena.de).
Add a new engine and point it at the `ferrum` program you built.
The only setting is `Hash` (memory for the transposition table, in MB;
the default of 64 is fine).

## How it works (the short version)

A chess engine has two jobs: **looking ahead** (the search) and
**judging positions** (the evaluation).

**Looking ahead.** Ferrum imagines every move it could make, then every
reply, then every reply to that, and so on, building a "tree" of possible
futures. It assumes both sides always pick their best move (this is called
*minimax*). The tree grows incredibly fast, so Ferrum uses tricks to skip
the branches that cannot matter:

* **Alpha-beta pruning**: once one move is proven worse than a move already
  found, stop looking at it.
* **Iterative deepening**: search 1 move ahead, then 2, then 3, and so on
  until time runs out. Each search makes the next one faster.
* **Transposition table**: remember positions already analysed, since the
  same position can arrive by different move orders.
* **Move ordering**: look at the most promising moves first (captures that
  win material, moves that worked well elsewhere). Alpha-beta prunes far
  more when good moves come first.
* **Quiescence search**: never stop thinking halfway through an exchange of
  pieces. At the end of each line, keep checking captures until things are
  calm.
* **Null-move pruning, late move reductions and futility pruning**: spend
  less effort on moves that are very unlikely to be good.

**Judging positions.** When the search stops, Ferrum scores the position
in "centipawns" (100 = one pawn). It counts material and uses tables that
say how good each piece is on each square (knights like the centre, kings
like safety early and activity late). It blends a middlegame score and an
endgame score depending on how many pieces are left. It also adds points
for passed pawns, active pieces, rooks on open files and the bishop pair,
and takes points off for weak pawns and an exposed king.

## Files

| File                | What it does                                              |
|---------------------|-----------------------------------------------------------|
| `src/types.rs`      | Pieces, squares and how a move is stored                  |
| `src/attacks.rs`    | Pre-computed tables of which squares each piece attacks   |
| `src/board.rs`      | The board, FEN reading, making moves, position hashing    |
| `src/movegen.rs`    | Generating moves, plus the perft correctness tests        |
| `src/eval.rs`       | The evaluation (judging positions)                        |
| `src/search.rs`     | The search (looking ahead) and time management            |
| `src/tt.rs`         | The transposition table                                   |
| `src/uci.rs`        | The UCI protocol for chess GUIs                           |
| `src/play.rs`       | Terminal play mode                                        |
| `tools/match.py`    | Script that plays matches against Stockfish               |

## Testing

```
cargo test --release
```

This runs 17 tests, including **perft**: counting every position reachable
a few moves ahead from six tricky test positions and checking the totals
against published numbers (for example, 4,865,609 positions after 5 moves
from the start). If move generation had even one bug, such as a wrong
castling or en passant rule, these numbers would not match.

Other handy commands:

```
./target/release/ferrum bench        # search 8 positions, report speed
./target/release/ferrum perft 5      # perft from the start position
```

To replay the strength test (needs Python, `pip install chess`, and a
Stockfish program):

```
python3 tools/match.py --stockfish /path/to/stockfish --elo 1500 --tc 10+0.1 --pgn games.pgn
```

## Credits

The piece-square tables come from Ronald Friederich's PeSTO evaluation,
as published on the Chess Programming Wiki.
