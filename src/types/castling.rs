use std::ops::{BitOrAssign, Index, IndexMut};

use super::square::Square;
use crate::types::moves::MoveFlag;
use crate::{board::Board, types::color::Color};

#[derive(Copy, Clone)]
#[repr(u8)]
pub enum CastlingDirections {
	WhiteKingside = 0b0001,
	WhiteQueenside = 0b0010,
	BlackKingside = 0b0100,
	BlackQueenside = 0b1000,
}

/// Castling rights lost when a piece moves from or to each square (king and rooks' starting squares): 0b1111
/// everywhere else. Standard chess; a Chess960 board builds its own (`Board::castling_mask`).
pub const STANDARD_CASTLING_MASK: [u8; 64] = {
	let mut table = [0b1111u8; 64];
	table[Square::E1 as usize] = 0b1100; // king moves: lose both white rights
	table[Square::A1 as usize] = 0b1101; // rook moves/captured: lose white queenside
	table[Square::H1 as usize] = 0b1110; // lose white kingside
	table[Square::E8 as usize] = 0b0011; // See above, but for black
	table[Square::A8 as usize] = 0b0111;
	table[Square::H8 as usize] = 0b1011;
	table
};

/// The castling rooks' starting squares in standard chess, [color][kingside, queenside]
pub const STANDARD_CASTLING_ROOKS: [[Square; 2]; Color::NUM] =
	[[Square::H1, Square::A1], [Square::H8, Square::A8]];

impl CastlingDirections {
	pub const DIRECTIONS: [[Self; 2]; 2] = [
		[Self::WhiteKingside, Self::WhiteQueenside],
		[Self::BlackKingside, Self::BlackQueenside],
	];

	/// Where the king ends up: the g or c file, in Chess960 too (only where it starts from differs)
	pub const fn king_square(self) -> Square {
		match self {
			Self::WhiteKingside => Square::G1,
			Self::WhiteQueenside => Square::C1,
			Self::BlackKingside => Square::G8,
			Self::BlackQueenside => Square::C8,
		}
	}

	/// Where the rook ends up: the f or d file
	pub const fn rook_square(self) -> Square {
		match self {
			Self::WhiteKingside => Square::F1,
			Self::WhiteQueenside => Square::D1,
			Self::BlackKingside => Square::F8,
			Self::BlackQueenside => Square::D8,
		}
	}

	pub const fn new(color: Color, flag: MoveFlag) -> Self {
		match (color, flag) {
			(Color::White, MoveFlag::CastleKingside) => Self::WhiteKingside,
			(Color::White, MoveFlag::CastleQueenside) => Self::WhiteQueenside,
			(Color::Black, MoveFlag::CastleKingside) => Self::BlackKingside,
			(Color::Black, MoveFlag::CastleQueenside) => Self::BlackQueenside,
			_ => unreachable!(),
		}
	}

	/// 0 kingside, 1 queenside (the index into `Board::castling_rooks[color]`)
	pub const fn side(self) -> usize {
		match self {
			Self::WhiteKingside | Self::BlackKingside => 0,
			Self::WhiteQueenside | Self::BlackQueenside => 1,
		}
	}
}

impl<T> Index<CastlingDirections> for [T] {
	type Output = T;

	fn index(&self, index: CastlingDirections) -> &Self::Output {
		&self[index as usize]
	}
}

impl<T> IndexMut<CastlingDirections> for [T] {
	fn index_mut(&mut self, index: CastlingDirections) -> &mut Self::Output {
		&mut self[index as usize]
	}
}

#[derive(Copy, Clone, Default)]
pub struct Castling {
	pub raw: u8,
}

impl Castling {
	pub const fn raw(self) -> u8 {
		self.raw
	}

	pub const fn is_allowed(self, kind: CastlingDirections) -> bool {
		(self.raw & kind as u8) != 0
	}

	/// KQkq, or in Chess960 the castling rooks' files (Shredder-FEN: HAha)
	pub fn to_string(self, board: &Board) -> String {
		if self.raw == 0 {
			return "-".to_string();
		}

		let mut result = String::new();

		let kinds = [
			(CastlingDirections::WhiteKingside, 'K', Color::White),
			(CastlingDirections::WhiteQueenside, 'Q', Color::White),
			(CastlingDirections::BlackKingside, 'k', Color::Black),
			(CastlingDirections::BlackQueenside, 'q', Color::Black),
		];

		for (kind, symbol, color) in kinds {
			if !self.is_allowed(kind) {
				continue;
			}
			if board.is_chess960() {
				let file = (b'a' + board.castling_rook(kind) as u8 % 8) as char;
				result.push(if color == Color::White {
					file.to_ascii_uppercase()
				} else {
					file
				});
			} else {
				result.push(symbol);
			}
		}

		result
	}
}

impl<T> Index<Castling> for [T] {
	type Output = T;

	fn index(&self, index: Castling) -> &Self::Output {
		&self[index.raw as usize]
	}
}

impl BitOrAssign<CastlingDirections> for Castling {
	fn bitor_assign(&mut self, rhs: CastlingDirections) {
		self.raw |= rhs as u8
	}
}

/// KQkq only: FEN parsing (board/parse.rs) handles Chess960's rook files, since it needs the pieces
impl TryFrom<&str> for Castling {
	type Error = String;
	fn try_from(value: &str) -> Result<Castling, Self::Error> {
		let mut castling: Castling = Castling { raw: 0 };
		for chr in value.chars() {
			match chr {
				'Q' => castling |= CastlingDirections::WhiteQueenside,
				'K' => castling |= CastlingDirections::WhiteKingside,
				'q' => castling |= CastlingDirections::BlackQueenside,
				'k' => castling |= CastlingDirections::BlackKingside,
				'-' => (),
				_ => {
					return Err(format!("Invalid castling rules {chr}"));
				}
			}
		}
		Ok(castling)
	}
}
