use crate::board::Board;
use crate::types::UP_DIR;
use crate::types::moves::{Move, MoveFlag};
use crate::types::piece::{Piece, PieceType};
use crate::types::square::Square;
use crate::types::zobrist::ZOBRIST;

impl Board {
	/// The Zobrist key `make_move(mv)` would produce, without making the move: the same toggles
	/// in the same cases. Used to prefetch the child's TT cluster early.
	pub fn key_after(&self, mv: Move) -> u64 {
		let from = mv.from();
		let to = mv.to();
		let us = self.side_to_move();
		let piece = self.get_piece_on_square(from);

		let mut key = self.hash() ^ ZOBRIST.side;
		if self.board_state.en_passant != Square::None {
			key ^= ZOBRIST.en_passant[self.board_state.en_passant as usize];
		}

		if mv.is_castling() {
			let (rook_from, rook_to) = self.castling_rook_squares(us, mv.flag());
			let rook = Piece::new(us, PieceType::Rook);
			key ^= ZOBRIST.pieces[piece][from]
				^ ZOBRIST.pieces[piece][to]
				^ ZOBRIST.pieces[rook][rook_from]
				^ ZOBRIST.pieces[rook][rook_to];
		} else {
			key ^= ZOBRIST.pieces[piece][from];
			if mv.is_en_passant() {
				let cap = to.shift(-UP_DIR[us]);
				key ^= ZOBRIST.pieces[self.get_piece_on_square(cap)][cap];
			} else if mv.is_capture() {
				key ^= ZOBRIST.pieces[self.get_piece_on_square(to)][to];
			}
			let placed = if mv.is_promotion() {
				Piece::new(us, mv.promotion_piece_type())
			} else {
				piece
			};
			key ^= ZOBRIST.pieces[placed][to];
			if mv.flag() == MoveFlag::DoublePush {
				key ^= ZOBRIST.en_passant[((from as usize) + (to as usize)) / 2];
			}
		}

		let old = self.board_state.castling;
		let mut new = old;
		new.raw &= self.castling_mask[from as usize] & self.castling_mask[to as usize];
		key ^ ZOBRIST.castling[old] ^ ZOBRIST.castling[new]
	}
}

#[cfg(test)]
mod tests {
	use crate::board::{Board, generate_moves::AllMoves, make_move::UpdateThreats};

	/// Every node of perft trees: `key_after` must equal the key after `make_move`.
	#[test]
	fn matches_make_move() {
		const PERFT: &[(&str, u32)] = &[
			(
				"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
				4,
			),
			(
				"r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
				3,
			),
			("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 5),
			(
				"r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
				3,
			),
			(
				"rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
				3,
			),
			(
				"bqnb1rkr/pp3ppp/3ppn2/2p5/5P2/P2P4/NPP1P1PP/BQ1BNRKR w HFhf - 2 9",
				3,
			),
			("1r2k1r1/pppppppp/8/8/8/8/PPPPPPPP/1R2K1R1 w GBgb - 0 1", 3),
			("nrk3rn/8/8/8/8/8/8/NRK3RN w GBgb - 0 1", 3),
		];

		fn walk(board: &mut Board, depth: u32, count: &mut u64) {
			let moves = board.generate_all_legal_moves::<AllMoves>();
			for entry in &moves {
				let mv = entry.mv();
				let predicted = board.key_after(mv);
				board.make_move::<UpdateThreats>(mv);
				assert_eq!(predicted, board.hash(), "{} into {}", mv.to_uci(), board);
				*count += 1;
				if depth > 1 {
					walk(board, depth - 1, count);
				}
				board.undo_move(mv);
			}
		}

		let mut count = 0;
		for &(fen, depth) in PERFT {
			let mut board = Board::parse_fen_string(fen).unwrap_or_else(|e| panic!("{fen}: {e}"));
			walk(&mut board, depth, &mut count);
		}
		assert!(count > 1_000_000, "{count}");
	}
}
