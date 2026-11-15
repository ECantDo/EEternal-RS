//! Self-play training data for the NNUE, written as viriformat (what bullet's `ViriBinpackLoader` reads).
//! Only compiled with `--features data_gen`. Run it from UCI:
//!
//!     datagen <threads> <nodes> <games per thread> <output prefix> [self | adversarial]
//!     datagen 20 5000 10000 data/run1      -> data/run1_0.vf ... data/run1_19.vf
//!
//! `adversarial`: every game is the big (1024) net against the small (512) one, each with its own search state and
//! hash, colours swapped every game; each move is recorded with the eval of the side that played it. Builds with the
//! `datagen_adversarial` feature default to it, so the datagen client (which doesn't pass a mode) can run either.
//!
//! A viriformat game is the starting position plus every move played with the eval of the position it
//! was played from (white-relative), and the result. Every move has to be recorded, so nothing is
//! skipped here: in check / captures / extreme evals get filtered when training instead (bullet's
//! viriformat `Filter`). The files can just be concatenated (`cat`) to merge them.
//!
//! Ported from chessEngine's `generateTrainingData` (self_play_training.cpp).

use std::{
	fs::File,
	io::{BufWriter, Write},
	sync::{Arc, atomic::Ordering},
	time::{SystemTime, UNIX_EPOCH},
};

use viriformat::{
	chess::{
		board::{Board as ViriBoard, DrawType, GameOutcome, WinType},
		chessmove::{Move as ViriMove, MoveFlags},
		piece::PieceType as ViriPieceType,
		types::Square as ViriSquare,
	},
	dataformat::Game,
};

use crate::{
	board::{Board, generate_moves::AllMoves},
	nnue::NetSize,
	search::{
		NoOutput,
		search_types::{SearchData, SharedData},
		start_search,
	},
	time_manager::{Limits, TimeManager},
	types::{color::Color, moves::Move, score::Score, square::Square},
};

const STARTPOS: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

// TODO: tune these (chessEngine's values for now)
const OPENING_PLIES_MIN: u64 = 8;
const OPENING_PLIES_MAX: u64 = 14;
const OPENING_MAX_EVAL: i32 = 500; // throw the opening away if it's this lopsided
const OPENING_CHECK_NODES: u64 = 10000; // double check that the opening isn't horrible
const MAX_PLIES: usize = 256; // Games longer than this are less good
const WIN_ADJ_EVAL: i32 = 1500; // |eval| at least this ...
const WIN_ADJ_PLIES: u32 = 4; // ... this many plies in a row: win for that side
const MATE_ADJ_PLIES: u32 = 2; // a mate score from both sides' searches in a row (the mating side, then the mated one): win
// Training skips positions before this game ply (viriformat's Filter::min_ply, counted from the start position, the
// random opening included), so moves searched before it only need to keep the game going: they get a tenth of the nodes
const TRAIN_MIN_PLY: usize = 16;
const PRE_TRAIN_NODES_DIV: u64 = 10;
const DRAW_ADJ_MIN_PLY: usize = 40; // after move 40 ...
const DRAW_ADJ_EVAL: i32 = 15; // ... |eval| at most this ...
const DRAW_ADJ_PLIES: u32 = 8; // ... this many plies in a row: draw
const HASH_MB: usize = 16;

/// Who plays the games
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pairing {
	/// One search state and net for both sides (the net `set_net` picks)
	SelfPlay,
	/// The big net against the small net, each with its own search state and hash
	BigVsSmall,
}

impl Pairing {
	/// `datagen_adversarial` builds default to big vs small (the client runs `datagen` without a mode)
	const DEFAULT: Pairing = if cfg!(feature = "datagen_adversarial") {
		Pairing::BigVsSmall
	} else {
		Pairing::SelfPlay
	};

	fn parse(s: &str) -> Option<Self> {
		match s {
			"self" => Some(Pairing::SelfPlay),
			"adversarial" => Some(Pairing::BigVsSmall),
			_ => None,
		}
	}
}

/// Where the games start, before the random opening moves
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Openings {
	/// The normal start position
	Standard,
	/// Double Fischer Random: each side gets its own Chess960 back rank (960 x 960 start positions)
	Dfrc,
}

impl Openings {
	/// `datagen_dfrc` builds default to DFRC (the client runs `datagen` without a mode)
	const DEFAULT: Openings = if cfg!(feature = "datagen_dfrc") {
		Openings::Dfrc
	} else {
		Openings::Standard
	};

	fn parse(s: &str) -> Option<Self> {
		match s {
			"standard" => Some(Openings::Standard),
			"dfrc" => Some(Openings::Dfrc),
			_ => None,
		}
	}
}

/// Chess960 start position `n` (0..960, Scharnagl numbering: 518 is the normal start), as the back rank's pieces from
/// the a-file to the h-file, upper case
fn chess960_back_rank(mut n: usize) -> [u8; 8] {
	let mut rank = [0u8; 8];
	rank[(n % 4) * 2 + 1] = b'B'; // light-squared bishop: b, d, f or h
	n /= 4;
	rank[(n % 4) * 2] = b'B'; // dark-squared bishop: a, c, e or g
	n /= 4;
	// the rest go on the empty squares, in order: the queen, the knights, then rook, king, rook
	let place = |rank: &mut [u8; 8], nth_empty: usize, piece: u8| {
		let sq = (0..8).filter(|&f| rank[f] == 0).nth(nth_empty).unwrap();
		rank[sq] = piece;
	};
	place(&mut rank, n % 6, b'Q');
	n /= 6;
	const KNIGHTS: [(usize, usize); 10] = [
		(0, 1),
		(0, 2),
		(0, 3),
		(0, 4),
		(1, 2),
		(1, 3),
		(1, 4),
		(2, 3),
		(2, 4),
		(3, 4),
	];
	let (a, b) = KNIGHTS[n];
	place(&mut rank, b, b'N'); // the later one first, so the earlier one's index still counts the same squares
	place(&mut rank, a, b'N');
	for piece in [b'R', b'K', b'R'] {
		place(&mut rank, 0, piece);
	}
	rank
}

/// A DFRC start position: white's back rank from Chess960 position `white`, black's from `black`, Shredder-FEN castling
fn dfrc_fen(white: usize, black: usize) -> String {
	let (w, b) = (chess960_back_rank(white), chess960_back_rank(black));
	let rooks = |rank: &[u8; 8]| {
		(0..8)
			.rev()
			.filter(|&f| rank[f] == b'R')
			.map(|f| (b'a' + f as u8) as char)
			.collect::<String>()
	};
	format!(
		"{}/pppppppp/8/8/8/8/PPPPPPPP/{} w {}{} - 0 1",
		String::from_utf8(b.to_ascii_lowercase()).unwrap(),
		String::from_utf8(w.to_vec()).unwrap(),
		rooks(&w).to_ascii_uppercase(),
		rooks(&b),
	)
}

/// xorshift64*: good enough for picking opening moves, and no `rand` dependency
struct Rng(u64);

impl Rng {
	fn new(seed: u64) -> Self {
		Self(seed | 1)
	}

	fn next(&mut self) -> u64 {
		self.0 ^= self.0 >> 12;
		self.0 ^= self.0 << 25;
		self.0 ^= self.0 >> 27;
		self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
	}

	/// 0..n
	fn below(&mut self, n: u64) -> u64 {
		self.next() % n
	}
}

/// Converts an engine move to viriformat's encoding. `board` is the position *before* the move.
/// Viriformat writes castling as "king takes its own rook" (to = the rook's square, not g1/c1).
pub fn move_to_viri(mv: Move, board: &Board) -> ViriMove {
	let sq = |s: Square| ViriSquare::new(s as u8).expect("square out of range");
	let from = sq(mv.from());

	if mv.is_castling() {
		let (rook_from, _) = board.castling_rook_squares(board.side_to_move(), mv.flag());
		ViriMove::new_with_flags(from, sq(rook_from), MoveFlags::Castle)
	} else if mv.is_en_passant() {
		ViriMove::new_with_flags(from, sq(mv.to()), MoveFlags::EnPassant)
	} else if mv.is_promotion() {
		// Same order on both sides: Pawn, Knight, Bishop, Rook, Queen
		let piece =
			ViriPieceType::new(mv.promotion_piece_type() as u8).expect("bad promotion piece");
		ViriMove::new_with_promo(from, sq(mv.to()), piece)
	} else {
		ViriMove::new(from, sq(mv.to()))
	}
}

fn legal_moves(board: &Board) -> Vec<Move> {
	(&board.generate_all_legal_moves::<AllMoves>())
		.into_iter()
		.map(|entry| entry.mv())
		.collect()
}

/// A fixed-node search with no output, like `bench`. Returns the best move and its score from the
/// side to move's point of view.
fn search(search_data: &mut SearchData, board: &Board, nodes: u64) -> (Move, i32) {
	search_data.shared_data.nodes.reset();
	search_data.shared_data.stop.store(false, Ordering::Relaxed);
	search_data.set_board(board);
	search_data.new_search();
	search_data.time_manager = TimeManager::new(Limits::Nodes(nodes), board.full_move_number(), 0);

	let mv = start_search::<NoOutput>(search_data);
	(mv, search_data.root_move.score)
}

const fn white_relative(score: i32, stm: Color) -> i32 {
	match stm {
		Color::White => score,
		Color::Black => -score,
	}
}

/// Plies since the start position (what viriformat's filter compares with TRAIN_MIN_PLY). Datagen games start from
/// Board::startpos(), whose move counter is plies played: full_move_number() is that / 2, and the side to move the rest.
fn game_ply(board: &Board) -> usize {
	board.full_move_number() * 2 + usize::from(board.side_to_move() == Color::Black)
}

/// Startpos (or a random DFRC position) plus a few random moves, played on both boards (the engine's and viriformat's).
/// `None` if a random move ran into mate/stalemate or the position came out too lopsided.
fn random_opening(
	rng: &mut Rng,
	search_data: &mut SearchData,
	openings: Openings,
) -> Option<(Board, ViriBoard)> {
	let mut viri = ViriBoard::new();
	let mut board = match openings {
		Openings::Standard => {
			viri.set_from_fen(STARTPOS, false).expect("startpos");
			Board::startpos()
		}
		Openings::Dfrc => {
			let fen = dfrc_fen(rng.below(960) as usize, rng.below(960) as usize);
			viri.set_from_fen(&fen, true).expect("DFRC start position");
			let mut board = Board::parse_fen_string(&fen).expect("DFRC start position");
			board.set_chess960(true); // 518 vs 518 is the normal start, still with 960 castling for viriformat's sake
			board
		}
	};

	let plies = OPENING_PLIES_MIN + rng.below(OPENING_PLIES_MAX - OPENING_PLIES_MIN + 1);
	for _ in 0..plies {
		let moves = legal_moves(&board);
		if moves.is_empty() {
			return None;
		}
		let mv = moves[rng.below(moves.len() as u64) as usize];
		// Doubles as a check on move_to_viri: viriformat refuses an illegal move
		assert!(
			viri.make_move_simple(move_to_viri(mv, &board)),
			"viriformat rejected {}",
			mv.to_uci()
		);
		board.make_move(mv);
	}

	if legal_moves(&board).is_empty() {
		return None;
	}
	let (_, score) = search(search_data, &board, OPENING_CHECK_NODES);
	(score.abs() <= OPENING_MAX_EVAL).then_some((board, viri))
}

/// Plays one game from `board` and records every move with its white-relative eval.
/// `search` plays the side to move (one search state, or the one whose turn it is).
fn play_game(
	mut board: Board,
	start: &ViriBoard,
	mut search: impl FnMut(&Board) -> (Move, i32),
) -> Game {
	let mut game = Game::new(start);
	let mut win_streak = 0;
	let mut draw_streak = 0;
	let mut mate_streak = 0;
	let mut mate_winner = 0;

	let outcome = loop {
		if legal_moves(&board).is_empty() {
			break if !board.in_check() {
				GameOutcome::Draw(DrawType::Stalemate)
			} else if board.side_to_move() == Color::White {
				GameOutcome::BlackWin(WinType::Mate)
			} else {
				GameOutcome::WhiteWin(WinType::Mate)
			};
		}
		// TODO: is_draw also covers insufficient material and repetition; split them if you want the exact type
		if board.is_draw() {
			break GameOutcome::Draw(DrawType::FiftyMoves);
		}
		if game.len() >= MAX_PLIES {
			break GameOutcome::Draw(DrawType::Adjudication);
		}

		let stm = board.side_to_move();
		let (mv, score) = search(&board);
		if mv.is_none() {
			break GameOutcome::Draw(DrawType::Adjudication); // shouldn't happen with legal moves left
		}
		let white_score = white_relative(score, stm);

		// Mate scores don't fit an i16 eval; clamp them, the training filter (max_eval) drops them
		game.add_move(
			move_to_viri(mv, &board),
			white_score.clamp(-32000, 32000) as i16,
		);
		board.make_move(mv);

		// Adjudication. A mate score isn't trained on (the filter drops it), so once both sides' searches agree on the
		// mate the game ends there instead of playing it out
		let mate = score.abs() >= Score::MATE_IN_MAX;
		let winner = white_score.signum();
		mate_streak = if mate && (mate_streak == 0 || winner == mate_winner) {
			mate_streak + 1
		} else {
			u32::from(mate)
		};
		mate_winner = winner;
		if mate_streak >= MATE_ADJ_PLIES {
			break if white_score > 0 {
				GameOutcome::WhiteWin(WinType::Adjudication)
			} else {
				GameOutcome::BlackWin(WinType::Adjudication)
			};
		}
		win_streak = if !mate && white_score.abs() >= WIN_ADJ_EVAL {
			win_streak + 1
		} else {
			0
		};
		draw_streak = if game.len() >= DRAW_ADJ_MIN_PLY && white_score.abs() <= DRAW_ADJ_EVAL {
			draw_streak + 1
		} else {
			0
		};

		if win_streak >= WIN_ADJ_PLIES {
			break if white_score > 0 {
				GameOutcome::WhiteWin(WinType::Adjudication)
			} else {
				GameOutcome::BlackWin(WinType::Adjudication)
			};
		}
		if draw_streak >= DRAW_ADJ_PLIES {
			break GameOutcome::Draw(DrawType::Adjudication);
		}
	};

	game.set_outcome(outcome);
	game
}

/// One worker: its own TT/search state (the node counter lives in SharedData, so it can't be shared
/// between threads) and its own output file.
/// A worker's search state: its own TT/history (cleared between games), on a pinned net or the global one.
fn searcher(net: Option<NetSize>) -> SearchData {
	let shared_data = SharedData::new();
	shared_data.tt.resize(HASH_MB);
	let mut search_data = SearchData::new(Arc::new(shared_data));
	search_data.nnue.force_net(net);
	search_data.reset_for_new_game();
	search_data
}

fn worker(
	id: usize,
	nodes: u64,
	games: u64,
	path: String,
	pairing: Pairing,
	openings: Openings,
) -> std::io::Result<u64> {
	let seed = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |d| d.as_nanos() as u64);
	let mut rng = Rng::new(seed ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
	let mut out = BufWriter::new(File::create(&path)?);
	let mut positions = 0;

	// One set of search state per thread, cleared between games. A new SharedData/SearchData every game
	// meant allocating and freeing ~33 MB (two TTs, the history and PV tables) per game, and on 100+ thread
	// machines the kernel's bookkeeping for that serialised the threads: cores mostly idle, each thread 8-10x
	// slower than on a 20-thread desktop.
	// Self-play: one searcher on the global net. Big vs small: [0] the big net, [1] the small one.
	let mut searchers: Vec<SearchData> = match pairing {
		Pairing::SelfPlay => vec![searcher(None)],
		Pairing::BigVsSmall => vec![searcher(Some(NetSize::Big)), searcher(Some(NetSize::Small))],
	};

	for n in 1..=games {
		// Fresh history/TT every game, like chessEngine's globalTT.clear()
		if n > 1 {
			for search_data in &mut searchers {
				search_data.reset_for_new_game();
				Arc::get_mut(&mut search_data.shared_data)
					.expect("a datagen worker's SharedData isn't shared")
					.tt
					.clear();
			}
		}

		let (board, viri) = loop {
			if let Some(opening) = random_opening(&mut rng, &mut searchers[0], openings) {
				break opening;
			}
		};
		// Big vs small: the big net takes white in odd games, black in even ones
		let big_color = if n % 2 == 1 {
			Color::White
		} else {
			Color::Black
		};
		let game = play_game(board, &viri, |board| {
			let i = if searchers.len() == 1 || board.side_to_move() == big_color {
				0
			} else {
				1
			};
			search(
				&mut searchers[i],
				board,
				if game_ply(board) < TRAIN_MIN_PLY {
					(nodes / PRE_TRAIN_NODES_DIV).max(1)
				} else {
					nodes
				},
			)
		});
		positions += game.len() as u64;
		game.serialise_into(&mut out)?;

		if n % 100 == 0 {
			out.flush()?;
			println!("info string datagen thread {id}: {n}/{games} games, {positions} positions");
		}
	}

	out.flush()?;
	Ok(positions)
}

/// `datagen <threads> <nodes> <games per thread> <output prefix> [self|adversarial] [standard|dfrc]`
pub fn run(args: &[&str]) {
	let threads: usize = args.first().and_then(|v| v.parse().ok()).unwrap_or(1);
	let nodes: u64 = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(5000);
	// optional modes after the prefix, any order: self / adversarial, standard / dfrc
	let (mut pairing, mut openings) = (Pairing::DEFAULT, Openings::DEFAULT);
	for m in args.iter().skip(4) {
		if let Some(p) = Pairing::parse(m) {
			pairing = p;
		} else if let Some(o) = Openings::parse(m) {
			openings = o;
		} else {
			println!(
				"info string datagen: modes are self / adversarial and standard / dfrc, not {m}"
			);
			return;
		}
	}
	let games: u64 = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(100);
	let prefix = args.get(3).copied().unwrap_or("datagen").to_string();

	let who = match pairing {
		Pairing::SelfPlay => "self-play",
		Pairing::BigVsSmall => "big (1024) vs small (512) net",
	};
	let start = if openings == Openings::Dfrc {
		", DFRC openings"
	} else {
		""
	};
	println!(
		"info string datagen: {threads} threads x {games} games at {nodes} nodes, {who}{start} -> {prefix}_<n>.vf"
	);

	let handles: Vec<_> = (0..threads)
		.map(|id| {
			let path = format!("{prefix}_{id}.vf");
			std::thread::spawn(move || worker(id, nodes, games, path, pairing, openings))
		})
		.collect();

	let mut total = 0;
	for handle in handles {
		match handle.join() {
			Ok(Ok(positions)) => total += positions,
			Ok(Err(e)) => println!("info string datagen thread failed: {e}"),
			Err(_) => println!("info string datagen thread panicked"),
		}
	}
	println!("info string datagen done: {total} positions");
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn chess960_numbering() {
		assert_eq!(&chess960_back_rank(518), b"RNBQKBNR");
		assert_eq!(&chess960_back_rank(0), b"BBQNNRKR");
		assert_eq!(&chess960_back_rank(959), b"RKRNNQBB");
		let mut seen = std::collections::HashSet::new();
		for n in 0..960 {
			let rank = chess960_back_rank(n);
			assert!(seen.insert(rank), "position {n} repeats");
			let file = |p: u8| rank.iter().position(|&c| c == p).unwrap();
			let rooks: Vec<usize> = (0..8).filter(|&f| rank[f] == b'R').collect();
			assert!(
				rooks[0] < file(b'K') && file(b'K') < rooks[1],
				"{n}: king not between the rooks"
			);
			let bishops: Vec<usize> = (0..8).filter(|&f| rank[f] == b'B').collect();
			assert_ne!(
				bishops[0] % 2,
				bishops[1] % 2,
				"{n}: bishops on the same colour"
			);
		}
	}

	#[test]
	fn dfrc_positions_load() {
		assert_eq!(
			dfrc_fen(518, 518),
			"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w HAha - 0 1"
		);
		let mut rng = Rng::new(7);
		for _ in 0..200 {
			let fen = dfrc_fen(rng.below(960) as usize, rng.below(960) as usize);
			let board = Board::parse_fen_string(&fen).unwrap();
			assert!(legal_moves(&board).len() >= 18, "{fen}"); // every start position has 18-21 moves
			ViriBoard::new().set_from_fen(&fen, true).unwrap();
		}
	}
}
