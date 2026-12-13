use crate::attacking::{
	get_bishop_attacks, get_knight_attacks, get_pawn_attacks, get_queen_attacks, get_rook_attacks,
};
use crate::board::Board;
use crate::rays::line_through;
use crate::types::UP_DIR;
use crate::types::bitboard::Bitboard;
use crate::types::moves::Move;
use crate::types::piece::PieceType;
use crate::types::square::Square;

impl Board {
	/// Whether a pseudo-legal move gives check, without making it.
	pub fn is_checking_move(&self, mv: Move) -> bool {
		let us = self.side_to_move();
		let ksq = self.king_square(!us);
		let from = mv.from();
		let to = mv.to();
		let from_bb = from.to_bitboard();
		let occ = self.occupancies();

		if mv.is_castling() {
			// The rook gives the only possible direct check. The king leaving its square can
			// also uncover one of our sliders along the back rank (Chess960).
			let (rook_from, rook_to) = self.castling_rook_squares(us, mv.flag());
			let occ_after = (occ ^ from_bb ^ rook_from.to_bitboard())
				| to.to_bitboard()
				| rook_to.to_bitboard();
			return get_rook_attacks(rook_to, occ_after).contains(ksq)
				|| self.slider_sees_king(ksq, occ_after, from_bb | rook_from.to_bitboard());
		}

		let mut occ_after = (occ ^ from_bb) | to.to_bitboard();
		if mv.is_en_passant() {
			occ_after = occ_after ^ to.shift(-UP_DIR[us]).to_bitboard();
		}

		// Direct check by the piece on its new square (the promoted piece for promotions)
		let moved = if mv.is_promotion() {
			mv.promotion_piece_type()
		} else {
			self.get_piece_on_square(from).piece_type()
		};
		let attacks = match moved {
			PieceType::Pawn => get_pawn_attacks(to, us),
			PieceType::Knight => get_knight_attacks(to),
			PieceType::Bishop => get_bishop_attacks(to, occ_after),
			PieceType::Rook => get_rook_attacks(to, occ_after),
			PieceType::Queen => get_queen_attacks(to, occ_after),
			_ => Bitboard(0),
		};
		if attacks.contains(ksq) {
			return true;
		}

		// Discovered check. En passant removes two pieces, so it always gets the full test.
		// Otherwise only a piece leaving a line through the king can uncover anything.
		if !mv.is_en_passant() {
			let line = line_through(from, ksq);
			if line.is_empty() || line.contains(to) {
				return false;
			}
		}
		self.slider_sees_king(ksq, occ_after, from_bb)
	}

	/// Whether one of the side to move's sliders (except those on `exclude`) attacks `ksq` through `occ`.
	fn slider_sees_king(&self, ksq: Square, occ: Bitboard, exclude: Bitboard) -> bool {
		let us = self.side_to_move();
		let queens = self.colored_pieces(us, PieceType::Queen);
		let diagonal = (self.colored_pieces(us, PieceType::Bishop) | queens) & !exclude;
		let straight = (self.colored_pieces(us, PieceType::Rook) | queens) & !exclude;
		((get_bishop_attacks(ksq, occ) & diagonal) | (get_rook_attacks(ksq, occ) & straight))
			.not_empty()
	}
}

#[cfg(test)]
mod tests {
	use crate::board::{Board, generate_moves::AllMoves, make_move::UpdateThreats};

	const FENS: &[&str] = &[
		"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
		"r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
		"8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
		"r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
		"rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
		// castling checks: the rook lands on f1 / d1 facing the king
		"5k2/8/8/8/8/8/8/4K2R w K - 0 1",
		"3k4/8/8/8/8/8/8/R3K3 w Q - 0 1",
		// en passant that uncovers a rook / bishop on the enemy king
		"8/8/8/k2pP2R/8/8/8/7K w - d6 0 1",
		"8/8/8/R2pP2k/8/8/8/K7 w - d6 0 1",
		"8/8/2k5/3pP3/8/8/8/K6B w - d6 0 1",
		// promotions, including x-rays through the from square
		"1r2k3/2P5/8/8/8/8/5p2/2K3R1 b - - 0 1",
		"3k4/1P6/8/8/8/8/8/K7 w - - 0 1",
		"7k/P7/8/8/8/8/8/K7 w - - 0 1",
		// discovered checks
		"4k3/8/8/4N3/8/8/8/4R1K1 w - - 0 1",
		"7k/8/8/8/3N4/8/8/Q3K3 w - - 0 1",
		"4k3/8/8/8/8/8/4P3/4R1K1 w - - 0 1",
		// Chess960: king landing on its rook's square, king staying put, rook checks
		"1r2k1r1/pppppppp/8/8/8/8/PPPPPPPP/1R2K1R1 w GBgb - 0 1",
		"nrk3rn/8/8/8/8/8/8/NRK3RN w GBgb - 0 1",
		"5k2/8/8/8/8/8/8/5KR1 w G - 0 1",
		"3k4/8/8/8/8/8/8/1RK5 w B - 0 1",
	];

	#[test]
	fn matches_make_move() {
		let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
		let mut positions = 0;
		let mut checks = 0;

		for fen in FENS {
			let start = Board::parse_fen_string(fen).unwrap_or_else(|e| panic!("{fen}: {e}"));
			for _ in 0..6 {
				let mut board = start.clone();
				for _ in 0..60 {
					let moves = board.generate_all_legal_moves::<AllMoves>();
					if moves.is_empty() {
						break;
					}
					for entry in &moves {
						let mv = entry.mv();
						let predicted = board.is_checking_move(mv);
						board.make_move::<UpdateThreats>(mv);
						let actual = board.in_check();
						board.undo_move(mv);
						assert_eq!(predicted, actual, "{} in {board}", board.move_to_uci(mv));
						checks += actual as usize;
					}
					positions += 1;

					seed ^= seed << 13;
					seed ^= seed >> 7;
					seed ^= seed << 17;
					board.make_move::<UpdateThreats>(moves.get((seed % moves.len() as u64) as usize).mv());
				}
			}
		}
		assert!(positions > 1000);
		assert!(checks > 500);
	}
}
