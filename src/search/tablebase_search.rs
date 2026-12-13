use crate::{
	board::{
		generate_moves::AllMoves,
		make_move::{DontUpdateThreats, UpdateThreats},
	},
	search::{NodeType, NonPV, PV, move_ordering::OrderedMoves, search_types::SearchData},
	tablebase::{Wdl, probe_dtz, tb_score},
	types::{MAX_MOVES, MAX_PLY, move_list::MoveList, moves::Move, score::Score, tt::Bound},
};
use std::sync::atomic::Ordering;

/// `known_dtz`: this position's DTZ if the caller already probed it (every node probes its children to order
/// them), so it isn't probed twice; None = probe it here.
pub(crate) fn tablebase_search<Node: NodeType>(
	search_data: &mut SearchData,
	mut alpha: i32,
	mut beta: i32,
	depth: i32,
	ply: i32,
	known_dtz: Option<i32>,
) -> i32 {
	search_data
		.shared_data
		.nodes
		.increment(search_data.thread_id);
	search_data.sel_depth = search_data.sel_depth.max(ply as usize + 1);


	if Node::PV {
		search_data.pv_table.clear(ply as usize);
	}

	// Out of time
	if search_data.time_manager.check_time(search_data) {
		search_data.shared_data.stop.store(true, Ordering::Relaxed);
	}
	if search_data.shared_data.stop.load(Ordering::Relaxed) {
		return Score::NONE;
	}

	let alpha_orig = alpha;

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

	// =============================================================================================
	// Mate distance Pruning
	alpha = alpha.max(Score::mated_in(ply));
	beta = beta.min(-Score::mated_in(ply + 1));
	if alpha >= beta {
		return alpha;
	}

	// =============================================================================================
	// Generate legal moves

	let mut moves: MoveList = search_data.board.generate_all_legal_moves::<AllMoves>();

	if moves.is_empty() {
		return if search_data.board.in_check() {
			Score::mated_in(ply)
		} else {
			0
		};
	}

	let Some(dtz) = known_dtz.or_else(|| probe_dtz(&search_data.board)) else {
		return 0;
	};
	// whose win it is, from the side to move's view (|dtz| > 100: drawn by the 50-move rule)
	let wdl = match dtz {
		1..=100 => Wdl::Win,
		-100..=-1 => Wdl::Loss,
		_ => return 0,
	};
	// `ply` counts from the main search's root, so it can't say whose turn it is; `wdl` does: Win at the winner's
	// nodes, Loss at the defender's (only moves that keep the win are searched)

	// out of depth, or no mate fits in what's left -- shows this is winning
	if depth <= 0 || dtz.abs() - 1 > depth || ply >= MAX_PLY as i32 {
		return tb_score(wdl, ply);
	}

	// We are in a winning position, there is a mate somewhere

	// =============================================================================================
	// Score the moves
	// Both sides probe every child (winner: only moves that keep the win, shortest first; defender: longest loss
	// first, which finds the cutoffs) and hand each child its DTZ, so no position is probed twice. Skipping the
	// defender's probes was tried: 1.8x the nps but 3.8x the nodes in KQK (2026-12-12)
	let mut child_dtz = [None; MAX_MOVES];
	for i in 0..moves.len() {
		let mv: Move = moves[i].mv();

		search_data.board.make_move::<DontUpdateThreats>(mv);
		let dtz_probe = probe_dtz(&search_data.board);
		search_data.board.undo_move(mv);
		child_dtz[i] = dtz_probe;

		let score = if mv == tt_probe.best_move {
			// Search the TT move first :3
			Score::INF
		} else {
			match dtz_probe {
				// child loses (d < 0): good for me; the faster, the better (d = -1 → 999, best)
				// Also check if the mate is possible to be found in the existing depth
				Some(d)
					if wdl == Wdl::Win && (-100..=-1).contains(&d) && d.abs() - 1 <= depth - 1 =>
				{
					1000 + d
				}
				// child wins (d > 0): bad for me; the slower, the better (d = 100 → -900, best of the bad)
				Some(d) if wdl == Wdl::Loss && (1..=100).contains(&d) => -1000 + d,
				// a winner throwing the win away, draws, cursed results, missing tables: don't search
				_ => -Score::INF,
			}
		};

		moves.set_score(i, score);
	}

	// =============================================================================================
	// Order the moves

	let moves_len = moves.len();
	let mut moves_copy = [Move::NONE; MAX_MOVES];
	for i in 0..moves_len {
		moves_copy[i] = moves[i].mv();
	}
	let ordered_moves = OrderedMoves::new(&mut moves);
	// Moves are already scored, and re-scoring them would give a bad move order

	let mut best_move = Move::NONE;
	let mut best_score = -Score::INF;

	let mut moves_searched = 0i32;

	// =============================================================================================
	// Search the moves
	for move_entry in ordered_moves {
		// Negative scores are winning - scored by the child DTZ
		// break on a "don't evaluate"
		if move_entry.score() == -Score::INF {
			break;
		}

		let mv = move_entry.mv();
		// the DTZ this node probed for the child, so the child doesn't probe it again
		let known = (0..moves_len).find(|&i| moves_copy[i] == mv).and_then(|i| child_dtz[i]);

		search_data.board.make_move::<UpdateThreats>(mv);
		// PVS
		let mut score: i32;
		if Node::PV && moves_searched == 0 {
			score = -tablebase_search::<PV>(search_data, -beta, -alpha, depth - 1, ply + 1, known);
		} else {
			score = -tablebase_search::<NonPV>(search_data, -alpha - 1, -alpha, depth - 1, ply + 1, known);
			if Node::PV && score.abs() < Score::NONE && score > alpha && score < beta {
				score = -tablebase_search::<PV>(search_data, -beta, -alpha, depth - 1, ply + 1, known);
			}
		}
		search_data.board.undo_move(mv);
		if score.abs() >= Score::NONE {
			return score; // aborted: nothing to store
		}
		moves_searched += 1;

		if score > best_score {
			best_score = score;
			best_move = mv;
			if Node::PV && score > alpha {
				// Below alpha the child may have been a null-window search
				search_data.pv_table.update(ply as usize, mv);
			}
			if score > alpha {
				alpha = score;

				if alpha >= beta {
					break;
				}
			}
		}
	}

	if best_score == -Score::INF {
		return tb_score(wdl, ply);
	}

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

	best_score
}
