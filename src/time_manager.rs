use crate::params;
use crate::platform::Instant;
use crate::search::search_types::{SearchData, SharedData};
use crate::types::moves::Move;
// use crate::types::score::Score; // only the score drop TM (off) needs it
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub enum Limits {
	Infinite,
	Depth(i32),
	Time(u64),
	Nodes(u64),
	Mate(u64),
	Fischer(u64, u64),
	Cyclic(u64, u64, u64),
}

const TIME_OVERHEAD_MS: u64 = 3;

/// On a clock (wtime/btime or movetime) the search always finishes this depth, however little time there is: depth 6
/// takes at most 1.9 ms over 458 suite positions (depth 4: 0.98 ms), well inside the 15 ms move overhead, and depth 1
/// alone hangs pieces to 2-move tactics (user, 2026-12-03: "idiot proof it against a friend ... giving it no time to
/// think"). A GUI `stop` still ends it at once; nodes limits are unchanged.
const MIN_CLOCK_DEPTH: usize = 6;

/// Soft bound multiplier by how many iterations in a row the best move has stayed the same (0 = it just changed)
const TM_STABILITY: [f64; 5] = [
	params::TM_STABILITY_0,
	params::TM_STABILITY_1,
	params::TM_STABILITY_2,
	params::TM_STABILITY_3,
	params::TM_STABILITY_4,
];

#[derive(Clone)]
pub struct TimeManager {
	limits: Limits,
	start_time: Instant,
	soft_bound: Duration,
	hard_bound: Duration,
	/// Multiplies the soft bound, set after every completed iteration (`update_scale`)
	soft_scale: f64,
	/// The best move after the last completed iteration, and for how many iterations in a row it has been best
	prev_best: Move,
	stability: usize,
	/// The last completed iteration's depth (`update_scale`), for MIN_CLOCK_DEPTH
	depth: usize,
	// Score drop TM is off (SPRT 0377 H0): the root score after the last completed iteration
	// prev_score: i32,
}

impl TimeManager {
	pub fn new(limits: Limits, fullmove_number: usize, move_overhead: u64) -> Self {
		let soft;
		let hard;

		match limits {
			// go movetime
			Limits::Time(ms) => {
				soft = ms;
				hard = ms;
			}
			// Standard tc
			Limits::Fischer(main, inc) => {
				let inc_time: f64 = params::TM_INC_SCALE * inc as f64;

				let soft_scale = params::TM_SOFT_BASE
					- params::TM_SOFT_AMPLITUDE * (params::TM_SOFT_DECAY * fullmove_number as f64).exp();
				let hard_scale: f64 = params::TM_HARD_SCALE;

				let soft_bound =
					(soft_scale * main.saturating_sub(move_overhead) as f64 + inc_time) as u64;
				let hard_bound =
					(hard_scale * main.saturating_sub(move_overhead) as f64 + inc_time) as u64;

				// Don't think for longer than what I have left
				soft = soft_bound.min(main.saturating_sub(move_overhead));
				hard = hard_bound.min(main.saturating_sub(move_overhead));
			}
			// <x> moves in <y> time
			Limits::Cyclic(main, inc, moves) => {
				let main = main.saturating_sub(move_overhead);
				let base = (main as f64 / moves as f64) + params::TM_CYCLIC_INC_SCALE * inc as f64;
				// The increment only arrives after the move, so what's on the clock now is all there is
				soft = ((params::TM_CYCLIC_SOFT_SCALE * base) as u64).min(main);
				hard = ((params::TM_CYCLIC_HARD_SCALE * base) as u64).min(main);
			}
			_ => {
				soft = u64::MAX;
				hard = u64::MAX;
			}
		}

		Self {
			limits,
			start_time: Instant::now(),
			soft_bound: Duration::from_millis(soft.saturating_sub(TIME_OVERHEAD_MS)),
			hard_bound: Duration::from_millis(hard.saturating_sub(TIME_OVERHEAD_MS)),
			soft_scale: 1.0,
			prev_best: Move::NONE,
			stability: 0,
			depth: 0,
			// prev_score: Score::NONE,
		}
	}

	fn on_clock(&self) -> bool {
		matches!(self.limits, Limits::Time(_) | Limits::Fischer(..) | Limits::Cyclic(..))
	}

	pub fn soft_limit_exceeded(&self, shared_data: &SharedData) -> bool {
		if self.on_clock() && self.depth < MIN_CLOCK_DEPTH {
			return false;
		}
		match self.limits {
			Limits::Infinite | Limits::Depth(_) | Limits::Mate(_) => false,
			Limits::Nodes(max) => shared_data.nodes.count() >= max,
			Limits::Time(max) => self.start_time.elapsed() >= Duration::from_millis(max),
			_ => self.start_time.elapsed() >= self.soft_bound.mul_f64(self.soft_scale),
		}
	}

	/// After each completed iteration, on the thread that keeps time.
	///
	/// - `best_move_fraction`, node TM: the share of this thread's nodes spent under the best root move. A big
	///   share means the alternatives were refuted quickly, so the move is probably settled and the search can
	///   stop sooner; a small one means other moves were close and it's worth thinking longer.
	/// - Best-move stability: the more iterations in a row the best move has stayed the same, the less time is
	///   needed; right after it changes, think longer.
	/// - Score drop (off, SPRT 0377 H0 +0.3): when the score fell since the last iteration, think longer; when it
	///   rose, a little less. Mate scores are left out.
	///
	/// Shallow iterations are too noisy to judge, so the scale stays 1 until TM_NODE_MIN_DEPTH (the stability
	/// count is still kept from depth 1).
	pub fn update_scale(
		&mut self,
		depth: usize,
		best_move: Move,
		_score: i32,
		best_move_fraction: f64,
	) {
		self.stability = if best_move == self.prev_best {
			(self.stability + 1).min(TM_STABILITY.len() - 1)
		} else {
			0
		};
		self.prev_best = best_move;
		self.depth = depth;
		// let prev_score = self.prev_score;
		// self.prev_score = score;

		if (depth as i32) < params::TM_NODE_MIN_DEPTH {
			return;
		}
		let node_scale = (params::TM_NODE_BASE - best_move_fraction.clamp(0.0, 1.0)) * params::TM_NODE_MULT;
		let stability_scale = TM_STABILITY[self.stability];
		// let score_scale = if prev_score.abs() < Score::MATE_IN_MAX && score.abs() < Score::MATE_IN_MAX {
		// 	(1.0 + (prev_score - score) as f64 * TM_SCORE_MULT).clamp(TM_SCORE_MIN, TM_SCORE_MAX)
		// } else {
		// 	1.0
		// };
		self.soft_scale = node_scale * stability_scale;
	}

	pub fn check_time(&self, search_data: &SearchData) -> bool {
		if search_data.completed_depth == 0
			|| (self.on_clock() && search_data.completed_depth < MIN_CLOCK_DEPTH)
		{
			return false;
		}

		match self.limits {
			Limits::Infinite | Limits::Depth(_) | Limits::Mate(_) => false,
			Limits::Nodes(maximum) => search_data.shared_data.nodes.count() > maximum,
			// Don't constantly check time ... let it search ~2k nodes first
			_ => {
				search_data.thread_nodes() & 2047 == 2047
					&& self.start_time.elapsed() >= self.hard_bound
			}
		}
	}

	/// `check_time` for the tablebase mate search. Its nodes are slow (DTZ probes), so it looks at the clock every 32
	/// nodes, from depth 2 on, and on a game clock stops at 3/4 of the hard bound.
	pub fn check_time_tb(&self, search_data: &SearchData) -> bool {
		if search_data.completed_depth == 0 {
			return false;
		}
		match self.limits {
			Limits::Infinite | Limits::Depth(_) | Limits::Mate(_) => false,
			Limits::Nodes(maximum) => search_data.shared_data.nodes.count() > maximum,
			_ if search_data.thread_nodes() & 31 != 31 => false,
			Limits::Time(_) => self.start_time.elapsed() >= self.hard_bound,
			Limits::Fischer(..) | Limits::Cyclic(..) => self.start_time.elapsed() >= self.hard_bound * 3 / 4,
		}
	}

	pub fn reset_start(&mut self) {
		self.start_time = Instant::now();
	}

	pub fn elapsed(&self) -> Duration {
		self.start_time.elapsed()
	}

	pub fn limits(&self) -> Limits {
		self.limits
	}
}
