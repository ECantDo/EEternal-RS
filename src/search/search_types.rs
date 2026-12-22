mod search_stack;
pub use search_stack::SearchStack;

use crate::history::ContinuationCorrectionHistory;
use crate::{
	board::{Board, make_move::UpdateThreats},
	history::{ContinuationHistory, CorrectionHistory},
	history::{NoisyHistory, QuietHistory},
	nnue::NNUE,
	params,
	settings::Settings,
	time_manager::Limits,
	time_manager::TimeManager,
	types::{
		MAX_PLY,
		color::Color,
		moves::Move,
		piece::Piece,
		score::{Score, ScoreType},
		square::Square,
		tt::TranspositionTable,
	},
};
use std::sync::{
	Arc, LazyLock,
	atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

// =================================================================================================
// Root Move
// =================================================================================================
#[derive(Clone)]
pub struct RootMove {
	pub mv: Move,
	pub pv: RootPV,
	pub score: i32,
	pub previous_score: i32,
}

impl Default for RootMove {
	fn default() -> Self {
		Self {
			mv: Move::NONE,
			pv: RootPV::default(),
			score: Score::NONE,
			previous_score: Score::NONE,
		}
	}
}

// =================================================================================================
// Shared Data
// =================================================================================================
pub struct SharedData {
	// tt
	pub nodes: NodeCounter,
	pub stop: AtomicBool,
	pub tt: TranspositionTable,
	/// UCI_ShowWDL: info lines also carry "wdl w d l"
	pub show_wdl: AtomicBool,
	/// MultiPV: how many best lines to search and report (1 = normal search)
	pub multi_pv: AtomicUsize,
	/// Syzygy probes that gave a result this search (all threads)
	pub tb_hits: AtomicU64,
	/// Cached DTZ probes (`tablebase::probe_dtz_cached`)
	pub tb_cache: TranspositionTable,
}

impl SharedData {
	pub fn new() -> Self {
		Self::with_threads(1)
	}

	/// Node counts for up to `threads` threads (thread ids `0..threads`; `nodes.set_threads` picks how
	/// many are in use)
	pub fn with_threads(threads: usize) -> Self {
		Self {
			nodes: NodeCounter::new(threads),
			stop: AtomicBool::new(false),
			tt: TranspositionTable::new(Settings::DEFAULT_TT_SIZE_MB),
			show_wdl: AtomicBool::new(false),
			multi_pv: AtomicUsize::new(1),
			tb_hits: AtomicU64::new(0),
			tb_cache: TranspositionTable::new(Settings::TB_CACHE_SIZE_MB),
		}
	}

	/// Only between searches, see `TranspositionTable::resize`
	pub fn resize_tt(&self, tt_size: usize) {
		self.tt.resize(tt_size);
	}
}

// =================================================================================================
// Search Data
// =================================================================================================
pub struct SearchData {
	/// 0 is the main thread (prints, checks time, picks the move), the rest are Lazy SMP helpers
	pub thread_id: usize,
	pub board: Board,
	pub completed_depth: usize,
	/// The deepest ply this iteration reached, quiescence included (UCI `seldepth`)
	pub sel_depth: usize,
	/// Pawn specific corrections
	pub pawn_correction_history: CorrectionHistory,
	/// Non-pawns corrections
	pub correction_history: CorrectionHistory,
	/// Continuation history (move ordering)
	pub continuation_history: ContinuationHistory,
	/// Continuation corrections (keyed by the last two moves)
	pub continuation_correction_history: ContinuationCorrectionHistory,

	pub killers: Killers,
	pub nnue: NNUE,
	pub noisy_history: NoisyHistory,
	pub pv_table: PrincipalVariationTable,
	pub quiet_history: QuietHistory,
	pub root_move: RootMove,
	pub shared_data: Arc<SharedData>,
	pub time_manager: TimeManager,
	pub stack: SearchStack<SearchStackEntry>,
	/// Nodes this thread spent under each root move this search (index `search::root_index`), for node TM
	pub root_nodes: Box<[u64; 4096]>,
	/// MultiPV: root moves already taken by earlier lines at this depth, skipped at the root (empty for line 1)
	pub root_excluded: Vec<Move>,
	/// MultiPV: the lines of the last completed depth, best first (empty when searching one line)
	pub multipv_lines: Vec<RootMove>,
	/// Syzygy: the root is in the tablebases and only these moves are searched, with the score the tables give each
	/// (empty = not in the tables, every move searched)
	pub root_tb: Vec<(Move, i32)>,
	/// Syzygy: probe WDL in the search (off when the root was ranked by DTZ: every line is decided already)
	pub tb_probe_in_search: bool,
	/// Tablebase mate search on (the root has no pawns)
	pub tb_mate_search: bool,

	pub nmp_min_ply: i32,
}

const MATERIAL_SCALE: [i32; 79] = [
	496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 496, 511,
	525, 539, 554, 568, 583, 598, 613, 628, 643, 658, 673, 687, 702, 717, 731, 745, 759, 773, 787,
	800, 813, 826, 839, 851, 863, 874, 886, 897, 908, 919, 930, 940, 950, 961, 971, 981, 992, 1002,
	1013, 1024, 1035, 1047, 1059, 1072, 1086, 1100, 1116, 1132, 1150, 1169, 1189, 1212, 1237, 1264,
	1293, 1326, 1363, 1404, 1450, 1501,
];

impl SearchData {
	pub fn new(shared: Arc<SharedData>) -> Self {
		Self::for_thread(shared, 0)
	}

	pub fn for_thread(shared: Arc<SharedData>, thread_id: usize) -> Self {
		let board = Board::startpos();
		let mut nnue = NNUE::new();
		nnue.reset(&board);
		Self {
			thread_id,
			board,
			completed_depth: 0,
			sel_depth: 0,
			pawn_correction_history: CorrectionHistory::default(),
			correction_history: CorrectionHistory::default(),
			killers: Killers::default(),
			nnue,
			noisy_history: NoisyHistory::default(),
			pv_table: PrincipalVariationTable::default(),
			quiet_history: QuietHistory::default(),
			root_move: RootMove::default(),
			shared_data: shared,
			time_manager: TimeManager::new(Limits::Infinite, 0, 0),
			stack: SearchStack::default(),
			continuation_history: ContinuationHistory::default(),
			root_nodes: Box::new([0; 4096]),
			root_excluded: Vec::new(),
			multipv_lines: Vec::new(),
			root_tb: Vec::new(),
			tb_probe_in_search: true,
			tb_mate_search: true,
			nmp_min_ply: 0,

			continuation_correction_history: ContinuationCorrectionHistory::default(),
		}
	}

	/// Back to `new`'s state for a new game, reusing the history and PV tables instead of allocating fresh ones
	/// (datagen starts a game every second or so on every thread, and allocating and freeing them each time
	/// serialised 100+ thread machines in the kernel). The TT is in `shared_data`: clear that separately.
	pub fn reset_for_new_game(&mut self) {
		self.board = Board::startpos();
		self.completed_depth = 0;
		self.sel_depth = 0;
		self.pawn_correction_history.clear();
		self.correction_history.clear();
		self.continuation_correction_history.clear();
		self.killers = Killers::default();
		self.nnue.reset(&self.board);
		self.noisy_history.clear();
		self.pv_table.reset();
		self.quiet_history.clear();
		self.root_move = RootMove::default();
		self.time_manager = TimeManager::new(Limits::Infinite, 0, 0);
		self.stack = SearchStack::default();
		self.continuation_history.clear();
	}

	pub fn new_search(&mut self) {
		self.completed_depth = 0;
		self.killers = Killers::default();
		// reload, not reset: picks up a net loaded with `setoption EvalFile` since this thread was made (without it the
		// first search after the option, before any ucinewgame, ran on the old net, or on none in a threats build)
		self.nnue.reload(&self.board);
		self.pv_table.clear(0);
		self.root_move = RootMove::default();
	}

	/// What to add to the raw eval: pawn structure, plus each colour's non-pawn pieces
	pub fn correction(&self, ply: i32) -> i32 {
		let stm = self.board.side_to_move();
		let p1 = &self.stack[ply - 1];
		let p2 = &self.stack[ply - 2];
		(self.pawn_correction_history.get(stm, self.board.pawn_key())
			+ self.continuation_correction_history.get(
				p2.moved_piece,
				p2.moved_to,
				p1.moved_piece,
				p1.moved_to,
			) as i32
			+ self
				.correction_history
				.get(stm, self.board.non_pawn_key(Color::White))
			+ self
				.correction_history
				.get(stm, self.board.non_pawn_key(Color::Black)))
			/ params::CORRHIST_DIV
	}

	/// Moves all three corrections toward the search result
	pub fn update_correction(&mut self, bonus: i32, ply: i32) {
		let stm = self.board.side_to_move();
		let (p1_piece, p1_to) = (
			self.stack[ply - 1].moved_piece,
			self.stack[ply - 1].moved_to,
		);
		let (p2_piece, p2_to) = (
			self.stack[ply - 2].moved_piece,
			self.stack[ply - 2].moved_to,
		);
		self.continuation_correction_history
			.update(p2_piece, p2_to, p1_piece, p1_to, bonus);
		let pawn_key = self.board.pawn_key();
		let white_key = self.board.non_pawn_key(Color::White);
		let black_key = self.board.non_pawn_key(Color::Black);
		self.pawn_correction_history.update(stm, pawn_key, bonus);
		self.correction_history.update(stm, white_key, bonus);
		self.correction_history.update(stm, black_key, bonus);
	}

	pub fn evaluate(&mut self) -> i32 {
		// return self.board.evaluate();
		if self.nnue.is_active() {
			let eval = self.nnue.evaluate(&self.board);
			// Game start: 78 material : Can get higher if we promote to a queen
			let m = self.board.material().min(78) as usize;
			let scale = 1024 + (MATERIAL_SCALE[m] - 1024) * params::MAT_SCALE_STRENGTH / 1024;
			eval * scale / 1024
		} else {
			self.board.evaluate()
		}
	}

	/// The eval came from the TT: still update this ply's accumulators, which the children build on
	pub fn update_accumulators(&mut self) {
		if self.nnue.is_active() {
			self.nnue.update_accumulators(&self.board);
		}
	}

	pub fn make_move(&mut self, mv: Move) {
		self.nnue.push(mv, &self.board);
		self.board.make_move::<UpdateThreats>(mv);
	}

	pub fn undo_move(&mut self, mv: Move) {
		self.board.undo_move(mv);
		self.nnue.pop();
	}

	pub fn set_board(&mut self, board: &Board) {
		self.board = board.clone();
	}

	/// Nodes searched by every thread
	pub fn nodes(&self) -> u64 {
		self.shared_data.nodes.count()
	}

	/// Nodes searched by this thread
	pub fn thread_nodes(&self) -> u64 {
		self.shared_data.nodes.thread(self.thread_id)
	}

	pub fn reset_clock(&mut self) {
		self.time_manager.reset_start();
	}

	pub fn elapsed_ms(&self) -> u128 {
		self.time_manager.elapsed().as_millis()
	}

	pub fn elapsed_us(&self) -> u128 {
		self.time_manager.elapsed().as_micros()
	}

	pub fn elapsed_ns(&self) -> u128 {
		self.time_manager.elapsed().as_nanos()
	}

	pub fn score_quiet_move(&self, mv: Move, piece: Piece, ply: i32) -> i32 {
		let stm = self.board.side_to_move();
		let threats = self.board.attacks_by_color(!stm);
		let p1 = &self.stack[ply - 1];
		let p2 = &self.stack[ply - 2];

		self.quiet_history.get(threats, stm, mv)
			+ self
				.continuation_history
				.get(p1.moved_piece, p1.moved_to, piece, mv.to()) as i32
				* params::CONTHIST_WEIGHT1_MULT
				/ 256
			+ self
				.continuation_history
				.get(p2.moved_piece, p2.moved_to, piece, mv.to()) as i32
				* params::CONTHIST_WEIGHT2_MULT
				/ 256
	}

	pub fn to_uci_info(&self) -> String {
		self.line_uci_info(&self.root_move, 1)
	}

	/// One "info" line for a root line (MultiPV index `multipv`, from 1)
	pub fn line_uci_info(&self, line: &RootMove, multipv: usize) -> String {
		let time_ms = self.elapsed_ms();
		let nodes = self.nodes();
		let nps: u128 = (nodes as u128) * 1_000_000 / self.elapsed_us().max(1);
		let material = self.board.material();

		let mut uci_out = String::from(format!(
			"info depth {} seldepth {} multipv {} ",
			self.completed_depth, self.sel_depth, multipv
		));

		// Root in the tablebases: the tables' score for the move unless the search found a mate
		let tb_score = self
			.root_tb
			.iter()
			.find(|(m, _)| *m == line.mv)
			.map(|&(_, s)| s);
		let score = match tb_score {
			Some(s) if line.score.abs() < Score::MATE_IN_MAX => s,
			_ => line.score,
		};
		if score.abs() >= Score::MATE_IN_MAX {
			uci_out.push_str(&format!(
				"score mate {} ",
				Score::score_to_mate_moves(score)
			));
		} else if score.abs() >= Score::TB_WIN_IN_MAX {
			// tablebase win/loss: 20000 cp less the plies to the tablebase position (like Stockfish's)
			let plies = Score::TB_WIN - score.abs();
			uci_out.push_str(&format!("score cp {} ", score.signum() * (20_000 - plies)));
		} else {
			uci_out.push_str(&format!(
				"score cp {} ",
				Score::to_display_cp(score, material)
			));
		}

		if self.shared_data.show_wdl.load(Ordering::Relaxed) {
			let (w, d, l) = Score::to_wdl(score, material);
			uci_out.push_str(&format!("wdl {} {} {} ", w, d, l));
		}

		uci_out.push_str(&format!("nodes {} ", nodes));

		uci_out.push_str(&format!("time {} ", time_ms));

		uci_out.push_str(&format!("nps {} ", nps));

		uci_out.push_str(&format!("hashfull {} ", self.shared_data.tt.hashfull()));

		uci_out.push_str(&format!(
			"tbhits {} ",
			self.shared_data.tb_hits.load(Ordering::Relaxed)
		));

		uci_out.push_str(&format!("pv {}", self.board.move_to_uci(line.mv)));
		for mv in line.pv.line() {
			uci_out.push_str(&format!(" {}", self.board.move_to_uci(*mv)));
		}

		uci_out
	}
}

// =================================================================================================
// Node Counter
// =================================================================================================
/// One count per search thread, each on its own cache line: a single shared counter would be
/// fought over by every thread on every node. Only thread `i` writes slot `i`, so a plain
/// load + store is enough (no locked add). Same as Reckless's `Counter`.
pub struct NodeCounter {
	slots: Box<[ThreadNodes]>,
	/// Slots in use: `count` only sums these (a `go nodes` search checks it every node)
	threads: AtomicUsize,
}

#[derive(Default)]
#[repr(align(64))]
struct ThreadNodes(AtomicU64);

impl NodeCounter {
	pub fn new(threads: usize) -> Self {
		Self {
			slots: (0..threads.max(1))
				.map(|_| ThreadNodes::default())
				.collect(),
			threads: AtomicUsize::new(1),
		}
	}

	pub fn set_threads(&self, threads: usize) {
		self.threads
			.store(threads.clamp(1, self.slots.len()), Ordering::Relaxed);
	}

	pub fn increment(&self, thread: usize) {
		let slot = &self.slots[thread].0;
		slot.store(slot.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
	}

	pub fn thread(&self, thread: usize) -> u64 {
		self.slots[thread].0.load(Ordering::Relaxed)
	}

	/// Every thread's nodes
	pub fn count(&self) -> u64 {
		let threads = self.threads.load(Ordering::Relaxed);
		self.slots[..threads]
			.iter()
			.map(|slot| slot.0.load(Ordering::Relaxed))
			.sum()
	}

	pub fn reset(&self) {
		self.slots
			.iter()
			.for_each(|slot| slot.0.store(0, Ordering::Relaxed));
	}
}

// =================================================================================================
// LMR
// =================================================================================================
/// Reductions in 1024ths of a ply (1024 = 1 ply), so other adjustments can be fractional too.
/// Search divides the total by 1024 at the end.
pub static LMR_TABLE: LazyLock<[[i32; MAX_PLY]; MAX_PLY]> = LazyLock::new(|| {
	std::array::from_fn(|depth| {
		std::array::from_fn(|moves| lmr_reduction(depth as i32, moves as i32))
	})
});
fn lmr_reduction(depth: i32, moves_searched: i32) -> i32 {
	((params::LMR_BASE
		+ (depth.max(1) as f64).ln() * (moves_searched.max(1) as f64).ln() / params::LMR_DIVISOR)
		.max(0.0)
		* 1024.0) as i32
}

// =================================================================================================
// PV Line
// =================================================================================================
#[derive(Clone)]
pub struct PrincipalVariationTable {
	table: Box<[[Move; MAX_PLY + 1]]>,
	len: [usize; MAX_PLY + 1],
}

impl PrincipalVariationTable {
	pub const fn clear(&mut self, ply: usize) {
		self.len[ply] = 0;
	}

	/// Back to how `default()` makes it, without reallocating
	pub fn reset(&mut self) {
		self.table
			.iter_mut()
			.for_each(|line| *line = [Move::NONE; MAX_PLY + 1]);
		self.len = [0; MAX_PLY + 1];
	}

	pub fn update(&mut self, ply: usize, mv: Move) {
		self.table[ply][0] = mv;
		self.len[ply] = self.len[ply + 1] + 1;

		for i in 0..self.len[ply + 1] {
			self.table[ply][i + 1] = self.table[ply + 1][i];
		}
	}
}

impl Default for PrincipalVariationTable {
	fn default() -> Self {
		Self {
			table: vec![[Move::NONE; MAX_PLY + 1]; MAX_PLY + 1].into_boxed_slice(),
			len: [0; MAX_PLY + 1],
		}
	}
}

#[derive(Clone)]
pub struct RootPV {
	table: Box<[Move; MAX_PLY + 1]>,
	len: usize,
}

impl RootPV {
	pub fn line(&self) -> &[Move] {
		&self.table[..self.len]
	}

	pub fn commit_from_pv(&mut self, src: &PrincipalVariationTable, ply: usize) {
		let len = src.len[ply].min(MAX_PLY + 1);
		self.len = len;
		self.table[..len].copy_from_slice(&src.table[ply][..len]);
	}
}

impl Default for RootPV {
	fn default() -> Self {
		Self {
			table: Box::new([Move::NONE; MAX_PLY + 1]),
			len: 0,
		}
	}
}
// =================================================================================================
// Killers
// =================================================================================================
pub struct Killers {
	killers: [[Move; 2]; MAX_PLY],
}

impl Killers {
	pub fn append(&mut self, ply: i32, mv: Move) {
		debug_assert!(ply < MAX_PLY as i32);

		let death = &mut self.killers[ply as usize];
		if death[0] == mv {
			return;
		}

		death[1] = death[0];
		death[0] = mv;
	}

	pub fn get(&self, ply: i32) -> [Move; 2] {
		debug_assert!(ply < MAX_PLY as i32);
		self.killers[ply as usize]
	}
}

impl Default for Killers {
	fn default() -> Self {
		Self {
			killers: [[Move::NONE; 2]; MAX_PLY],
		}
	}
}

// =================================================================================================
// Search Stack
// Has both the static eval stack, and the move history stack
// =================================================================================================
#[derive(Copy, Clone)]
pub struct SearchStackEntry {
	/// `Score::NONE` when there is no static eval (in check, or not searched yet)
	pub static_eval: ScoreType,

	pub moved_piece: Piece,
	pub moved_to: Square,
	pub excluded: Move,
}

impl Default for SearchStackEntry {
	fn default() -> Self {
		Self {
			// Improving
			static_eval: Score::NONE,

			// Cont history
			moved_to: Square::A1,
			moved_piece: Piece::None,

			// Singular Extensions
			excluded: Move::NONE,
		}
	}
}
