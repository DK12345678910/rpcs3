//! Ferrum: a UCI chess engine.
//!
//! Run with no arguments to speak UCI (for chess GUIs), or:
//!   ferrum play [--black] [--time SECONDS]   play in the terminal
//!   ferrum bench [DEPTH]                     speed / sanity benchmark
//!   ferrum perft DEPTH [FEN]                 count move-generation leaf nodes

mod attacks;
mod board;
mod eval;
mod movegen;
mod play;
mod search;
mod tt;
mod types;
mod uci;

use std::time::Instant;

fn usage() {
    println!("{}", uci::ENGINE_NAME);
    println!("Usage:");
    println!("  ferrum                         start in UCI mode (for chess GUIs)");
    println!("  ferrum play [--black] [--time SECONDS]");
    println!("                                 play against the engine in this terminal");
    println!("  ferrum bench [DEPTH]           benchmark a fixed set of positions");
    println!("  ferrum perft DEPTH [FEN]       count positions DEPTH moves ahead");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("play") => {
            let human_is_white = !args.iter().any(|a| a == "--black");
            let seconds = args
                .iter()
                .position(|a| a == "--time")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(2.0);
            play::play(human_is_white, (seconds * 1000.0).max(10.0) as u64);
        }
        Some("bench") => {
            let depth = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
            uci::bench(depth);
        }
        Some("perft") => {
            let depth = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
            let fen = if args.len() > 2 { args[2..].join(" ") } else { board::START_FEN.to_string() };
            match board::Board::from_fen(&fen) {
                Ok(b) => {
                    let start = Instant::now();
                    let n = movegen::perft(&b, depth);
                    let ms = start.elapsed().as_millis().max(1);
                    println!("perft({depth}) = {n}  ({ms} ms, {} nps)", n as u128 * 1000 / ms);
                }
                Err(e) => println!("Invalid FEN: {e}"),
            }
        }
        Some("help") | Some("--help") | Some("-h") => usage(),
        _ => uci::Engine::new().run(),
    }
}
