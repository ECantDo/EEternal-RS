use crate::search::move_ordering::CAPTURE_VALUE;
use crate::{
	board::generate_moves::{AllMoves, CapturesOnly},
	params,
	search::{
		move_ordering::OrderedMoves,
		search_types::SearchData,
		{NodeType, NonPV},
	},
	types::{MAX_PLY, moves::Move, score::Score},
	types::{move_list::MoveList, piece::PieceType, tt::Bound},
};
use std::sync::atomic::Ordering;

pub fn qsearch<Node: NodeType>(
	search_data: &mut SearchData,
	mut alpha: i32,
	beta: i32,
	ply: i32,
) -> i32 {
	debug_assert!(!Node::ROOT);
	debug_assert!(ply as usize <= MAX_PLY);
	debug_assert!(-Score::INF <= alpha && alpha < beta && beta <= Score::INF);
	// debug_assert!(NODE::PV || alpha == beta - 1);

	search_data
		.shared_data
		.nodes
		.increment(search_data.thread_id);
	search_data.sel_depth = search_data.sel_depth.max(ply as usize + 1);

	if alpha >= beta {
		return alpha;
	}

	if search_data.board.is_draw() {
		return 0;
	}

	let hash = search_data.board.hash();
	let tt_probe = search_data.shared_data.tt.probe(hash, 0, alpha, beta, ply);
	if let Some(score) = tt_probe.score {
		return score;
	}
	
	let tt_pv = Node::PV || tt_probe.tt_pv;

	if search_data.time_manager.check_time(search_data)
		|| search_data.shared_data.stop.load(Ordering::Relaxed)
	{
		return Score::NONE;
	}

	let in_check = search_data.board.in_check();

	let alpha_orig = alpha;
	let mut stand_pat: i32;

	// The raw NNUE eval: from the TT when this position's entry has one, else evaluated (Score::NONE in check)
	let raw_eval = if in_check {
		Score::NONE
	} else if tt_probe.static_eval != Score::NONE {
		search_data.update_accumulators();
		tt_probe.static_eval
	} else {
		search_data.evaluate()
	};

	if in_check {
		stand_pat = Score::mated_in(ply);
	} else {

		// /32 failed SPRT (-33 with the fail-low fix), /64 passed
		let correction: i32 = search_data.correction(ply);
		stand_pat = (raw_eval + correction).clamp(-Score::TB_WIN_IN_MAX + 1, Score::TB_WIN_IN_MAX - 1);

		if tt_probe.depth != -1 {
			if tt_probe.bound == Bound::Lower {
				if tt_probe.tt_score > stand_pat {
					stand_pat = tt_probe.tt_score;
				}
			} else {
				if tt_probe.tt_score < stand_pat {
					stand_pat = tt_probe.tt_score;
				}
			}
		}

		if stand_pat >= beta {
			search_data
				.shared_data
				.tt
				.store(hash, Move::NONE, 0, stand_pat, raw_eval, Bound::Lower, ply, tt_pv);
			return stand_pat;
		}
		if stand_pat > alpha {
			alpha = stand_pat;
		}
	}

	if ply as usize >= MAX_PLY {
		// Will return a mate score if in check
		return stand_pat;
	}

	let mut move_list: MoveList = if in_check {
		search_data.board.generate_all_legal_moves::<AllMoves>()
	} else {
		search_data.board.generate_all_legal_moves::<CapturesOnly>()
	};

	if move_list.is_empty() {
		// Draw/Mate check
		if in_check {
			return Score::mated_in(ply);
		}
		return stand_pat;
	}

	let mut best_score: i32 = stand_pat;
	let mut best_move: Move = Move::NONE;

	let mut ordered_moves = OrderedMoves::new(&mut move_list);
	ordered_moves.score_moves(search_data, tt_probe.best_move, ply);

	for move_entry in ordered_moves {
		let mv = move_entry.mv();

		// Don't prune when in check ; must search all positions
		// also don't prune TT
		if !in_check && mv != tt_probe.best_move {
			// let move_score = move_entry.score();
			let see_score = move_entry.score() - CAPTURE_VALUE;

			// SEE pruning: skip captures that lose material outright.
			if see_score < 0 {
				continue;
			}

			// Delta pruning: even winning this capture can't reach alpha.
			let captured_type: PieceType = if mv.is_en_passant() {
				PieceType::Pawn
			} else {
				search_data.board.get_piece_on_square(mv.to()).piece_type()
			};

			let captured_value: i32 = captured_type.value();
			if stand_pat + captured_value + params::QS_DELTA_MARGIN < alpha {
				continue;
			}
		}

		#[cfg(feature = "prefetch")]
		search_data
			.shared_data
			.tt
			.prefetch(search_data.board.key_after(mv));

		search_data.make_move(mv);
		let score = -qsearch::<NonPV>(search_data, -beta, -alpha, ply + 1);
		search_data.undo_move(mv);

		if score.abs() >= Score::NONE {
			return score;
		}
		if score > best_score {
			best_score = score;
			best_move = mv;

			if score > alpha {
				alpha = score;

				if alpha >= beta {
					break;
				}
			}
		}
	}

	let bound = if best_score >= beta {
		Bound::Lower
	} else if best_score > alpha_orig {
		Bound::Exact
	} else {
		Bound::Upper
	};

	search_data
		.shared_data
		.tt
		.store(hash, best_move, 0, best_score, raw_eval, bound, ply, tt_pv);

	best_score
}
