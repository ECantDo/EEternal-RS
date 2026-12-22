use super::Board;
use crate::types::HOME_RANK;
use crate::types::castling::{Castling, CastlingDirections, STANDARD_CASTLING_ROOKS};
use crate::types::color::Color;
use crate::types::piece::{Piece, PieceType};
use crate::types::square::Square;

pub const STARTPOS: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

impl Board {
	pub fn parse_fen_string(fen: &str) -> Result<Self, String> {
		/*
		1. Piece placement
		2. Active color
		3. Castling
		4. En passant
		5. Half move clock
		6. Full move counter
		 */

		let mut board = Self::default();
		let mut fen_parts = fen.split_whitespace();

		// Piece Placement
		let rows = fen_parts
			.next()
			.ok_or("Missing piece placement")?
			.split('/');

		for (rank, row) in rows.rev().enumerate() {
			let mut file: u8 = 0;

			for chr in row.chars() {
				if let Some(skip) = chr.to_digit(10) {
					file += skip as u8;
					continue;
				}

				let piece = Piece::try_from(chr).map_err(|_| format!("Bad piece {chr}"))?;
				let square = Square::get_board_square(rank as u8, file);

				board.add_piece(piece, square);
				board.board_state.material += piece.wdl_value();
				file += 1;
			}
		}

		// Turn
		let side_to_move = match fen_parts.next() {
			Some("w") => Color::White,
			Some("b") => Color::Black,
			_ => return Err("Bad side to move".to_string()),
		};

		// Castling
		let castling_str = fen_parts.next().ok_or("Missing castling")?;
		board.parse_castling(castling_str)?;

		// En passant
		board.board_state.en_passant = fen_parts
			.next()
			.unwrap_or_default()
			.try_into()
			.unwrap_or_default();

		// 50 moves
		board.board_state.half_move_clock = fen_parts
			.next()
			.unwrap_or_default()
			.parse()
			.unwrap_or_default();

		// Full move
		let full_move: usize = fen_parts
			.next()
			.unwrap_or_default()
			.parse()
			.unwrap_or_default();
		board.half_move_number = full_move * 2 + (side_to_move as usize);

		board.refresh_hash();

		board.refresh_piece_threats();

		Ok(board)
	}

	/// The castling field, with the pieces already placed: KQkq (the outermost rook on that side of the king, which
	/// is X-FEN and covers standard chess) or Shredder-FEN rook files (HAha, upper case for white). Sets the rights,
	/// which rooks they mean and the rights-loss table. A king or castling rook off its standard square makes the
	/// board Chess960.
	fn parse_castling(&mut self, field: &str) -> Result<(), String> {
		let mut castling = Castling::default();
		for chr in field.chars().filter(|&c| c != '-') {
			let color = if chr.is_ascii_uppercase() {
				Color::White
			} else {
				Color::Black
			};
			if self.colored_pieces(color, PieceType::King).is_empty() {
				return Err(format!("Castling rights {chr} without a king"));
			}
			let king = self.king_square(color);
			let home = HOME_RANK[color] as u8;
			if king.get_rank() as u8 != home {
				return Err(format!(
					"Castling rights {chr} with the king off its back rank"
				));
			}
			let king_file = king as u8 % 8;
			let rooks = self.colored_pieces(color, PieceType::Rook);
			let on_home = |file: u8| Square::get_board_square(home, file);
			let rook = match chr.to_ascii_lowercase() {
				'k' => (king_file + 1..8)
					.rev()
					.map(on_home)
					.find(|&sq| rooks.contains(sq)),
				'q' => (0..king_file).map(on_home).find(|&sq| rooks.contains(sq)),
				file @ 'a'..='h' => {
					Some(on_home(file as u8 - b'a')).filter(|&sq| rooks.contains(sq))
				}
				_ => return Err(format!("Invalid castling rights {chr}")),
			}
			.ok_or(format!("No rook for castling rights {chr}"))?;
			let side = if rook as u8 % 8 > king_file { 0 } else { 1 };
			castling |= CastlingDirections::DIRECTIONS[color][side];
			self.castling_rooks[color][side] = rook;
		}

		self.castling_mask = [0b1111; Square::NUM];
		for color in Color::ALL {
			for (side, kind) in CastlingDirections::DIRECTIONS[color]
				.into_iter()
				.enumerate()
			{
				if !castling.is_allowed(kind) {
					continue;
				}
				let (king, rook) = (self.king_square(color), self.castling_rooks[color][side]);
				self.castling_mask[king as usize] &= !(kind as u8);
				self.castling_mask[rook as usize] &= !(kind as u8);
				if king.get_file() as u8 != 4 || rook != STANDARD_CASTLING_ROOKS[color][side] {
					self.chess960 = true;
				}
			}
		}
		self.board_state.castling = castling;
		Ok(())
	}

	pub fn startpos() -> Self {
		Self::parse_fen_string(STARTPOS).unwrap()
	}
}
