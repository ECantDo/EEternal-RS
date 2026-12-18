//! Syzygy endgame tablebases, probed through Fathom (deps/fathom, MIT licence, by Ronald de Man, basil00 and
//! Jon Dart; compiled by build/build.rs). Off until the `SyzygyPath` UCI option names a folder of .rtbw/.rtbz files.
//!
//! Two uses, the usual pair:
//!  - at the root (`rank_root`): every legal move ranked by DTZ (WDL if the DTZ files are missing), and only the
//!    best-ranked moves are searched, so a won TB ending is converted and a drawn one never lost
//!  - in the search (`probe_wdl`): right after a capture or pawn move (50-move counter at 0) in a position with few
//!    enough pieces, the WDL result replaces searching it
//! Neither works with castling rights left (the tables don't have them).
//! Without the `syzygy` feature (or on wasm, where build.rs skips Fathom) everything here says "no tablebases".

use std::ffi::{CString, c_char};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::board::Board;
use crate::board::generate_moves::AllMoves;
use crate::types::tt::{Bound, TranspositionTable};
use crate::types::{
	MAX_PLY,
	color::Color,
	moves::Move,
	piece::PieceType,
	score::Score,
	square::Square,
};

// Fathom's results (tbprobe.h)
const TB_LOSS: u32 = 0;
const TB_BLESSED_LOSS: u32 = 1;
const TB_DRAW: u32 = 2;
const TB_CURSED_WIN: u32 = 3;
const TB_WIN: u32 = 4;
const TB_RESULT_FAILED: u32 = 0xFFFF_FFFF;
const TB_MAX_MOVES: usize = 192 + 1;
const TB_MAX_PLY: usize = 256;

#[repr(C)]
struct TbRootMove {
	mv: u16,
	pv: [u16; TB_MAX_PLY],
	pv_size: u32,
	tb_score: i32,
	tb_rank: i32,
}

#[repr(C)]
struct TbRootMoves {
	size: u32,
	moves: [TbRootMove; TB_MAX_MOVES],
}

#[cfg(syzygy)]
unsafe extern "C" {
	static TB_LARGEST: u32;
	fn tb_init(path: *const c_char) -> bool;
	fn tb_probe_wdl_impl(
		white: u64,
		black: u64,
		kings: u64,
		queens: u64,
		rooks: u64,
		bishops: u64,
		knights: u64,
		pawns: u64,
		ep: u32,
		turn: bool,
	) -> u32;
	fn tb_probe_root_dtz(
		white: u64,
		black: u64,
		kings: u64,
		queens: u64,
		rooks: u64,
		bishops: u64,
		knights: u64,
		pawns: u64,
		rule50: u32,
		castling: u32,
		ep: u32,
		turn: bool,
		has_repeated: bool,
		use_rule50: bool,
		results: *mut TbRootMoves,
	) -> i32;
	fn tb_probe_root_wdl(
		white: u64,
		black: u64,
		kings: u64,
		queens: u64,
		rooks: u64,
		bishops: u64,
		knights: u64,
		pawns: u64,
		rule50: u32,
		castling: u32,
		ep: u32,
		turn: bool,
		use_rule50: bool,
		results: *mut TbRootMoves,
	) -> i32;

	fn tb_probe_dtz_impl(
		white: u64, black: u64, kings: u64, queens: u64, rooks: u64,
		bishops: u64, knights: u64, pawns: u64, ep: u32, turn: bool, success: *mut i32,
	) -> i32;
}

/// Pieces (kings included) in the largest tables loaded; 0 = no tablebases. Probes only below or at this.
static LARGEST: AtomicUsize = AtomicUsize::new(0);

/// Loads the tables in `path` (folders separated by ':' on Linux, ';' on Windows, as Fathom wants). An empty path
/// or "<empty>" turns probing off. Returns the largest table size found (0 = none). Only between searches: Fathom's
/// init isn't safe while other threads probe.
#[cfg(not(syzygy))]
pub fn init(_path: &str) -> usize {
	0
}

#[cfg(syzygy)]
pub fn init(path: &str) -> usize {
	let path = path.trim();
	let path = if path.eq_ignore_ascii_case("<empty>") { "" } else { path };
	let Ok(c_path) = CString::new(path) else {
		return 0;
	};
	// SAFETY: no search is running (UCI handles setoption between searches) and the string outlives the call
	let largest = unsafe {
		if !tb_init(c_path.as_ptr()) {
			0
		} else {
			TB_LARGEST as usize
		}
	};
	LARGEST.store(largest, Ordering::Relaxed);
	largest
}


/// Pieces in the largest loaded table (0 = tablebases off)
pub fn largest() -> usize {
	LARGEST.load(Ordering::Relaxed)
}

/// Whether the position could be in the loaded tables: few enough pieces and no castling rights
pub fn in_range(board: &Board) -> bool {
	let largest = largest();
	largest > 0 && board.castling_rights_raw() == 0 && board.occupancies().popcount() <= largest
}

#[cfg(syzygy)]
struct Position {
	white: u64,
	black: u64,
	kings: u64,
	queens: u64,
	rooks: u64,
	bishops: u64,
	knights: u64,
	pawns: u64,
	ep: u32,
	white_to_move: bool,
}

#[cfg(syzygy)]
impl Position {
	fn of(board: &Board) -> Self {
		let ep = board.en_passant();
		Self {
			white: board.get_color(Color::White).0,
			black: board.get_color(Color::Black).0,
			kings: board.pieces(PieceType::King).0,
			queens: board.pieces(PieceType::Queen).0,
			rooks: board.pieces(PieceType::Rook).0,
			bishops: board.pieces(PieceType::Bishop).0,
			knights: board.pieces(PieceType::Knight).0,
			pawns: board.pieces(PieceType::Pawn).0,
			// Fathom: 0 = no en passant square (a1 never is one)
			ep: if ep == Square::None { 0 } else { ep as u32 },
			white_to_move: board.side_to_move() == Color::White,
		}
	}
}

/// The side to move's result with perfect play, counting the 50-move rule (a win or loss it would turn into a draw
/// is a draw)
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Wdl {
	Win,
	Draw,
	Loss,
}

/// WDL probe for the search. Only when the 50-move counter is 0 (WDL tables assume a fresh counter) and
/// `in_range`; None if the probe failed (a table missing).
#[cfg(not(syzygy))]
pub fn probe_wdl(_board: &Board) -> Option<Wdl> {
	None
}

#[cfg(syzygy)]
pub fn probe_wdl(board: &Board) -> Option<Wdl> {
	if board.half_move_clock() != 0 || !in_range(board) {
		return None;
	}
	let p = Position::of(board);
	// SAFETY: plain values in, a code out; Fathom's probes are thread safe after init
	let code = unsafe {
		tb_probe_wdl_impl(
			p.white, p.black, p.kings, p.queens, p.rooks, p.bishops, p.knights, p.pawns, p.ep, p.white_to_move,
		)
	};
	match code {
		TB_WIN => Some(Wdl::Win),
		TB_LOSS => Some(Wdl::Loss),
		TB_DRAW | TB_CURSED_WIN | TB_BLESSED_LOSS => Some(Wdl::Draw),
		_ => None, // TB_RESULT_FAILED
	}
}

/// DTZ in plies, side to move's view: > 0 win, < 0 loss, 0 draw, -1 = mated. Can be one ply short.
/// |n| > 100 means the 50-move rule turns it into a draw. None if a table is missing.
#[cfg(syzygy)]
pub fn probe_dtz(board: &Board) -> Option<i32> {
	if !in_range(board) {
		return None;
	}
	let p = Position::of(board);
	let mut ok = 0;
	// SAFETY: plain values in; Fathom's probes are thread safe after init
	let v = unsafe {
		tb_probe_dtz_impl(
			p.white, p.black, p.kings, p.queens, p.rooks, p.bishops, p.knights, p.pawns, p.ep,
			p.white_to_move, &mut ok,
		)
	};
	(ok != 0).then_some(v)
}

#[cfg(not(syzygy))]
pub fn probe_dtz(_board: &Board) -> Option<i32> {
	None
}

/// `probe_dtz` through the shared TB cache. DTZ is stored as the score; the move field holds key bits 32..48 as an
/// extra check (a collision could flip a win). Missing tables aren't stored, so reloads need no clearing.
pub fn probe_dtz_cached(board: &Board, cache: &TranspositionTable) -> Option<i32> {
	if !in_range(board) {
		return None;
	}
	let key = board.hash();
	let check = Move::from_raw((key >> 32) as u16);
	let hit = cache.probe(key, 0, -Score::INF, Score::INF, 0);
	if hit.bound == Bound::Exact && hit.best_move == check {
		return Some(hit.tt_score);
	}
	let dtz = probe_dtz(board)?;
	cache.store(key, check, 0, dtz, Score::NONE, Bound::Exact, 0, false);
	Some(dtz)
}

/// A tablebase win/loss score `ply` plies from the root, side to move's view: inside (TB_WIN_IN_MAX, TB_WIN],
/// below every mate score, above every evaluation
pub const fn tb_score(wdl: Wdl, ply: i32) -> i32 {
	match wdl {
		Wdl::Win => Score::TB_WIN - ply,
		Wdl::Loss => -Score::TB_WIN + ply,
		Wdl::Draw => 0,
	}
}

/// The root moves to search and the score each gets from the tables
pub struct RootRanking {
	/// The best-ranked moves with their scores (side to move's view, internal units), best first
	pub moves: Vec<(Move, i32)>,
	/// Root moves the tables ranked (all the legal ones), counted as tbhits
	pub probed: usize,
	/// Whether the DTZ tables ranked them (they make progress by themselves). Without DTZ only WDL did, and the
	/// search keeps probing to find the way.
	pub dtz: bool,
}

/// Fathom's move code: to | from << 6 | promotion << 12 (queen 1, rook 2, bishop 3, knight 4)
#[cfg(syzygy)]
fn fathom_move(mv: Move) -> u16 {
	let promotion = if mv.is_promotion() {
		match mv.promotion_piece_type() {
			PieceType::Queen => 1,
			PieceType::Rook => 2,
			PieceType::Bishop => 3,
			_ => 4,
		}
	} else {
		0
	};
	(mv.to() as u16) | ((mv.from() as u16) << 6) | (promotion << 12)
}

/// Fathom's move generator (tbchess.c, TB_EXTERNAL_MOVEGEN): writes legal moves as Fathom codes to `out` and
/// returns the count. `ep` 0 = none.
#[cfg(syzygy)]
#[unsafe(no_mangle)]
pub extern "C" fn eeternal_tb_gen_moves(
	white: u64,
	black: u64,
	kings: u64,
	queens: u64,
	rooks: u64,
	bishops: u64,
	knights: u64,
	pawns: u64,
	ep: u32,
	white_to_move: bool,
	captures_only: bool,
	out: *mut u16,
) -> u32 {
	use crate::board::generate_moves::CapturesOnly;
	use std::cell::RefCell;
	use crate::types::move_list::MoveList;
	thread_local! {
		// Reused per thread
		static SCRATCH: RefCell<(Board, MoveList)> = RefCell::new((Board::default(), MoveList::new()));
	}
	SCRATCH.with_borrow_mut(|(board, moves)| {
		let stm = if white_to_move { Color::White } else { Color::Black };
		let ep = if ep == 0 { Square::None } else { Square::new(ep as u8) };
		board.load_bitboards([white, black], [pawns, knights, bishops, rooks, queens, kings], ep, stm);
		moves.clear();
		if captures_only {
			board.append_legal_moves::<CapturesOnly>(moves);
		} else {
			board.append_legal_moves::<AllMoves>(moves);
		}
		for i in 0..moves.len() {
			// SAFETY: `out` holds TB_MAX_MOVES (256), more than any position has
			unsafe { *out.add(i) = fathom_move(moves[i].mv()) };
		}
		moves.len() as u32
	})
}

/// Fathom's root score (its own scale: a pawn is 100, a win TB_VALUE_MATE - TB_MAX_MATE_PLY - 1 = 31744) in ours
#[cfg(syzygy)]
fn root_score(tb_score: i32) -> i32 {
	if tb_score >= 31_000 {
		Score::TB_WIN - 1
	} else if tb_score <= -31_000 {
		-Score::TB_WIN + 1
	} else {
		tb_score // cursed wins / blessed losses: a few centipawns either way
	}
}

/// Ranks the root moves with the tables; None when the position isn't in them (or a table is missing).
/// `has_repeated`: the position occurred before since the last capture or pawn move (DTZ ranking then avoids
/// lines that could repeat into a draw).
#[cfg(not(syzygy))]
pub fn rank_root(_board: &Board, _has_repeated: bool) -> Option<RootRanking> {
	None
}

#[cfg(syzygy)]
pub fn rank_root(board: &Board, has_repeated: bool) -> Option<RootRanking> {
	if !in_range(board) {
		return None;
	}
	let legal: Vec<Move> = board
		.generate_all_legal_moves::<AllMoves>()
		.into_iter()
		.map(|e| e.mv())
		.collect();
	if legal.is_empty() || legal.len() > TB_MAX_MOVES {
		return None;
	}
	let p = Position::of(board);
	let rule50 = board.half_move_clock() as u32;

	// Large (about 100 KB): on the heap
	let mut results: Box<TbRootMoves> = unsafe { Box::new_zeroed().assume_init() };
	// SAFETY: `results` is a zeroed TbRootMoves Fathom fills in; nothing else touches it
	let dtz = unsafe {
		tb_probe_root_dtz(
			p.white, p.black, p.kings, p.queens, p.rooks, p.bishops, p.knights, p.pawns, rule50, 0, p.ep,
			p.white_to_move, has_repeated, true, &mut *results,
		) != 0
	};
	if !dtz {
		results.size = 0;
		let wdl = unsafe {
			tb_probe_root_wdl(
				p.white, p.black, p.kings, p.queens, p.rooks, p.bishops, p.knights, p.pawns, rule50, 0, p.ep,
				p.white_to_move, true, &mut *results,
			) != 0
		};
		if !wdl {
			return None;
		}
	}

	let ranked: Vec<(Move, i32, i32)> = results.moves[..(results.size as usize).min(TB_MAX_MOVES)]
		.iter()
		.filter_map(|r| {
			let mv = legal.iter().copied().find(|&m| fathom_move(m) == r.mv)?;
			Some((mv, r.tb_rank, root_score(r.tb_score)))
		})
		.collect();
	// Every legal move has to be ranked, or a missing one could be the only good one
	if ranked.len() != legal.len() {
		return None;
	}
	let best_rank = ranked.iter().map(|r| r.1).max()?;
	let mut moves: Vec<(Move, i32)> = ranked.iter().filter(|r| r.1 == best_rank).map(|r| (r.0, r.2)).collect();
	moves.sort_by_key(|m| -m.1);
	Some(RootRanking { moves, probed: ranked.len(), dtz })
}

const _: () = assert!(MAX_PLY < TB_MAX_PLY, "Fathom's PV arrays are TB_MAX_PLY long");
const _: () = assert!(TB_RESULT_FAILED != TB_WIN);
