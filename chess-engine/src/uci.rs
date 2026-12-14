//! The UCI protocol: how chess GUIs talk to the engine over stdin/stdout.
//! Spec: https://www.shredderchess.com/chess-features/uci-universal-chess-interface.html

use std::io::{self, BufRead};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use crate::board::Board;
use crate::eval::evaluate;
use crate::movegen::perft_divide;
use crate::search::{Limits, Searcher};

pub const ENGINE_NAME: &str = "Ferrum 1.0";
const DEFAULT_HASH_MB: usize = 64;

pub struct Engine {
    board: Board,
    hashes: Vec<u64>,
    searcher: Option<Box<Searcher>>,
    thread: Option<JoinHandle<Box<Searcher>>>,
    stop: Arc<AtomicBool>,
}

impl Engine {
    pub fn new() -> Engine {
        let stop = Arc::new(AtomicBool::new(false));
        let board = Board::startpos();
        Engine {
            board,
            hashes: vec![board.hash],
            searcher: Some(Searcher::new(DEFAULT_HASH_MB, stop.clone())),
            thread: None,
            stop,
        }
    }

    /// Ends any running search (a GUI should have sent "stop" already, but an
    /// endless "go infinite" search must never block the next command) and
    /// takes the searcher back from the search thread.
    fn wait(&mut self) {
        if let Some(handle) = self.thread.take() {
            self.stop.store(true, Ordering::Relaxed);
            self.searcher = Some(handle.join().expect("search thread panicked"));
        }
    }

    fn searcher(&mut self) -> &mut Searcher {
        self.wait();
        self.searcher.as_mut().expect("searcher is available")
    }

    pub fn run(&mut self) {
        let stdin = io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let line = line.trim();
            let cmd = line.split_whitespace().next().unwrap_or("");
            match cmd {
                "uci" => {
                    println!("id name {ENGINE_NAME}");
                    println!("id author the Ferrum authors");
                    println!("option name Hash type spin default {DEFAULT_HASH_MB} min 1 max 4096");
                    println!("option name Clear Hash type button");
                    println!("uciok");
                }
                "isready" => println!("readyok"),
                "ucinewgame" => {
                    self.searcher().clear();
                    self.board = Board::startpos();
                    self.hashes = vec![self.board.hash];
                }
                "position" => {
                    self.wait();
                    self.set_position(line);
                }
                "go" => {
                    self.wait();
                    self.go(line);
                }
                "stop" => self.wait(),
                "setoption" => self.set_option(line),
                "quit" => break,
                // Extra commands that are handy when testing by hand.
                "d" | "display" => {
                    println!("{}", self.board.pretty(false));
                    println!("FEN: {}", self.board.to_fen());
                    println!("Hash: {:016x}", self.board.hash);
                }
                "eval" => println!("Static evaluation (side to move): {} cp", evaluate(&self.board)),
                "perft" => {
                    let depth = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(4);
                    let start = Instant::now();
                    let mut total = 0;
                    for (m, n) in perft_divide(&self.board, depth) {
                        println!("{}: {}", m.to_uci(), n);
                        total += n;
                    }
                    println!("\nNodes: {total}  ({} ms)", start.elapsed().as_millis());
                }
                "bench" => {
                    let depth = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
                    self.wait();
                    bench(depth);
                }
                "" => {}
                other => println!("info string unknown command '{other}'"),
            }
        }
        self.wait();
    }

    fn set_position(&mut self, line: &str) {
        let rest = line["position".len()..].trim();
        let (setup, moves) = match rest.find("moves") {
            Some(i) => (rest[..i].trim(), Some(&rest[i + "moves".len()..])),
            None => (rest, None),
        };
        let board = if setup.starts_with("startpos") {
            Board::startpos()
        } else if let Some(fen) = setup.strip_prefix("fen") {
            match Board::from_fen(fen.trim()) {
                Ok(b) => b,
                Err(e) => {
                    println!("info string invalid FEN: {e}");
                    return;
                }
            }
        } else {
            println!("info string expected 'startpos' or 'fen'");
            return;
        };

        self.board = board;
        self.hashes = vec![board.hash];
        if let Some(moves) = moves {
            for text in moves.split_whitespace() {
                match self.board.parse_move(text) {
                    Some(m) => {
                        self.board.make_move(m);
                        self.hashes.push(self.board.hash);
                    }
                    None => {
                        println!("info string illegal move '{text}'");
                        break;
                    }
                }
            }
        }
    }

    fn go(&mut self, line: &str) {
        let limits = parse_go(line);
        let mut searcher = self.searcher.take().expect("searcher is available");
        self.stop.store(false, Ordering::Relaxed);
        let board = self.board;
        let hashes = self.hashes.clone();
        let handle = thread::Builder::new()
            .name("search".into())
            .stack_size(64 * 1024 * 1024)
            .spawn(move || {
                let result = searcher.search(&board, &hashes, &limits);
                println!("bestmove {}", result.best_move.to_uci());
                searcher
            })
            .expect("could not start the search thread");
        self.thread = Some(handle);
    }

    fn set_option(&mut self, line: &str) {
        let lower = line.to_ascii_lowercase();
        let name_start = lower.find("name").map(|i| i + 4);
        let value_start = lower.find("value");
        let Some(name_start) = name_start else { return };
        let name = match value_start {
            Some(v) if v > name_start => lower[name_start..v].trim().to_string(),
            _ => lower[name_start..].trim().to_string(),
        };
        let value = value_start.map(|v| line[v + 5..].trim().to_string());
        match name.as_str() {
            "hash" => {
                if let Some(mb) = value.and_then(|v| v.parse::<usize>().ok()) {
                    self.searcher().tt.resize(mb.clamp(1, 4096));
                }
            }
            "clear hash" => self.searcher().clear(),
            _ => println!("info string unknown option '{name}'"),
        }
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

pub fn parse_go(line: &str) -> Limits {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let mut l = Limits::default();
    let mut i = 1;
    while i < tokens.len() {
        let value = tokens.get(i + 1).and_then(|s| s.parse::<i64>().ok());
        let as_ms = value.map(|v| v.max(0) as u64);
        match tokens[i] {
            "wtime" => l.wtime = as_ms,
            "btime" => l.btime = as_ms,
            "winc" => l.winc = as_ms,
            "binc" => l.binc = as_ms,
            "movestogo" => l.movestogo = as_ms,
            "movetime" => l.movetime = as_ms,
            "nodes" => l.nodes = as_ms,
            "depth" => l.depth = value.map(|v| v.clamp(1, 100) as i32),
            "infinite" | "ponder" => l.infinite = true,
            _ => {}
        }
        i += 1;
    }
    l
}

/// Searches a fixed set of positions to a fixed depth and reports the speed.
pub fn bench(depth: i32) {
    const POSITIONS: [&str; 8] = [
        crate::board::START_FEN,
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        "r1bqkb1r/pp3ppp/2n1pn2/2pp4/3P4/2PBPN2/PP3PPP/RNBQK2R w KQkq - 0 6",
        "6k1/5ppp/8/8/3r4/8/5PPP/3R2K1 w - - 0 1",
    ];
    let stop = Arc::new(AtomicBool::new(false));
    let mut searcher = Searcher::new(16, stop);
    searcher.verbose = false;
    let start = Instant::now();
    let mut total = 0;
    for fen in POSITIONS {
        let b = Board::from_fen(fen).expect("bench FEN is valid");
        searcher.clear();
        let r = searcher.search(&b, &[b.hash], &Limits { depth: Some(depth), ..Default::default() });
        println!("{:>10} nodes  best {:<6} {}", r.nodes, r.best_move.to_uci(), fen);
        total += r.nodes;
    }
    let ms = start.elapsed().as_millis().max(1) as u64;
    println!("\n{total} nodes {} nps ({ms} ms)", total * 1000 / ms);
}
