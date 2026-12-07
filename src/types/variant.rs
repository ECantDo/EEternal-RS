/// Which castling rules the board plays by, as a type parameter (like `NodeType` in search and `GenType` in move
/// generation): each castling function gets a copy per variant, so standard chess keeps its fixed squares and masks
/// and Chess960's general path costs it nothing.
///
/// Only the castling code is generic over this. Everything else (search, the move picker, make/undo for every other
/// move) is the same in both variants, so the board picks the variant once per call with `Board::is_chess960()`
/// (a perfectly predicted branch), e.g.
///
/// ```ignore
/// if self.is_chess960() {
/// 	self.collect_castling_for::<Chess960>(ml)
/// } else {
/// 	self.collect_castling_for::<Standard>(ml)
/// }
/// ```
///
/// rather than threading a `V: Variant` through `search` and everything it calls (that would compile the whole search
/// twice for a few castling lines).
pub trait Variant {
	const CHESS960: bool;
}

/// King on e1/e8, rooks on a/h: the fixed squares and masks
pub struct Standard;
impl Variant for Standard {
	const CHESS960: bool = false;
}

/// King and rooks anywhere on the back rank (between them, king between the rooks): castling squares come from the
/// board (the rooks' starting files, read from the FEN)
pub struct Chess960;
impl Variant for Chess960 {
	const CHESS960: bool = true;
}
