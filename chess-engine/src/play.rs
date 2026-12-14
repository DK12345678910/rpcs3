//! A simple way to play against the engine in a terminal, no GUI needed.

use std::io::{self, BufRead, Write};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::board::Board;
use crate::search::{Limits, Searcher, MATE, MATE_BOUND};
use crate::types::*;

fn describe_score(score_for_white: i32) -> String {
    if score_for_white >= MATE_BOUND {
        format!("White mates in {}", (MATE - score_for_white + 1) / 2)
    } else if score_for_white <= -MATE_BOUND {
        format!("Black mates in {}", (MATE + score_for_white + 1) / 2)
    } else {
        format!("{:+.2} (plus is good for White)", score_for_white as f64 / 100.0)
    }
}

fn game_over(board: &Board, hashes: &[u64]) -> Option<String> {
    if board.legal_moves().is_empty() {
        if board.in_check() {
            let winner = if board.side == WHITE { "Black" } else { "White" };
            return Some(format!("Checkmate! {winner} wins."));
        }
        return Some("Stalemate. The game is a draw.".into());
    }
    if board.halfmove >= 100 {
        return Some("Draw by the 50-move rule.".into());
    }
    if board.insufficient_material() {
        return Some("Draw: neither side has enough pieces left to checkmate.".into());
    }
    if hashes.iter().filter(|&&h| h == board.hash).count() >= 3 {
        return Some("Draw by threefold repetition.".into());
    }
    None
}

pub fn play(human_is_white: bool, think_ms: u64) {
    let mut searcher = Searcher::new(64, Arc::new(AtomicBool::new(false)));
    searcher.verbose = false;
    let mut board = Board::startpos();
    let mut hashes = vec![board.hash];
    let mut history: Vec<Board> = Vec::new();

    println!("Ferrum: you are playing {}.", if human_is_white { "White" } else { "Black" });
    println!("Type moves as start square + end square, e.g. e2e4 or g1f3.");
    println!("Castling is the king's move (e1g1), promotion adds a letter (e7e8q).");
    println!("Other commands: help (list legal moves), undo, quit.");
    println!("Capital letters are White, small letters are Black.\n");

    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        println!("{}", board.pretty(!human_is_white));
        if let Some(result) = game_over(&board, &hashes) {
            println!("{result}");
            break;
        }
        if board.in_check() {
            println!("Check!");
        }

        let human_turn = (board.side == WHITE) == human_is_white;
        if human_turn {
            print!("Your move: ");
            io::stdout().flush().ok();
            let Some(Ok(input)) = lines.next() else { break };
            let input = input.trim();
            match input {
                "quit" | "exit" => break,
                "help" => {
                    let moves: Vec<String> = board.legal_moves().iter().map(|m| m.to_uci()).collect();
                    println!("Legal moves: {}\n", moves.join(" "));
                }
                "undo" => {
                    // Take back your last move and the engine's reply.
                    if history.len() >= 2 {
                        history.pop();
                        board = history.pop().expect("checked length");
                        hashes.truncate(hashes.len() - 2);
                    } else {
                        println!("Nothing to undo.\n");
                    }
                }
                text => match board.parse_move(text) {
                    Some(m) => {
                        history.push(board);
                        board.make_move(m);
                        hashes.push(board.hash);
                    }
                    None => println!("'{text}' is not a legal move here. Type 'help' to see the legal moves.\n"),
                },
            }
        } else {
            println!("Ferrum is thinking...");
            let limits = Limits { movetime: Some(think_ms), ..Default::default() };
            let result = searcher.search(&board, &hashes, &limits);
            let for_white = if board.side == WHITE { result.score } else { -result.score };
            println!(
                "Ferrum plays {}   (looked {} half-moves ahead, evaluation {})\n",
                result.best_move.to_uci(),
                result.depth,
                describe_score(for_white)
            );
            history.push(board);
            board.make_move(result.best_move);
            hashes.push(board.hash);
        }
    }
}
