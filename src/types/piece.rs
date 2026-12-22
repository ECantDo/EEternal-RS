use std::{
	fmt::Display,
	ops::{Index, IndexMut},
};

use crate::types::color::Color;

// =================================================================================================
// Declare types
// =================================================================================================

#[derive(Copy, Clone, Default, Eq, PartialEq, Debug)]
#[repr(u8)]
pub enum Piece {
	WhitePawn,
	BlackPawn,
	WhiteKnight,
	BlackKnight,
	WhiteBishop,
	BlackBishop,
	WhiteRook,
	BlackRook,
	WhiteQueen,
	BlackQueen,
	WhiteKing,
	BlackKing,
	#[default]
	None,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum PieceType {
	Pawn,
	Knight,
	Bishop,
	Rook,
	Queen,
	King,
	None,
}

// =================================================================================================
// Piece Impl
// =================================================================================================

impl Piece {
	pub const NUM: usize = 12;

	pub const ALL: [Self; Self::NUM] = [
		Self::WhitePawn,
		Self::BlackPawn,
		Self::WhiteKnight,
		Self::BlackKnight,
		Self::WhiteBishop,
		Self::BlackBishop,
		Self::WhiteRook,
		Self::BlackRook,
		Self::WhiteQueen,
		Self::BlackQueen,
		Self::WhiteKing,
		Self::BlackKing,
	];

	pub const fn new(color: Color, piece_type: PieceType) -> Self {
		unsafe { std::mem::transmute(((piece_type as u8) << 1) | (color as u8)) }
	}

	pub const fn piece_type(self) -> PieceType {
		unsafe { std::mem::transmute(self as u8 >> 1) }
	}

	pub const fn color(self) -> Color {
		unsafe { std::mem::transmute(self as u8 & 1) }
	}

	pub const fn value(self) -> i32 {
		self.piece_type().value()
	}

	pub const fn wdl_value(self) -> i32 {
		self.piece_type().wdl_value()
	}

	pub const fn from_index(i: usize) -> Self {
		debug_assert!(i < Self::NUM);
		unsafe { std::mem::transmute(i as u8) }
	}
}

impl TryFrom<char> for Piece {
	type Error = ();
	fn try_from(value: char) -> Result<Self, Self::Error> {
		let index = "PpNnBbRrQqKk".find(value).ok_or(())?;
		Ok(Self::from_index(index))
	}
}

impl TryInto<char> for Piece {
	type Error = ();

	fn try_into(self) -> Result<char, Self::Error> {
		let c = match self {
			Self::WhitePawn => 'P',
			Self::BlackPawn => 'p',
			Self::WhiteKnight => 'N',
			Self::BlackKnight => 'n',
			Self::WhiteBishop => 'B',
			Self::BlackBishop => 'b',
			Self::WhiteRook => 'R',
			Self::BlackRook => 'r',
			Self::WhiteQueen => 'Q',
			Self::BlackQueen => 'q',
			Self::WhiteKing => 'K',
			Self::BlackKing => 'k',
			Self::None => return Err(()),
		};
		Ok(c)
	}
}

impl Display for Piece {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", TryInto::<char>::try_into(*self).unwrap())
	}
}

impl<T> Index<Piece> for [T] {
	type Output = T;

	fn index(&self, index: Piece) -> &Self::Output {
		&self[index as usize]
	}
}

impl<T> IndexMut<Piece> for [T] {
	fn index_mut(&mut self, index: Piece) -> &mut Self::Output {
		&mut self[index as usize]
	}
}

// =================================================================================================
// PieceType Impl
// =================================================================================================
impl PieceType {
	pub const NUM: usize = 6;

	pub const ALL: [PieceType; Self::NUM] = [
		PieceType::Pawn,
		PieceType::Knight,
		PieceType::Bishop,
		PieceType::Rook,
		PieceType::Queen,
		PieceType::King,
	];

	pub const fn new(value: usize) -> Self {
		debug_assert!(value < Self::NUM);
		unsafe { std::mem::transmute(value as u8) }
	}

	pub const fn value(self) -> i32 {
		match self {
			Self::Pawn => crate::params::PAWN_VALUE,
			Self::Knight => crate::params::KNIGHT_VALUE,
			Self::Bishop => crate::params::BISHOP_VALUE,
			Self::Rook => crate::params::ROOK_VALUE,
			Self::Queen => crate::params::QUEEN_VALUE,
			Self::King => 0,
			Self::None => 0,
		}
	}

	pub const fn wdl_value(self) -> i32 {
		match self {
			Self::Pawn => 1,
			Self::Knight | Self::Bishop => 3,
			Self::Rook => 5,
			Self::Queen => 9,
			Self::King | Self::None => 0,
		}
	}
}

impl<T> Index<PieceType> for [T] {
	type Output = T;

	fn index(&self, index: PieceType) -> &Self::Output {
		&self[index as usize]
	}
}

impl<T> IndexMut<PieceType> for [T] {
	fn index_mut(&mut self, index: PieceType) -> &mut Self::Output {
		&mut self[index as usize]
	}
}
