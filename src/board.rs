mod evaluate;
pub mod generate_moves;
mod is_legal;
mod key_after;
pub(crate) mod make_move;
pub(crate) use make_move::attack_fn_for;
pub use make_move::piece_threats_of;
mod makes_check;
pub mod parse;

use crate::types::{
	Rank,
	bitboard::Bitboard,
	castling::{Castling, CastlingDirections, STANDARD_CASTLING_MASK, STANDARD_CASTLING_ROOKS},
	color::Color,
	hash_keys::HashKeys,
	moves::{Move, MoveFlag},
	piece::{Piece, PieceType},
	square::Square,
};

#[derive(Copy, Clone, Default)]
struct BoardState {
	castling: Castling,
	captured: Piece,
	en_passant: Square,
	hash_keys: HashKeys,
	half_move_clock: u8, // For the 50 move rule
	material: i32,
	plies_from_null: u32,

	checkers: Bitboard,
	pinned: [Bitboard; Color::NUM],
	pinners: [Bitboard; Color::NUM],
	piece_threats: [[Bitboard; PieceType::NUM]; Color::NUM],
	threats_by: [Bitboard; Color::NUM],
}

#[derive(Clone)]
pub struct Board {
	piece_bitboards: [Bitboard; PieceType::NUM], // wow ... I was so confused on how this works - this is so nice
	color_bitboards: [Bitboard; Color::NUM],
	piece_squares: [Piece; Square::NUM],

	board_state: BoardState,
	board_state_stack: Vec<BoardState>,

	// Castling setup, fixed for the game (set when parsing the FEN): which rooks the 4 rights bits mean, and the
	// rights lost by moving from or to each square. Standard chess unless it's Chess960.
	chess960: bool,
	castling_rooks: [[Square; 2]; Color::NUM], // [color][kingside, queenside]
	castling_mask: [u8; Square::NUM],

	half_move_number: usize, // Number of moves in game;  & 1 to get turn
}

impl Board {
	pub fn has_non_pawn_material(&self) -> bool {
		let stm = self.side_to_move();
		(self.color_bitboards[stm]
			^ self.colored_pieces(stm, PieceType::Pawn)
			^ self.colored_pieces(stm, PieceType::King))
		.not_empty()
	}

	pub fn get_piece_on_square(&self, square: Square) -> Piece {
		self.piece_squares[square]
	}

	pub fn get_color(&self, color: Color) -> Bitboard {
		self.color_bitboards[color]
	}

	pub fn king_square(&self, color: Color) -> Square {
		debug_assert!(self.colored_pieces(color, PieceType::King).not_empty());
		self.colored_pieces(color, PieceType::King).lsb()
	}

	pub fn in_check(&self) -> bool {
		self.board_state.checkers.not_empty()
		// let stm = self.side_to_move();
		// self.is_square_attacked(self.king_square(stm), !stm)
	}

	pub fn pieces(&self, pt: PieceType) -> Bitboard {
		self.piece_bitboards[pt]
	}

	pub fn colored_pieces(&self, color: Color, piece_type: PieceType) -> Bitboard {
		self.piece_bitboards[piece_type] & self.color_bitboards[color]
	}

	pub fn occupancies(&self) -> Bitboard {
		self.color_bitboards[Color::White] | self.color_bitboards[Color::Black]
	}

	/// Whether castling follows the Chess960 rules (see `types::variant`): set by the FEN (a king or castling rook
	/// off its standard square, or Shredder-FEN rook files) or by UCI_Chess960. Also decides how castles print.
	pub const fn is_chess960(&self) -> bool {
		self.chess960
	}

	pub fn set_chess960(&mut self, chess960: bool) {
		self.chess960 = chess960;
	}

	/// The castling rook's starting square for these rights (whether or not they're still held)
	pub const fn castling_rook(&self, kind: CastlingDirections) -> Square {
		self.castling_rooks[(kind as u8 >= CastlingDirections::BlackKingside as u8) as usize]
			[kind.side()]
	}

	/// Where the castling rook starts and ends up for `color` castling with `flag`
	pub const fn castling_rook_squares(&self, color: Color, flag: MoveFlag) -> (Square, Square) {
		let kind = CastlingDirections::new(color, flag);
		(self.castling_rook(kind), kind.rook_square())
	}

	/// A move in UCI notation: castles are the king's move (e1g1) in standard chess and king takes its own rook
	/// (e1h1) in Chess960. Any position of the same game works (the castling rooks don't change).
	pub fn move_to_uci(&self, mv: Move) -> String {
		if self.chess960 && mv.is_castling() {
			let color = if mv.from().get_rank() == Rank::R1 {
				Color::White
			} else {
				Color::Black
			};
			let (rook, _) = self.castling_rook_squares(color, mv.flag());
			format!("{}{}", mv.from(), rook)
		} else {
			mv.to_uci()
		}
	}

	pub const fn full_move_number(&self) -> usize {
		self.half_move_number / 2
	}

	pub fn side_to_move(&self) -> Color {
		Color::new((self.half_move_number & 1) as u8)
	}

	pub fn en_passant(&self) -> Square {
		self.board_state.en_passant
	}

	/// Plies since the last capture or pawn move (the 50-move counter)
	pub const fn half_move_clock(&self) -> u8 {
		self.board_state.half_move_clock
	}

	/// The castling rights left, as bits (0 = none): the tablebases only cover positions without any
	pub const fn castling_rights_raw(&self) -> u8 {
		self.board_state.castling.raw()
	}

	pub fn hash(&self) -> u64 {
		self.board_state.hash_keys.zobrist()
	}

	pub fn pawn_key(&self) -> u64 {
		self.board_state.hash_keys.pawn
	}

	/// Hash of one color's non-pawn pieces (king included), for non-pawn correction history
	pub fn non_pawn_key(&self, color: Color) -> u64 {
		self.board_state.hash_keys.non_pawn[color]
	}

	pub const fn material(&self) -> i32 {
		self.board_state.material
	}

	pub fn add_piece(&mut self, piece: Piece, square: Square) {
		self.piece_squares[square] = piece;
		self.color_bitboards[piece.color()].set(square);
		self.piece_bitboards[piece.piece_type()].set(square);
		self.board_state.hash_keys.toggle(piece, square);
	}

	/// Bare position from bitboards, for move generation only (no hash). `pieces` in PieceType order.
	pub(crate) fn load_bitboards(&mut self, colors: [u64; 2], pieces: [u64; 6], en_passant: Square, stm: Color) {
		for sq in self.occupancies() {
			self.piece_squares[sq] = Piece::None;
		}
		self.color_bitboards = [Bitboard(colors[0]), Bitboard(colors[1])];
		for (i, bb) in pieces.iter().enumerate() {
			self.piece_bitboards[i] = Bitboard(*bb);
			let piece_type = PieceType::ALL[i];
			for sq in Bitboard(*bb) {
				let color = if self.color_bitboards[Color::White].contains(sq) { Color::White } else { Color::Black };
				self.piece_squares[sq] = Piece::new(color, piece_type);
			}
		}
		self.board_state.castling = Castling::default();
		self.board_state.en_passant = en_passant;
		self.half_move_number = stm as usize;

		// Move gen only needs the enemy's attacks and the check info
		let enemy = !stm;
		let occ_without_our_king = self.occupancies() ^ self.colored_pieces(stm, PieceType::King);
		let mut attacked = Bitboard(0);
		for piece_type in PieceType::ALL {
			let attack = crate::board::make_move::attack_fn_for(enemy, piece_type);
			for sq in self.colored_pieces(enemy, piece_type) {
				attacked |= attack(sq, occ_without_our_king);
			}
		}
		self.board_state.threats_by[enemy] = attacked;
		self.update_check_info();
	}

	pub fn remove_piece(&mut self, square: Square) -> Piece {
		let piece = self.piece_squares[square];
		debug_assert!(piece != Piece::None);
		self.piece_squares[square] = Piece::None;
		self.color_bitboards[piece.color()].clear(square);
		self.piece_bitboards[piece.piece_type()].clear(square);
		self.board_state.hash_keys.toggle(piece, square);
		piece
	}

	/// Checks for a material draw
	pub fn draw_by_material(&self) -> bool {
		// I will help myself to some other peoples code for this too, I am lazy...
		let stm = self.side_to_move();
		if (self.pieces(PieceType::Pawn)
			| self.pieces(PieceType::Rook)
			| self.pieces(PieceType::Queen))
			!= Bitboard(0)
		{
			return false;
		}

		let piece_count = self.occupancies().popcount();
		if piece_count != 4 {
			return piece_count < 4;
		}

		// Here on, there are exactly 2 non-king minors

		// Here, each side has one minor
		if (self.colored_pieces(stm, PieceType::Bishop)
			| self.colored_pieces(stm, PieceType::Knight))
		.popcount()
			== 1
		{
			//If a king is in a corner, don't auto draw.
			return (Bitboard::CORNERS & self.pieces(PieceType::King)).is_empty();
		}

		if self.pieces(PieceType::Knight) != Bitboard(0) {
			return false;
		}

		(self.pieces(PieceType::Bishop) & Bitboard::LIGHT_SQUARES).popcount() != 1
	}

	pub fn draw_by_fifty_moves(&self) -> bool {
		self.board_state.half_move_clock >= 100
	}

	pub fn draw_by_repetition(&self) -> bool {
		let len = self.board_state_stack.len();
		if len == 0 {
			return false;
		}
		let current: u64 = self.board_state.hash_keys.zobrist();
		// let mut count: i32 = 1;
		let lookback = (self.board_state.half_move_clock as usize)
			.min(self.board_state.plies_from_null as usize)
			.min(len - 1);

		let mut i = 1;
		while i <= lookback {
			let state = self.board_state_stack[len - 1 - i];
			if state.hash_keys.zobrist() == current {
				return true;
			}
			i += 2;
		}
		false
	}

	pub fn is_draw(&self) -> bool {
		self.draw_by_fifty_moves() || self.draw_by_material() || self.draw_by_repetition()
	}

	pub fn refresh_hash(&mut self) {
		self.board_state.hash_keys = HashKeys::default();

		for piece in 0..Piece::NUM {
			let piece = Piece::from_index(piece);
			for square in self.colored_pieces(piece.color(), piece.piece_type()) {
				self.board_state.hash_keys.toggle(piece, square);
			}
		}

		if self.en_passant() != Square::None {
			self.board_state
				.hash_keys
				.toggle_en_passant(self.en_passant());
		}

		if self.side_to_move() == Color::White {
			self.board_state.hash_keys.toggle_side();
		}

		self.board_state
			.hash_keys
			.toggle_castling(self.board_state.castling);
	}

	pub fn piece_type_attacks(&self, color: Color, piece_type: PieceType) -> Bitboard {
		debug_assert!(piece_type != PieceType::None);
		self.board_state.piece_threats[color][piece_type]
	}

	pub fn attacks_by_color(&self, color: Color) -> Bitboard {
		self.board_state.threats_by[color]
	}

	pub fn is_square_attacked(&self, square: Square, by: Color) -> bool {
		(self.board_state.threats_by[by] & square.to_bitboard()).not_empty()
	}

	pub fn checkers(&self) -> Bitboard {
		self.board_state.checkers
	}

	pub fn pinned(&self, color: Color) -> Bitboard {
		self.board_state.pinned[color]
	}
}

impl Default for Board {
	fn default() -> Self {
		Self {
			board_state: BoardState::default(),
			board_state_stack: Vec::with_capacity(2048),

			half_move_number: 0,

			chess960: false,
			castling_rooks: STANDARD_CASTLING_ROOKS,
			castling_mask: STANDARD_CASTLING_MASK,

			piece_squares: [Piece::None; Square::NUM],
			color_bitboards: [Bitboard::default(); Color::NUM],
			piece_bitboards: [Bitboard::default(); PieceType::NUM],
		}
	}
}

impl std::fmt::Display for Board {
	fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
		writeln!(f, "+---+---+---+---+---+---+---+---+")?;
		for rank in (0..8).rev() {
			write!(f, "|")?;
			for file in 0..8 {
				let square = Square::get_board_square(rank, file);
				let symbol: char = self.get_piece_on_square(square).try_into().unwrap_or(' ');
				write!(f, " {symbol} |")?;
			}
			writeln!(f, " {}", rank + 1)?;
			writeln!(f, "+---+---+---+---+---+---+---+---+")?;
		}
		writeln!(f, "  a   b   c   d   e   f   g   h")
	}
}
