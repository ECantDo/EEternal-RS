use crate::platform::Instant;
use crate::threads::ThreadPool;
use crate::{
	board::{Board, generate_moves::AllMoves, make_move::UpdateThreats},
	search::search_types::SharedData,
	settings::Settings,
	time_manager::{Limits, TimeManager},
	types::{
		color::Color,
		move_list::MoveEntry,
		{piece::PieceType, square::Square},
	},
};
use std::{
	io::{self, BufRead, Write},
	sync::{
		Arc,
		atomic::Ordering,
		mpsc::{self, Receiver, Sender},
	},
};

/// The `SharedData` for `listen` and `message_loop`: node counts for every thread the pool allows, and
/// `stop` set, which means "not searching" between searches
pub fn new_shared() -> Arc<SharedData> {
	let shared = SharedData::with_threads(ThreadPool::max_threads());
	shared.stop.store(true, Ordering::Relaxed);
	Arc::new(shared)
}

/// Stdin on its own thread, the main loop on this one (it's busy for a whole search), like Reckless
pub fn run_uci() {
	let shared = new_shared();
	let (tx, rx) = mpsc::channel();

	let listener = Arc::clone(&shared);
	std::thread::spawn(move || {
		for line in io::stdin().lock().lines() {
			let line = match line {
				Ok(l) => l,
				Err(e) => {
					crate::errln!("Error! {e}");
					break;
				}
			};
			if !listen(&line, &listener, &tx) {
				return;
			}
		}
		// EOF
		listen("quit", &listener, &tx);
	});

	message_loop(shared, rx);
}

/// Handles what can't wait for the main loop (`isready`, `stop`, `quit`) and queues the rest for it, like
/// Reckless's stdin listener. Natively it's a thread reading stdin; on wasm it's the UCI worker. Returns
/// false after `quit`.
pub fn listen(line: &str, shared: &SharedData, tx: &Sender<String>) -> bool {
	let line = line.trim();
	match line {
		"isready" => crate::outln!("readyok"),
		"stop" => shared.stop.store(true, Ordering::Relaxed),
		"quit" => {
			shared.stop.store(true, Ordering::Relaxed);
			let _ = tx.send("quit".to_string());
			return false;
		}
		_ => {
			// According to the UCI specs, commands that are unexpected in the current state should be
			// ignored silently. (https://backscattering.de/chess/uci/#unexpected)
			if shared.stop.load(Ordering::Relaxed) {
				// Searching from here on, so a `stop` sent right behind the `go` isn't lost
				if line.split_whitespace().next() == Some("go") {
					shared.stop.store(false, Ordering::Relaxed);
				}
				let _ = tx.send(line.to_string());
			}
		}
	}
	true
}

/// Runs the commands `listen` queued, one at a time, until `quit`
pub fn message_loop(shared: Arc<SharedData>, rx: Receiver<String>) {
	let mut uci = Uci::new(shared);
	while let Ok(line) = rx.recv() {
		if !uci.handle(&line) {
			break;
		}
		io::stdout().flush().unwrap();
	}
}

struct Uci {
	board: Board,
	/// UCI_Chess960: castles print as king takes own rook (a 960 FEN switches the board to it anyway)
	chess960: bool,
	shared_data: Arc<SharedData>,
	threads: ThreadPool,
}

impl Uci {
	fn new(shared_data: Arc<SharedData>) -> Self {
		Self {
			board: Board::startpos(),
			chess960: false,
			threads: ThreadPool::new(Arc::clone(&shared_data)),
			shared_data,
		}
	}

	/// Returns false on `quit`
	fn handle(&mut self, line: &str) -> bool {
		let line = line.trim();
		if line.is_empty() {
			return true;
		}

		let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));

		match cmd {
			"uci" => {
				crate::outln!("id name EeternalRS_V{}", env!("CARGO_PKG_VERSION"));
				crate::outln!("id author ECanDo");
				crate::outln!("option name EvalFile type string default <empty>");
				crate::outln!(
					"option name Net type combo default {} var big var small",
					crate::nnue::DEFAULT_NET.name()
				);
				crate::outln!(
					"option name Hash type spin default {} min {} max {}",
					Settings::DEFAULT_TT_SIZE_MB,
					Settings::TT_MIN_SIZE,
					Settings::TT_MAX_SIZE
				);
				crate::outln!(
					"option name Threads type spin default 1 min 1 max {}",
					ThreadPool::available_threads()
				);
				crate::outln!("option name UCI_Chess960 type check default false");
				crate::outln!("option name UCI_ShowWDL type check default false");
				crate::outln!("option name MultiPV type spin default 1 min 1 max 256");
				crate::outln!("option name SyzygyPath type string default <empty>");
				crate::outln!("uciok");
			}
			"isready" => crate::outln!("readyok"),
			"ucinewgame" => {
				self.board = Board::startpos();
				// Fresh history/killers/PV for a new game.
				self.threads.clear();
			}
			"position" => handle_position(&mut self.board, rest, self.chess960),
			"go" => self.go(rest),
			"setoption" => self.handle_setoption(rest),
			"stop" => self.shared_data.stop.store(true, Ordering::Relaxed),
			"quit" => return false,
			"d" => crate::outln!("{}", self.board),
			"eval" => {
				// static NNUE eval of the current position, side to move relative (bullet's checkpoint eval matches it)
				let mut nnue = crate::nnue::NNUE::new();
				nnue.reset(&self.board);
				crate::outln!(
					"NNUE eval ({} net): {} cp",
					crate::nnue::active_net().name(),
					nnue.evaluate(&self.board)
				);
			}
			"bench" => {
				let args: Vec<&str> = rest.split_whitespace().collect();
				crate::utils::bench::bench::<true>(&args);
			}
			"permute" => {
				// offline: reorder a net's neurons for the sparse layer 1 (see nnue::permute_file)
				match rest.split_whitespace().collect::<Vec<_>>()[..] {
					[input, output, fens] => match crate::nnue::permute_file(input, output, fens) {
						Ok(summary) => println!("{summary}"),
						Err(e) => println!("permute failed: {e}"),
					},
					_ => println!("usage: permute <in.bin> <out.bin> <fens.txt>"),
				}
			}
			#[cfg(feature = "data_gen")]
			"datagen" => {
				let args: Vec<&str> = rest.split_whitespace().collect();
				crate::self_play::run(&args);
			}
			_ => {
				crate::errln!("Unknown option {}", line)
			} // ignore anything we don't handle yet (setoption, debug, etc.)
		}
		true
	}

	/// Blocks for the whole search; `listen` handles `stop` meanwhile
	fn go(&mut self, rest: &str) {
		let parts: Vec<&str> = rest.split_whitespace().collect();

		if parts.len() >= 1 && parts[0].contains("perft") {
			let start = Instant::now();
			let nodes: u64;
			let perft_depth: usize = parts.get(1).unwrap_or(&"4").parse().unwrap_or(4);
			if parts[0] == "perft" {
				nodes = self.board.perft(perft_depth);
			} else if parts[0] == "bulkperft" {
				nodes = self.board.perft_bulk(perft_depth);
			} else {
				nodes = 0;
			}
			crate::outln!("Nodes: {} \t | {} ms", nodes, start.elapsed().as_millis());
			self.shared_data.stop.store(true, Ordering::Relaxed);
			return;
		}

		let limits = parse_limits(self.board.side_to_move(), &*parts);

		for search_data in self.threads.vector.iter_mut() {
			search_data.set_board(&self.board);
			search_data.new_search();
			// Only the main thread keeps time: the helpers stop when it does
			search_data.time_manager = TimeManager::new(Limits::Infinite, 0, 0);
		}
		// TODO : Figure out overhead (guessing 15ms)
		self.threads.main_thread().time_manager =
			TimeManager::new(limits, self.board.full_move_number(), 15);

		let mv = self.threads.execute_searches();
		crate::outln!("bestmove {}", self.board.move_to_uci(mv));
		io::stdout().flush().unwrap();
	}

	fn handle_setoption(&mut self, rest: &str) {
		let Some(after_name) = rest.strip_prefix("name ") else {
			return;
		};

		let Some(value_idx) = after_name.find(" value ") else {
			return;
		};

		let name = after_name[..value_idx].trim();
		let value = after_name[value_idx + " value ".len()..].trim();

		if name.eq_ignore_ascii_case("EvalFile") {
			// GUIs may send the default back, so treat it as "use the embedded net"
			if value.is_empty() || value == "<empty>" {
				if crate::nnue::try_init_embedded() {
					crate::outln!("info string Using the embedded NNUE network");
				}
				return;
			}
			match crate::nnue::init_from_file(value) {
				Ok(net) => crate::outln!(
					"info string Loaded NNUE network from {value} as the {} net",
					net.name()
				),
				Err(e) => crate::errln!("info string {e}"),
			}
		} else if name.eq_ignore_ascii_case("Net") {
			// big: strongest per node; small: about 1.4x the speed (the default without AVX2)
			match crate::nnue::NetSize::parse(value) {
				Some(net) => {
					crate::nnue::set_net(net);
					crate::outln!("info string Using the {} net", net.name());
				}
				None => crate::errln!("info string Net is big or small, not {value}"),
			}
		} else if name.eq_ignore_ascii_case("Hash") {
			let parsed_value: usize = value.parse().unwrap_or(Settings::DEFAULT_TT_SIZE_MB);
			if parsed_value < Settings::TT_MIN_SIZE || parsed_value > Settings::TT_MAX_SIZE {
				crate::errln!("Invalid tt size");
				return;
			}
			// No search is running: this loop is the one that would be running it
			self.shared_data.resize_tt(parsed_value);
			crate::outln!("info string resized TT to {} mb", parsed_value);
		} else if name.eq_ignore_ascii_case("UCI_Chess960") {
			self.chess960 = value.eq_ignore_ascii_case("true");
			self.board
				.set_chess960(self.chess960 || self.board.is_chess960());
		} else if name.eq_ignore_ascii_case("SyzygyPath") {
			// No search is running: this loop is the one that would be running it
			match crate::tablebase::init(value) {
				0 if value.is_empty() || value == "<empty>" => crate::outln!("info string Syzygy tablebases off"),
				0 => crate::errln!("info string No Syzygy tablebases found in {value}"),
				n => crate::outln!("info string Loaded Syzygy tablebases up to {n} pieces"),
			}
		} else if name.eq_ignore_ascii_case("MultiPV") {
			let n = value.parse::<usize>().unwrap_or(1).clamp(1, 256);
			self.shared_data.multi_pv.store(n, Ordering::Relaxed);
		} else if name.eq_ignore_ascii_case("UCI_ShowWDL") {
			self.shared_data
				.show_wdl
				.store(value.eq_ignore_ascii_case("true"), Ordering::Relaxed);
		} else if name.eq_ignore_ascii_case("Threads") {
			match value.parse::<usize>() {
				Ok(n) if (1..=ThreadPool::available_threads()).contains(&n) => {
					self.threads.set_count(n);
					crate::outln!("info string Using {n} threads");
				}
				_ => crate::errln!(
					"info string Threads is 1 to {}, not {value}",
					ThreadPool::available_threads()
				),
			}
		}
	}
}

fn handle_position(board: &mut Board, rest: &str, chess960: bool) {
	let (pos_part, moves_part) = match rest.find("moves") {
		Some(i) => (rest[..i].trim(), Some(rest[i + "moves".len()..].trim())),
		None => (rest.trim(), None),
	};

	if pos_part == "startpos" {
		*board = Board::startpos();
	} else if let Some(fen) = pos_part.strip_prefix("fen ") {
		match Board::parse_fen_string(fen.trim()) {
			Ok(b) => *board = b,
			Err(e) => crate::errln!("bad fen: {e}"),
		}
	}
	if chess960 {
		board.set_chess960(true);
	}

	if let Some(moves_str) = moves_part {
		for mv_str in moves_str.split_whitespace() {
			match parse_uci_move(board, mv_str) {
				Some(move_entry) => board.make_move::<UpdateThreats>(move_entry.mv()),
				None => crate::errln!("illegal/unrecognized move: {mv_str}"),
			}
		}
	}
}

fn parse_limits(color: Color, tokens: &[&str]) -> Limits {
	if let ["infinite"] = tokens {
		return Limits::Infinite;
	}

	let mut main = None;
	let mut inc = None;
	let mut moves = None;

	for chunk in tokens.chunks(2) {
		if let [name, value] = *chunk {
			let Ok(value) = value.parse::<u64>() else {
				continue;
			};

			match name {
				"depth" if value > 0 => return Limits::Depth(value as i32),
				"movetime" if value > 0 => return Limits::Time(value),
				"nodes" if value > 0 => return Limits::Nodes(value),
				// "mate" if value > 0 => return Limits::Mate(value), // Can't mate search ...
				"wtime" if Color::White == color => main = Some(value),
				"btime" if Color::Black == color => main = Some(value),
				"winc" if Color::White == color => inc = Some(value),
				"binc" if Color::Black == color => inc = Some(value),
				"movestogo" => moves = Some(value),

				_ => continue,
			}
		}
	}

	if main.is_none() && inc.is_none() {
		return Limits::Infinite;
	}

	let main = main.unwrap_or_default();
	let inc = inc.unwrap_or_default();

	match moves {
		Some(moves) => Limits::Cyclic(main, inc, moves),
		None => Limits::Fischer(main, inc),
	}
}

/// Castles are accepted both ways: the king's move (e1g1) and king takes own rook (e1h1, what UCI_Chess960 sends).
/// An exact match comes first, so in Chess960 a plain king step (f1g1) isn't taken for a castle that ends there.
fn parse_uci_move(board: &mut Board, uci: &str) -> Option<MoveEntry> {
	if uci.len() < 4 {
		return None;
	}

	let from = Square::try_from(&uci[0..2]).ok()?;
	let to = Square::try_from(&uci[2..4]).ok()?;

	let promo = uci.as_bytes().get(4).and_then(|&b| match b {
		b'q' => Some(PieceType::Queen),
		b'r' => Some(PieceType::Rook),
		b'b' => Some(PieceType::Bishop),
		b'n' => Some(PieceType::Knight),
		_ => None,
	});

	let legal = board.generate_all_legal_moves::<AllMoves>();
	let promo_ok = |mv: crate::types::moves::Move| {
		!mv.is_promotion() || Some(mv.promotion_piece_type()) == promo
	};
	let exact = legal.into_iter().find(|entry| {
		let mv = entry.mv();
		mv.from() == from && mv.to() == to && !mv.is_castling() && promo_ok(mv)
	});
	exact.or_else(|| {
		legal.into_iter().find(|entry| {
			let mv = entry.mv();
			mv.is_castling()
				&& mv.from() == from
				&& (mv.to() == to
					|| board
						.castling_rook_squares(board.side_to_move(), mv.flag())
						.0 == to)
		})
	})
}
