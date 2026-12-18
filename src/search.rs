use crate::{
	board::generate_moves::AllMoves,
	history::noisy_key,
	params,
	search::{
		move_ordering::{MovePicker, score_noisy},
		qsearch::qsearch,
		search_types::{LMR_TABLE, RootMove, SearchData},
	},
	time_manager::Limits,
	types::{
		MAX_PLY,
		moves::Move,
		piece::{Piece, PieceType},
		score::{Score, is_valid},
		square::Square,
		tt::Bound,
	},
};
use std::sync::atomic::Ordering;

mod move_ordering;
pub mod qsearch;
pub mod search_types;
pub mod see;
pub(crate) mod tablebase_search;

pub trait DisplayOutput {
	const DISPLAY: bool;
}

pub struct PrintOutput;
impl DisplayOutput for PrintOutput {
	const DISPLAY: bool = true;
}

pub struct NoOutput;
impl DisplayOutput for NoOutput {
	const DISPLAY: bool = false;
}

pub trait NodeType {
	const PV: bool;
	const ROOT: bool;
}

struct Root;
impl NodeType for Root {
	const PV: bool = true;
	const ROOT: bool = true;
}

struct PV;
impl NodeType for PV {
	const PV: bool = true;
	const ROOT: bool = false;
}

struct NonPV;
impl NodeType for NonPV {
	const PV: bool = false;
	const ROOT: bool = false;
}

/// Index into `SearchData::root_nodes` (from and to squares; promotions to different pieces share a slot)
#[inline]
pub fn root_index(mv: Move) -> usize {
	mv.from() as usize | ((mv.to() as usize) << 6)
}

/// A search on one thread
pub fn start_search<Display: DisplayOutput>(search_data: &mut SearchData) -> Move {
	search_data.shared_data.tt.new_search();
	iterative_deepening::<Display>(search_data)
}

/// One thread's iterative deepening. `start_search` bumps the TT age first; `ThreadPool::execute_searches`
/// does that itself.
pub fn iterative_deepening<Display: DisplayOutput>(search_data: &mut SearchData) -> Move {
	let max_depth = match search_data.time_manager.limits() {
		Limits::Depth(depth) => depth as usize,
		_ => MAX_PLY - 1,
	};

	search_data.nnue.reset(&search_data.board);

	search_data.root_move.mv = Move::NONE;

	search_data.pv_table.clear(0);
	search_data.root_nodes.fill(0);
	search_data.multipv_lines.clear();

	// Syzygy: a root position in the tablebases searches only its best-ranked moves (DTZ ranking converts a win by
	// itself, so the search then stops probing; with only WDL tables it keeps probing to find the way)
	search_data.root_tb.clear();
	search_data.tb_probe_in_search = true;
	// With pawns the main search plays normally; the mate search waits until they're gone
	search_data.tb_mate_search = search_data.board.pieces(PieceType::Pawn).is_empty();
	if let Some(ranking) =
		crate::tablebase::rank_root(&search_data.board, search_data.board.draw_by_repetition())
	{
		search_data.tb_probe_in_search = !ranking.dtz;
		// every thread ranks the root itself; count it once
		if search_data.thread_id == 0 {
			search_data
				.shared_data
				.tb_hits
				.fetch_add(ranking.probed as u64, Ordering::Relaxed);
		}
		search_data.root_tb = ranking.moves;
	}

	// Single-reply TM is off (SPRT 0378 H0, -10.6 +/- 9.2): with a clock running and only one legal move, play it
	// after depth 1
	// let single_reply = matches!(search_data.time_manager.limits(), Limits::Fischer(..) | Limits::Cyclic(..))
	// 	&& search_data.board.generate_all_legal_moves::<AllMoves>().len() == 1;

	// MultiPV: search this many root lines per depth, each excluding the moves of the lines before it
	let lines_wanted = search_data
		.shared_data
		.multi_pv
		.load(Ordering::Relaxed)
		.min(
			search_data
				.board
				.generate_all_legal_moves::<AllMoves>()
				.len(),
		)
		.min(if search_data.root_tb.is_empty() {
			usize::MAX
		} else {
			search_data.root_tb.len()
		})
		.max(1);
	let mut prev_scores: Vec<i32> = vec![0; lines_wanted];
	let mut depth_lines: Vec<RootMove> = Vec::with_capacity(lines_wanted);

	for root_depth in 1..=max_depth {
		search_data.root_move.previous_score = search_data.root_move.score;
		search_data.sel_depth = 0;
		search_data.root_excluded.clear();
		depth_lines.clear();

		for pv_idx in 0..lines_wanted {
			if pv_idx > 0 {
				search_data.root_excluded.push(depth_lines[pv_idx - 1].mv);
				search_data.root_move = RootMove::default();
			}
			let prev_score = prev_scores[pv_idx];

			// ============ Aspiration Windows ============
			// Search a narrow window around the last score, widening on fail high/low.
			// Shallow depths are too noisy, so they use the full window.
			let mut delta = params::ASP_DELTA;
			let (mut alpha, mut beta) = if prev_score.abs() >= Score::MATE_IN_MAX {
				// Find a faster mate - and only accept mate scores
				if prev_score > 0 {
					(Score::MATE_IN_MAX, prev_score + 1)
				} else {
					(prev_score - 1, -Score::MATE_IN_MAX)
				}
			} else if root_depth >= params::ASP_MIN_DEPTH {
				(
					(prev_score - delta).max(-Score::INF),
					(prev_score + delta).min(Score::INF),
				)
			} else {
				(-Score::INF, Score::INF)
			};

			let score = loop {
				let score = search::<Root>(search_data, alpha, beta, root_depth as i32, 0, false);

				if score.abs() >= Score::NONE
					|| search_data.shared_data.stop.load(Ordering::Relaxed)
				{
					break score;
				}

				if score <= alpha {
					beta = (alpha + beta) / 2;
					alpha = (score - delta).max(-Score::INF);
				} else if score >= beta {
					beta = (score + delta).min(Score::INF);
				} else {
					break score;
				}

				delta += delta / 2;
				if delta > params::ASP_MAX_DELTA {
					alpha = -Score::INF;
					beta = Score::INF;
				}
			};

			// A NONE-ish score means we bailed mid-search (time/stop). root_move
			// already reflects the best move found before the cutoff, so just
			// report it and go home.
			if score.abs() >= Score::NONE || search_data.shared_data.stop.load(Ordering::Relaxed) {
				if pv_idx > 0 {
					// line 1 of this depth is complete: that's the move (its info was the last depth's lines)
					search_data.root_move = depth_lines[0].clone();
					search_data.root_excluded.clear();
				} else if Display::DISPLAY {
					crate::outln!("{}", search_data.to_uci_info());
				}
				return search_data.root_move.mv;
			}

			prev_scores[pv_idx] = score;
			depth_lines.push(search_data.root_move.clone());
		}

		search_data.root_excluded.clear();
		if lines_wanted > 1 {
			// a later line can come out ahead of an earlier one (aspiration / instability): best first, like Stockfish
			depth_lines.sort_by(|x, y| y.score.cmp(&x.score));
			for (i, line) in depth_lines.iter().enumerate() {
				prev_scores[i] = line.score;
			}
			let previous_score = search_data.root_move.previous_score;
			search_data.root_move = depth_lines[0].clone();
			search_data.root_move.previous_score = previous_score;
			// kept for callers that want every line (datagen branching), not just the best move
			search_data.multipv_lines.clone_from(&depth_lines);
		}

		search_data.completed_depth = root_depth;
		if Display::DISPLAY {
			for (i, line) in depth_lines.iter().enumerate() {
				crate::outln!("{}", search_data.line_uci_info(line, i + 1));
			}
		}

		// Node TM: spend less time when the best move took most of this thread's effort, more when it didn't
		let best_nodes = search_data.root_nodes[root_index(search_data.root_move.mv)];
		let total_nodes = search_data.thread_nodes().max(1);
		search_data.time_manager.update_scale(
			root_depth,
			search_data.root_move.mv,
			search_data.root_move.score,
			best_nodes as f64 / total_nodes as f64,
		);

		if search_data
			.time_manager
			.soft_limit_exceeded(&*search_data.shared_data)
			|| search_data.shared_data.stop.load(Ordering::Relaxed)
		// || single_reply
		{
			break;
		}

		// Search to a depth of AT LEAST 6, and if the best move is mate, just return that move,
		// as it will be very hard to find better (it might not be the fastest mate ... but still).
		// I want to implement a checkmate search at some point, so IF the score is Mate, switch to
		// that to try and find a faster mate.
		// Also works for if there are no legal moves of quitting early.
		// Only when there's a clock to save time on (or `go mate`): infinite, depth, nodes and movetime keep searching.
		if root_depth >= 6
			&& search_data.root_move.score.abs() >= Score::MATE_IN_MAX
			&& matches!(
				search_data.time_manager.limits(),
				Limits::Fischer(..) | Limits::Cyclic(..) | Limits::Mate(_)
			) {
			return search_data.root_move.mv;
		}
	}

	search_data.root_move.mv
}

fn search<Node: NodeType>(
	search_data: &mut SearchData,
	mut alpha: i32,
	beta: i32,
	mut depth: i32,
	ply: i32,
	cut_node: bool,
) -> i32 {
	debug_assert!(ply as usize <= MAX_PLY);
	debug_assert!(-Score::INF <= alpha && alpha < beta && beta <= Score::INF);

	search_data
		.shared_data
		.nodes
		.increment(search_data.thread_id);
	search_data.sel_depth = search_data.sel_depth.max(ply as usize + 1);

	if !Node::ROOT && Node::PV {
		search_data.pv_table.clear(ply as usize);
	}

	// Once the hard limit trips, set stop so every other node bails out immediately too
	if search_data.time_manager.check_time(search_data) {
		search_data.shared_data.stop.store(true, Ordering::Relaxed);
	}
	if search_data.shared_data.stop.load(Ordering::Relaxed) || ply >= (MAX_PLY as i32) {
		return Score::NONE;
	}

	if search_data.board.is_draw() && !Node::ROOT {
		return 0;
	}

	// ============ Evaluate on depth 0 ============
	if depth <= 0 {
		return qsearch::<NonPV>(search_data, alpha, beta, ply);
	}

	// ============ TT Probe ============
	let hash = search_data.board.hash();
	let tt_probe = search_data
		.shared_data
		.tt
		.probe(hash, depth, alpha, beta, ply);

	let tt_pv = Node::PV || tt_probe.tt_pv;

	let excluded = search_data.stack[ply].excluded;

	// If the score is `some` - then we have a valid TT move and just return it
	if let Some(score) = tt_probe.score {
		// Don't cut PV nodes short on a TT hit — we need to walk this line
		// ourselves to build an accurate principal variation, not just know
		// its final score.
		if !Node::PV && excluded == Move::NONE {
			return score;
		}
	}
	// ============ Tablebase mate search ============
	if !Node::ROOT
		&& excluded == Move::NONE
		&& search_data.tb_mate_search
		&& crate::tablebase::in_range(&search_data.board)
	{
		search_data
			.shared_data
			.tb_hits
			.fetch_add(1, Ordering::Relaxed);
		return tablebase_search::tablebase_search::<Node>(
			search_data,
			alpha,
			beta,
			depth,
			ply,
			None,
		);
	}

	// ============ Syzygy Probe ============
	// Right after a capture or pawn move with few enough pieces left: the tables' result instead of a search.
	// A win is a lower bound and a loss an upper bound (the score is "TB win in this many plies", a mate could still
	// be better); a draw is exact. PV nodes that can't cut keep the bound for the end of the node.
	let mut tb_min = -Score::INF;
	let mut tb_max = Score::INF;
	if !Node::ROOT
		&& excluded == Move::NONE
		&& search_data.tb_probe_in_search
		&& let Some(wdl) = crate::tablebase::probe_wdl(&search_data.board)
	{
		search_data
			.shared_data
			.tb_hits
			.fetch_add(1, Ordering::Relaxed);
		let score = crate::tablebase::tb_score(wdl, ply);
		let bound = match wdl {
			crate::tablebase::Wdl::Win => Bound::Lower,
			crate::tablebase::Wdl::Loss => Bound::Upper,
			crate::tablebase::Wdl::Draw => Bound::Exact,
		};
		if bound == Bound::Exact
			|| (bound == Bound::Lower && score >= beta)
			|| (bound == Bound::Upper && score <= alpha)
		{
			let tb_depth = (depth + 6).min(MAX_PLY as i32 - 1);
			search_data
				.shared_data
				.tt
				.store(hash, Move::NONE, tb_depth, score, bound, ply, tt_pv);
			return score;
		}
		if Node::PV {
			if bound == Bound::Lower {
				tb_min = score;
				alpha = alpha.max(score);
			} else {
				tb_max = score;
			}
		}
	}

	let in_check: bool = search_data.board.in_check();
	let correction: i32 = search_data.correction(ply);

	let static_eval = if in_check {
		-Score::INF
	} else {
		let raw_eval = search_data.evaluate();
		// /32 failed SPRT (-33 with the fail-low fix), /64 passed
		(raw_eval + correction).clamp(-Score::TB_WIN_IN_MAX + 1, Score::TB_WIN_IN_MAX - 1)
	};

	search_data.stack[ply].static_eval = if in_check { Score::NONE } else { static_eval };

	let improvement = if in_check {
		0
	} else if is_valid(search_data.stack[ply - 2].static_eval) {
		static_eval - search_data.stack[ply - 2].static_eval
	} else if is_valid(search_data.stack[ply - 4].static_eval) {
		static_eval - search_data.stack[ply - 4].static_eval
	} else {
		0
	};

	let improving: bool = improvement > 0;

	// IIR
	if depth >= params::IIR_MIN_DEPTH && tt_probe.best_move == Move::NONE && (Node::PV || cut_node)
	{
		depth -= 1;
	}

	let depth2 = depth * depth;

	// =============================================================================================
	// Razoring
	#[cfg(feature = "razoring")]
	if !Node::PV && !in_check && alpha < 2048 && !tt_probe.best_move.is_quiet() {
		if static_eval < alpha - params::RAZOR_BASE - params::RAZOR_DEPTH2_MULT * depth2 {
			return qsearch::<NonPV>(search_data, alpha, beta, ply);
		}
	}

	// =============================================================================================
	// Reverse futility pruning
	if !Node::PV
		&& !in_check
		&& static_eval - params::RFP_MARGIN * (depth - improving as i32) >= beta
		&& depth <= params::RFP_MAX_DEPTH
		&& beta.abs() < Score::MATE_IN_MAX
	{
		return lerp(static_eval, beta, params::RFP_LERP);
	}

	// =============================================================================================
	// Null move
	if !Node::PV
		&& cut_node
		&& !in_check
		&& excluded == Move::NONE
		&& depth >= params::NMP_MIN_DEPTH
		&& (static_eval >= beta)
		&& ply >= search_data.nmp_min_ply
		&& beta.abs() < Score::MATE_IN_MAX
		&& search_data.board.has_non_pawn_material()
	{
		let reduction = params::NMP_BASE_REDUCTION + depth / params::NMP_DEPTH_DIV;
		// + ((static_eval - beta) * params::NMP_EVAL_MULT / 8192).min(params::NMP_EVAL_MAX);
		search_data.board.make_null_move();
		search_data.stack[ply].moved_piece = Piece::None;
		search_data.stack[ply].moved_to = Square::A1;
		search_data.stack[ply].mv = Move::NONE;
		let score = -search::<NonPV>(
			search_data,
			-beta,
			-beta + 1,
			depth - reduction,
			ply + 1,
			false,
		);
		search_data.board.undo_null_move();

		if score.abs() >= Score::NONE {
			// search abort
			return score;
		}

		if score >= beta {
			let score = if score >= Score::MATE_IN_MAX {
				beta
			} else {
				score
			};

			// If the search is shallow, or already inside a verification, trust
			if search_data.nmp_min_ply != 0 || depth < params::NMP_VERIFY_DEPTH {
				return score;
			}

			// We might be in a zugzwang ... double check it
			// --- Verification search (at a bit of a reduced depth)

			// Confirm with a reduced search, without null moves
			search_data.nmp_min_ply = ply + 3 * (depth - reduction) / 4;
			let v = search::<NonPV>(search_data, beta - 1, beta, depth - reduction, ply, false);
			search_data.nmp_min_ply = 0;

			// Search abort
			if v.abs() >= Score::NONE {
				return v;
			}

			if v >= beta {
				return score;
			}
		}
		// Otherwise we need a full search
	}

	// =============================================================================================
	// ProbCut
	let tt_capture = tt_probe.best_move.is_capture();

	let prob_cut_beta =
		beta + params::PROB_CUT_CONST - params::PROB_CUT_IMPROVING * improving as i32;

	if !Node::PV
		&& cut_node
		&& !in_check
		&& excluded == Move::NONE
		&& depth >= 5
		&& beta.abs() < Score::TB_WIN_IN_MAX
		&& !(tt_probe.tt_score != Score::NONE
			&& tt_probe.tt_score < prob_cut_beta
			&& tt_probe.depth >= depth - 3)
	{
		let mut move_picker = MovePicker::new(
			if tt_capture {
				tt_probe.best_move
			} else {
				Move::NONE
			},
			[Move::NONE; 2],
			ply,
		);

		while let Some(mv) = move_picker.next(search_data) {
			if mv.is_quiet() {
				break;
			}

			if search_data.board.see(mv) < prob_cut_beta - static_eval {
				continue;
			}

			#[cfg(feature = "prefetch")]
			search_data
				.shared_data
				.tt
				.prefetch(search_data.board.key_after(mv));

			let moved_piece = search_data.board.get_piece_on_square(mv.from());
			search_data.stack[ply].moved_piece = moved_piece;
			search_data.stack[ply].moved_to = mv.to();
			search_data.stack[ply].mv = mv;

			search_data.make_move(mv);

			let mut score =
				-qsearch::<NonPV>(search_data, -prob_cut_beta, -prob_cut_beta + 1, ply + 1);
			if score >= prob_cut_beta {
				score = -search::<NonPV>(
					search_data,
					-prob_cut_beta,
					-prob_cut_beta + 1,
					depth - 4,
					ply + 1,
					false,
				);
			}

			search_data.undo_move(mv);
			// Abort
			if score.abs() >= Score::NONE {
				return score;
			}
			// Return score
			if score >= prob_cut_beta {
				search_data.shared_data.tt.store(hash, mv, depth - 3, score, Bound::Lower, ply, tt_pv);
				return score - (prob_cut_beta - beta);
			}
		}
	}

	// =============================================================================================
	// Move Picker
	// Moves are generated in stages as they're needed; see MovePicker
	let mut picker = MovePicker::new(tt_probe.best_move, search_data.killers.get(ply), ply);

	// =============================================================================================
	// Search
	let mut moves_searched: usize = 0;
	let mut best_score = -Score::INF;
	let mut best_move = Move::NONE;
	let alpha_orig = alpha;

	/*
	 * Len of 32 since the average moves is ~35, and some moves in there are going to be non-quiet.
	 *  And even less since the first 5 moves should almost always contain the best move (according
	 *  to my engine). 32 seems like a good balance
	 */
	let mut quiet_moves_tried: [Move; 32] = [Move::NONE; 32];
	let mut quiet_moves_tried_len: usize = 0;

	/*
	 * Len of 16 since the max number of captures in a position is 15; 8 pawns, 2 rooks, 2 knights,
	 * 2 bishops, 1 queen; +1 king (kinda, but the king cant really be captured, but close enough)
	 * = 16 possible captures. Having a length of 8 would likely be fine too. (gonna start with 16).
	 */
	let mut noisy_moves_tried: [Move; 16] = [Move::NONE; 16];
	let mut noisy_moves_tried_len: usize = 0;

	while let Some(mv) = picker.next(search_data) {
		// Skip the excluded move
		if mv == excluded {
			continue;
		}
		// MultiPV: moves an earlier line already took
		if Node::ROOT && search_data.root_excluded.contains(&mv) {
			continue;
		}
		// Syzygy: at a root in the tablebases, only the best-ranked moves
		if Node::ROOT
			&& !search_data.root_tb.is_empty()
			&& !search_data.root_tb.iter().any(|&(m, _)| m == mv)
		{
			continue;
		}

		let is_quiet = mv.is_quiet();
		// let checking: bool = search_data.board.is_checking_move(mv);
		let moved_piece = search_data.board.get_piece_on_square(mv.from());

		let hist = if is_quiet {
			search_data.score_quiet_move(mv, moved_piece, ply)
		} else {
			score_noisy(search_data, mv)
		};

		let mut se_ext: Option<i32> = None;
		if !Node::ROOT && mv == tt_probe.best_move
			&& search_data.stack[ply].excluded == Move::NONE // No current SE
			&& depth >= params::SE_MIN_DEPTH
			&& tt_probe.depth >= depth - params::SE_TT_DEPTH_MARGIN
			&& matches!(tt_probe.bound, Bound::Lower | Bound::Exact)
			&& tt_probe.tt_score.abs() < Score::MATE_IN_MAX
		{
			let singular_beta = tt_probe.tt_score - params::SE_BETA_MULT * depth;
			let singular_depth = (depth - 1) / 2;

			search_data.stack[ply].excluded = mv;
			let score = search::<NonPV>(
				search_data,
				singular_beta - 1,
				singular_beta,
				singular_depth,
				ply,
				cut_node,
			);

			search_data.stack[ply].excluded = Move::NONE;

			// Search aborted
			if score.abs() >= Score::NONE {
				return score;
			}

			if !Node::PV
				&& depth < params::SE_DOUBLE_DEPTH
				&& score < singular_beta - params::SE_DOUBLE_MARGIN
			{
				se_ext = Some(2);
			} else if score < singular_beta {
				se_ext = Some(1);
			} else if singular_beta >= beta {
				return singular_beta; // Multicut
			}
			// TODO: SPRT this separately to just extending - triggers very rarely, unlikely to be better
			// else if tt_probe.tt_score >= beta {
			// 	se_ext = Some(-1);
			// }
		}

		search_data.stack[ply].moved_piece = moved_piece;
		search_data.stack[ply].moved_to = mv.to();
		search_data.stack[ply].mv = mv;
		search_data.stack[ply].threats = search_data
			.board
			.attacks_by_color(!search_data.board.side_to_move());

		// =========================================================================================
		// SEE Pruning
		if !Node::ROOT // Doing things at the root is bad
			&& best_score > -Score::MATE_IN_MAX // ah
			&& depth <= params::SEE_PRUNE_MAX_DEPTH
		// Only near the leaves where these types of moves would be bad to look at
		// && !mv.is_quiet_promotion() // Sprt failed
		{
			let threshold = if is_quiet {
				params::SEE_QUIET_MARGIN * depth
			} else {
				params::SEE_NOISY_MARGIN * depth2
			};
			if search_data.board.see(mv) < threshold {
				continue;
			}
		}

		// =========================================================================================
		// Late move pruning
		// Moves searched later are likely bad
		if !Node::ROOT
			&& !in_check
			&& is_quiet
			&& best_score > -Score::MATE_IN_MAX
			&& !mv.is_promotion()
			&& (moves_searched as i32) >= (params::LMP_BASE + depth2) / (1 + !improving as i32)
		{
			picker.skip_quiets();
			continue;
		}

		// =========================================================================================
		// Quiet Futility Pruning
		if !Node::ROOT
			&& !in_check
			&& is_quiet
			&& !mv.is_promotion()
			&& best_score > -Score::MATE_IN_MAX
			&& depth <= params::QFP_MAX_DEPTH
			&& static_eval
				+ params::QFP_BASE
				+ params::QFP_DEPTH_MULT * depth
				+ hist / params::QFP_HIST_DIV
				<= alpha
		// TODO: Hist 3
		{
			picker.skip_quiets();
			continue;
		}

		// =========================================================================================
		// History Pruning
		if !Node::ROOT
			&& !in_check
			&& is_quiet
			&& best_score > -Score::MATE_IN_MAX
			&& depth <= params::HP_MAX_DEPTH
			&& hist < -params::HP_MARGIN * depth
		{
			continue;
		}

		// Start loading the child's TT cluster now: make_move (board, threats, NNUE delta) runs
		// while it's on its way, instead of the child stalling on it at its probe
		#[cfg(feature = "prefetch")]
		search_data
			.shared_data
			.tt
			.prefetch(search_data.board.key_after(mv));

		// Node TM: count how much effort each root move takes
		let root_nodes_before = if Node::ROOT {
			search_data.thread_nodes()
		} else {
			0
		};

		search_data.make_move(mv);

		let checking = search_data.board.in_check();

		let extentions: i32 = match se_ext {
			Some(x) => x,
			None => checking as i32, // Check extensions
		};

		let mut lmr_reductions: i32 = 0;

		// else if moved_piece.piece_type() == PieceType::Pawn && (mv.to().get_rank() == Rank::R7 || mv.to().get_rank() == Rank::R2){
		// 	extentions = 1;
		// }
		if depth >= params::LMR_MIN_DEPTH && moves_searched >= params::LMR_MIN_MOVES {
			// search the first 3 moves in full, then LMR <- SPSA now says 4
			// Only do LMR when not in check? (might be better)
			lmr_reductions = LMR_TABLE[depth as usize][moves_searched];
			if moves_searched >= params::LMR_NOT_IMPROVING_MIN_MOVES {
				lmr_reductions += params::LMR_NOT_IMPROVING * !improving as i32;
			}

			if is_quiet {
				lmr_reductions -= hist * params::LMR_HIST_MULT / 1024;
			}

			if tt_pv {
				lmr_reductions -= params::LMR_TT_PV;
			}

			// Reduce more when it is a cut node
			if cut_node {
				lmr_reductions += params::LMR_CUT_NODE;
			}

			// Reduce less when the move we give, gives check
			if checking {
				lmr_reductions -= params::LMR_CHECKING;
			}

			// If the best move captures a piece, it's likely bad to not capture a piece; reduce more
			// Will usually be the TT move
			if tt_capture && !mv.is_capture() {
				lmr_reductions += params::LMR_BEST_IS_CAPTURE;
			}

			lmr_reductions -=
				(correction.abs() * params::LMR_CORRECTION_MULT).min(params::LMR_CORRECTION_MAX);

			lmr_reductions /= 1024;
			lmr_reductions = lmr_reductions.clamp(0, depth - 1);
		}

		// ===================== SEARCH ====================
		let new_depth = depth + extentions - 1 - lmr_reductions;
		let mut score: i32;
		if moves_searched == 0 && Node::PV {
			// PV is true for Root
			// Assumed best move: give it a full search; there will never be an LMR here
			// (i.e. extensions will never be less than -1)
			// Null-move should always be false for the PV line
			score = -search::<PV>(search_data, -beta, -alpha, new_depth, ply + 1, false);
		} else {
			// Null-window search; just show move isn't better
			score = -search::<NonPV>(
				search_data,
				-alpha - 1,
				-alpha,
				new_depth,
				ply + 1,
				lmr_reductions > 0 || !cut_node,
			);

			// LMR re-search at full depth is the reduced beat alpha
			// An aborted search (|score| >= NONE) must never trigger a re-search
			let aborted = score.abs() >= Score::NONE;

			if !aborted && lmr_reductions > 0 && score > alpha {
				// If lmr > 0; we cannot be in check, so don't add in the check extension
				score = -search::<NonPV>(
					search_data,
					-alpha - 1,
					-alpha,
					depth + extentions - 1,
					ply + 1,
					!cut_node,
				);
			}

			// PVS re-search at full window if this move raised alpha, and we're on a PV node
			if Node::PV && score.abs() < Score::NONE && score > alpha {
				score = -search::<PV>(
					search_data,
					-beta,
					-alpha,
					depth - 1 + extentions,
					ply + 1,
					false,
				);
			}
		}

		search_data.undo_move(mv);

		if Node::ROOT {
			search_data.root_nodes[root_index(mv)] +=
				search_data.thread_nodes() - root_nodes_before;
		}

		// Basically checking if the search ended
		if score.abs() >= Score::NONE {
			return score;
		}

		debug_assert!(score.abs() <= Score::MATE);

		if score > best_score {
			best_score = score;
			best_move = mv;

			if Node::ROOT {
				// Only trust root moves that beat alpha: a fail-low score is just an upper bound.
				if score > alpha {
					search_data.root_move.mv = mv;
					search_data.root_move.score = score;
					search_data
						.root_move
						.pv
						.commit_from_pv(&search_data.pv_table, 1);
				}
			} else if Node::PV && score > alpha {
				// Below alpha the child may have been a NonPV null-window search, so row ply+1 is stale.
				search_data.pv_table.update(ply as usize, mv);
			}
			// Only need to check if score is better than alpha, when the best score changes.
			if score > alpha {
				alpha = score;
				// Only need to check if alpha is better than beta when alpha changes
				if alpha >= beta {
					let bonus = history_bonus(depth);
					let stm = search_data.board.side_to_move();
					let threats = search_data.board.attacks_by_color(!stm);

					if is_quiet {
						// Quiet Move History Heuristic
						// threats = squares attacked by the OPPONENT of `stm` (the mover).
						// Must match score_quiet()'s convention exactly, or update()/get() write
						// and read different table slots for the same real position.

						for back in [1, 2] {
							let prev = search_data.stack[ply - back];
							search_data.continuation_history.update(
								prev.moved_piece,
								prev.moved_to,
								moved_piece,
								mv.to(),
								bonus,
							);
						}

						search_data.quiet_history.update(threats, stm, mv, bonus);
						for &quiet in &quiet_moves_tried[..quiet_moves_tried_len] {
							search_data
								.quiet_history
								.update(threats, stm, quiet, -bonus);

							for back in [1, 2] {
								let prev = search_data.stack[ply - back];
								search_data.continuation_history.update(
									prev.moved_piece,
									prev.moved_to,
									search_data.board.get_piece_on_square(quiet.from()),
									quiet.to(),
									-bonus,
								);
							}
						}

						// Killers
						search_data.killers.append(ply, mv);
					} else {
						// if !is_quiet {
						let (piece, to_sq) = noisy_key(&search_data.board, mv, stm);

						search_data.noisy_history.update(
							threats,
							search_data.board.get_piece_on_square(mv.from()),
							to_sq,
							piece,
							bonus,
						);
					}
					for &prev in &noisy_moves_tried[..noisy_moves_tried_len] {
						let (piece, to_sq) = noisy_key(&search_data.board, prev, stm);

						search_data.noisy_history.update(
							threats,
							search_data.board.get_piece_on_square(prev.from()),
							to_sq,
							piece,
							-bonus,
						);
					}
					break;
				}
			}
		}
		// Update tested quiets
		if is_quiet && quiet_moves_tried_len < 32 {
			// If we end up > 32, Woah, complex position.
			quiet_moves_tried[quiet_moves_tried_len] = mv;
			quiet_moves_tried_len += 1;
		}
		if !is_quiet && noisy_moves_tried_len < 16 {
			noisy_moves_tried[noisy_moves_tried_len] = mv;
			noisy_moves_tried_len += 1;
		}

		// Update moves searched
		moves_searched += 1;
	}

	// Draw/Mate check: nothing was searched only when there are no legal moves, since every
	// pruning above needs a searched move first (best_score > -MATE_IN_MAX).
	// (Not `moves_searched == 0`: a cutoff on the first move breaks before it's counted)
	if best_score == -Score::INF {
		if excluded != Move::NONE {
			return alpha;
		}

		if in_check {
			return Score::mated_in(ply);
		}
		return 0;
	}

	// Syzygy: a PV node keeps the tables' bound (see the probe)
	if Node::PV {
		best_score = best_score.clamp(tb_min, tb_max);
	}

	// MultiPV lines after the first are searches with root moves left out: keep them out of the TT and histories
	if excluded == Move::NONE && !(Node::ROOT && !search_data.root_excluded.is_empty()) {
		// =============================================================================================
		// TT Store
		let bound = if best_score >= beta {
			Bound::Lower
		} else if best_score <= alpha_orig {
			Bound::Upper
		} else {
			Bound::Exact
		};
		// On a fail low every move was an upper bound, so best_move is just the least-bad guess.
		// Store NONE instead; store() then keeps whatever move was already in the entry.
		let tt_move = if bound == Bound::Upper {
			Move::NONE
		} else {
			best_move
		};
		search_data
			.shared_data
			.tt
			.store(hash, tt_move, depth, best_score, bound, ply, tt_pv);

		// =============================================================================================
		// Update Correction History (pawn + non-pawn)
		// Use tt_move, not best_move: on a fail low best_move is only the least-bad move (often a
		// capture), which would skip most of the negative updates. tt_move is NONE there.
		if !in_check
			&& (tt_move == Move::NONE || tt_move.is_quiet())
			&& !(bound == Bound::Lower && best_score <= static_eval)
			&& !(bound == Bound::Upper && best_score >= static_eval)
		{
			let bonus = (params::CORRHIST_BONUS_MULT * depth * (best_score - static_eval)
				/ params::CORRHIST_BONUS_DIV)
				.clamp(params::CORRHIST_BONUS_MIN, params::CORRHIST_BONUS_MAX);
			search_data.update_correction(bonus, ply);
		}

		// =============================================================================================
		// Fail-low bonus: every move here failed low, so the opponent's quiet move that led here was
		// good for them. Reward it in their quiet and continuation history.
		// TODO: tune
		let prev = search_data.stack[ply - 1];
		if !Node::ROOT && bound == Bound::Upper && prev.mv != Move::NONE && prev.mv.is_quiet() {
			let bonus = history_bonus(depth);
			let them = !search_data.board.side_to_move();
			search_data
				.quiet_history
				.update(prev.threats, them, prev.mv, bonus);
			for back in [2, 3] {
				let before = search_data.stack[ply - back];
				search_data.continuation_history.update(
					before.moved_piece,
					before.moved_to,
					prev.moved_piece,
					prev.moved_to,
					bonus,
				);
			}
		}
	}

	best_score
}

/// like basically everything else, this needs tuning
fn history_bonus(depth: i32) -> i32 {
	(depth * depth * params::HISTORY_BONUS_MULT).min(params::HISTORY_BONUS_MAX)
}

/// `t` is in 1024ths: 0 gives `a`, 1024 gives `b`
const fn lerp(a: i32, b: i32, t: i32) -> i32 {
	a + (b - a) * t / 1024
}
