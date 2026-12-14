#!/usr/bin/env python3
"""Play a match between Ferrum and Stockfish set to a limited Elo.

Needs python-chess (pip install chess) and a Stockfish binary.

Example:
    python3 tools/match.py --elo 1500 --tc 10+0.1 --concurrency 3

Each opening is played twice so both engines get each side of it.
Stockfish's UCI_Elo setting is calibrated against the CCRL engine rating list,
so it is a stand-in for a human of that rating, not an exact match.
"""

import argparse
import concurrent.futures
import math
import time

import chess
import chess.engine
import chess.pgn

OPENINGS = [
    ("Ruy Lopez", "e2e4 e7e5 g1f3 b8c6 f1b5"),
    ("Italian", "e2e4 e7e5 g1f3 b8c6 f1c4"),
    ("Sicilian Najdorf-ish", "e2e4 c7c5 g1f3 d7d6"),
    ("Closed Sicilian", "e2e4 c7c5 b1c3 b8c6"),
    ("Open Sicilian", "e2e4 c7c5 g1f3 b8c6 d2d4 c5d4 f3d4"),
    ("French", "e2e4 e7e6 d2d4 d7d5"),
    ("Caro-Kann", "e2e4 c7c6 d2d4 d7d5"),
    ("Scandinavian", "e2e4 d7d5 e4d5 d8d5"),
    ("Alekhine", "e2e4 g8f6 e4e5 f6d5"),
    ("Pirc", "e2e4 d7d6 d2d4 g8f6 b1c3 g7g6"),
    ("King's Gambit", "e2e4 e7e5 f2f4"),
    ("Queen's Gambit Declined", "d2d4 d7d5 c2c4 e7e6"),
    ("Queen's Gambit Accepted", "d2d4 d7d5 c2c4 d5c4"),
    ("King's Indian", "d2d4 g8f6 c2c4 g7g6 b1c3 f8g7"),
    ("Nimzo-Indian", "d2d4 g8f6 c2c4 e7e6 b1c3 f8b4"),
    ("London", "d2d4 d7d5 c1f4 g8f6"),
    ("Dutch", "d2d4 f7f5 g2g3 g8f6"),
    ("English", "c2c4 e7e5 b1c3 g8f6"),
    ("Symmetrical English", "c2c4 c7c5 g1f3 b8c6"),
    ("Reti", "g1f3 d7d5 g2g3 g8f6"),
]


def parse_tc(tc):
    base, _, inc = tc.partition("+")
    return float(base), float(inc or 0)


def play_game(args, opening_name, opening_moves, ferrum_white, game_no):
    base, inc = parse_tc(args.tc)
    board = chess.Board()
    for uci in opening_moves.split():
        board.push_uci(uci)

    ferrum = chess.engine.SimpleEngine.popen_uci(args.engine)
    stockfish = chess.engine.SimpleEngine.popen_uci(args.stockfish)
    stockfish.configure({"UCI_LimitStrength": True, "UCI_Elo": args.elo, "Threads": 1, "Hash": 16})
    engines = {chess.WHITE: ferrum if ferrum_white else stockfish, chess.BLACK: stockfish if ferrum_white else ferrum}
    clock = {chess.WHITE: base, chess.BLACK: base}
    result, reason = None, None

    try:
        while not board.is_game_over(claim_draw=True):
            if board.ply() >= 400:
                result, reason = "1/2-1/2", "move limit"
                break
            side = board.turn
            limit = chess.engine.Limit(
                white_clock=clock[chess.WHITE], black_clock=clock[chess.BLACK],
                white_inc=inc, black_inc=inc,
            )
            start = time.monotonic()
            played = engines[side].play(board, limit)
            used = time.monotonic() - start
            clock[side] -= used
            if clock[side] < 0:
                result = "0-1" if side == chess.WHITE else "1-0"
                reason = "time forfeit"
                break
            clock[side] += inc
            if played.move is None or played.move not in board.legal_moves:
                result = "0-1" if side == chess.WHITE else "1-0"
                reason = f"illegal move {played.move}"
                break
            board.push(played.move)
    finally:
        ferrum.quit()
        stockfish.quit()

    if result is None:
        outcome = board.outcome(claim_draw=True)
        result = outcome.result()
        reason = outcome.termination.name.lower()

    game = chess.pgn.Game.from_board(board)
    game.headers["Event"] = f"Ferrum vs Stockfish (UCI_Elo {args.elo}), {args.tc}"
    game.headers["Round"] = str(game_no)
    game.headers["White"] = "Ferrum" if ferrum_white else f"Stockfish {args.elo}"
    game.headers["Black"] = f"Stockfish {args.elo}" if ferrum_white else "Ferrum"
    game.headers["Result"] = result
    game.headers["Opening"] = opening_name
    game.headers["Termination"] = reason

    if result == "1/2-1/2":
        ferrum_points = 0.5
    else:
        white_won = result == "1-0"
        ferrum_points = 1.0 if white_won == ferrum_white else 0.0
    return game_no, opening_name, ferrum_white, result, reason, ferrum_points, game


def elo_diff(score):
    return -400 * math.log10(1 / score - 1)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--engine", default="target/release/ferrum")
    p.add_argument("--stockfish", default="stockfish")
    p.add_argument("--elo", type=int, default=1500)
    p.add_argument("--tc", default="10+0.1", help="base seconds + increment, e.g. 60+0.6")
    p.add_argument("--rounds", type=int, default=len(OPENINGS), help="openings to use (each played twice)")
    p.add_argument("--concurrency", type=int, default=2)
    p.add_argument("--pgn", default=None, help="file to save the games to")
    args = p.parse_args()

    jobs = []
    n = 0
    for i in range(args.rounds):
        name, moves = OPENINGS[i % len(OPENINGS)]
        for ferrum_white in (True, False):
            n += 1
            jobs.append((name, moves, ferrum_white, n))

    wins = draws = losses = 0
    games = []
    print(f"Ferrum vs Stockfish UCI_Elo={args.elo}, {len(jobs)} games at {args.tc}")
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.concurrency) as pool:
        futures = [pool.submit(play_game, args, *job) for job in jobs]
        for f in concurrent.futures.as_completed(futures):
            game_no, name, ferrum_white, result, reason, pts, game = f.result()
            games.append((game_no, game))
            if pts == 1:
                wins += 1
            elif pts == 0.5:
                draws += 1
            else:
                losses += 1
            colour = "White" if ferrum_white else "Black"
            print(f"  game {game_no:>3}: Ferrum as {colour:<5} {result:<7} ({reason}, {name})  "
                  f"running total +{wins} ={draws} -{losses}", flush=True)

    total = wins + draws + losses
    score = (wins + 0.5 * draws) / total
    if 0 < score < 1:
        estimate = f"about {elo_diff(score):+.0f} Elo vs Stockfish UCI_Elo {args.elo}"
    else:
        estimate = "too one-sided to estimate an Elo gap; try a higher --elo"
    print(f"\nFinal: +{wins} ={draws} -{losses}  score {100 * score:.1f}%  ({estimate})")

    if args.pgn:
        with open(args.pgn, "w") as fh:
            for _, game in sorted(games, key=lambda g: g[0]):
                print(game, file=fh, end="\n\n")
        print(f"Games saved to {args.pgn}")


if __name__ == "__main__":
    main()
