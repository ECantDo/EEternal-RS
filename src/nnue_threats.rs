//! NNUE threat inputs: one feature per (attacking piece, its square, attacked piece, its square), for every piece that
//! attacks an occupied square (own pieces it defends included). The scheme Stockfish (SFNNv10) and Reckless use,
//! written for this engine; 66,864 features.
//!
//! Like the piece features they're seen from a perspective: colours swapped and the board flipped top-to-bottom for
//! Black, and every square's file flipped when that perspective's king is on files e-h. They aren't king bucketed.
//!
//! The index packs only pairs that can happen: for each attacker (12 coloured pieces) and its square, the squares it
//! attacks on an empty board, times the kinds of piece it may attack there. Left out:
//!   * pairs that don't add much (`MAP` -1: pawns attacking bishops, queens or kings, nothing attacking kings,
//!     bishops/rooks/kings attacking queens)
//!   * one of each mutual pair: two pieces of the same type attacking each other (enemies, or friends other than
//!     pawns) only count from the higher square
//!
//! The trainer (bullet, examples/eeternal_threats.rs) depends on this crate and calls `for_each_threat` + `feature`,
//! so both sides compute exactly the same inputs.

use crate::types::{bitboard::Bitboard, color::Color};

pub const PAWN: usize = 0;

/// MAP[attacker type][attacked type]: which of the attacker's target kinds this is (per attacked colour), -1 = left out
const MAP: [[i8; 6]; 6] = [
	[0, 1, -1, 2, -1, -1], // pawn
	[0, 1, 2, 3, 4, -1],   // knight
	[0, 1, 2, 3, -1, -1],  // bishop
	[0, 1, 2, 3, -1, -1],  // rook
	[0, 1, 2, 3, 4, -1],   // queen
	[0, 1, 2, 3, -1, -1],  // king
];
/// Target kinds per attacked colour, for each attacker type (the non-negative entries of its `MAP` row)
const TARGETS: [usize; 6] = [3, 5, 4, 4, 5, 4];

/// Squares `piece` (colour * 6 + type, White moving up) attacks from `sq` on an empty board
const fn empty_attacks(piece: usize, sq: usize) -> u64 {
	let (color, kind) = (piece / 6, piece % 6);
	let (r, f) = ((sq / 8) as i32, (sq % 8) as i32);
	let mut out = 0u64;
	const KNIGHT: [(i32, i32); 8] = [(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)];
	const KING: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
	const DIAG: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
	const ORTHO: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
	macro_rules! add {
		($dr:expr, $df:expr) => {{
			let (nr, nf) = (r + $dr, f + $df);
			if nr >= 0 && nr < 8 && nf >= 0 && nf < 8 {
				out |= 1u64 << (nr * 8 + nf);
			}
		}};
	}
	macro_rules! ray {
		($dirs:expr) => {{
			let mut d = 0;
			while d < 4 {
				let (dr, df) = $dirs[d];
				let (mut nr, mut nf) = (r + dr, f + df);
				while nr >= 0 && nr < 8 && nf >= 0 && nf < 8 {
					out |= 1u64 << (nr * 8 + nf);
					nr += dr;
					nf += df;
				}
				d += 1;
			}
		}};
	}
	match kind {
		0 => {
			let dr = if color == 0 { 1 } else { -1 };
			add!(dr, -1);
			add!(dr, 1);
		}
		1 => {
			let mut i = 0;
			while i < 8 {
				add!(KNIGHT[i].0, KNIGHT[i].1);
				i += 1;
			}
		}
		2 => ray!(DIAG),
		3 => ray!(ORTHO),
		4 => {
			ray!(DIAG);
			ray!(ORTHO);
		}
		_ => {
			let mut i = 0;
			while i < 8 {
				add!(KING[i].0, KING[i].1);
				i += 1;
			}
		}
	}
	out
}

struct Tables {
	/// [piece][square]: empty-board attacks
	attacks: [[u64; 64]; 12],
	/// [piece][square]: features of this piece before this square (the attack counts of the squares below it)
	square_offset: [[u32; 64]; 12],
	/// [piece]: attacked squares summed over every square it can stand on
	count: [u32; 12],
	/// [piece]: first feature of this attacker
	base: [u32; 12],
	total: usize,
}

const fn build() -> Tables {
	let mut t = Tables { attacks: [[0; 64]; 12], square_offset: [[0; 64]; 12], count: [0; 12], base: [0; 12], total: 0 };
	let mut offset = 0u32;
	let mut p = 0;
	while p < 12 {
		let mut count = 0u32;
		let mut sq = 0;
		while sq < 64 {
			let a = empty_attacks(p, sq);
			t.attacks[p][sq] = a;
			t.square_offset[p][sq] = count;
			// pawns never stand on the first or last rank
			if p % 6 != PAWN || (sq >= 8 && sq < 56) {
				count += a.count_ones();
			}
			sq += 1;
		}
		t.count[p] = count;
		t.base[p] = offset;
		offset += 2 * TARGETS[p % 6] as u32 * count;
		p += 1;
	}
	t.total = offset as usize;
	t
}

static TABLES: Tables = build();

/// How many threat features there are (input rows of the threat block)
pub const THREAT_FEATURES: usize = build().total;
const _: () = assert!(THREAT_FEATURES == 66_864);

/// Most attacker/attacked pairs a position can have (every piece attacking 8 occupied squares)
pub const MAX_THREATS: usize = 256;

/// Feature index of a pair already seen from the perspective: `attacker`/`attacked` are colour * 6 + type with colour
/// 0 = the perspective's side, squares flipped for it and mirrored. None for the pairs left out.
#[inline]
fn relative_index(attacker: usize, from: usize, attacked: usize, to: usize) -> Option<usize> {
	let (at, qt) = (attacker % 6, attacked % 6);
	let slot = MAP[at][qt];
	if slot < 0 {
		return None;
	}
	let enemy = attacker / 6 != attacked / 6;
	if at == qt && (enemy || at != PAWN) && from < to {
		return None;
	}
	let t = &TABLES;
	let below = t.attacks[attacker][from] & ((1u64 << to) - 1);
	Some(
		t.base[attacker] as usize
			+ ((attacked / 6) * TARGETS[at] + slot as usize) * t.count[attacker] as usize
			+ t.square_offset[attacker][from] as usize
			+ below.count_ones() as usize,
	)
}

/// Feature index of a pair on the real board (pieces colour * 6 + type, White = 0) for `persp`, its file flipped when
/// `flip` (king on files e-h). None for the pairs left out.
#[inline]
pub fn feature(persp: Color, flip: bool, attacker: usize, from: u8, attacked: usize, to: u8) -> Option<usize> {
	let (mut from, mut to) = (from as usize, to as usize);
	let (mut attacker, mut attacked) = (attacker, attacked);
	if persp == Color::Black {
		attacker = (attacker + 6) % 12;
		attacked = (attacked + 6) % 12;
		from ^= 56;
		to ^= 56;
	}
	if flip {
		from ^= 7;
		to ^= 7;
	}
	relative_index(attacker, from, attacked, to)
}

/// A pair as one number: attacker (4 bits), to, from, attacked (4 bits): the order `for_each_threat` makes them in
#[inline]
pub const fn pack(attacker: usize, from: u8, attacked: usize, to: u8) -> u32 {
	(attacker as u32) << 16 | (to as u32) << 10 | (from as u32) << 4 | attacked as u32
}

#[inline]
pub const fn unpack(key: u32) -> (usize, u8, usize, u8) {
	((key >> 16) as usize, ((key >> 4) & 63) as u8, (key & 15) as usize, ((key >> 10) & 63) as u8)
}

/// Every attacker/attacked pair of a position, from the board's own threat maps: `threats` = `piece_threats`
/// (`Board::piece_type_attacks`, or `board::piece_threats_of` from bare bitboards), `pieces` = [colour][type]
/// bitboards (White = 0, Pawn..King). Each occupied square a piece type attacks is traced back to the pieces of that
/// type attacking it (a reverse lookup with the same occupancy, the enemy king left out). Made in increasing `pack`
/// order: attacker, target square, attacker square.
pub fn for_each_threat(threats: &[[Bitboard; 6]; 2], pieces: &[[Bitboard; 6]; 2], mut f: impl FnMut(usize, u8, usize, u8)) {
	use crate::types::{piece::PieceType, square::Square};
	const TYPES: [PieceType; 6] =
		[PieceType::Pawn, PieceType::Knight, PieceType::Bishop, PieceType::Rook, PieceType::Queen, PieceType::King];

	let mut occ = 0u64;
	let mut mailbox = [12u8; 64];
	for (c, side) in pieces.iter().enumerate() {
		for (t, bb) in side.iter().enumerate() {
			occ |= bb.0;
			let mut b = bb.0;
			while b != 0 {
				mailbox[b.trailing_zeros() as usize] = (c * 6 + t) as u8;
				b &= b - 1;
			}
		}
	}
	for c in 0..2 {
		let color = if c == 0 { Color::White } else { Color::Black };
		let occ_missing_their_king = Bitboard(occ ^ pieces[1 - c][5].0);
		for t in 0..6 {
			// pawns of `color` attacking a square stand where the other colour's pawn on it would attack
			let back = crate::board::attack_fn_for(if t == PAWN { !color } else { color }, TYPES[t]);
			let mut hit = threats[c][t].0 & occ;
			while hit != 0 {
				let to = hit.trailing_zeros() as u8;
				hit &= hit - 1;
				let mut from_bb = back(Square::new(to), occ_missing_their_king).0 & pieces[c][t].0;
				while from_bb != 0 {
					let from = from_bb.trailing_zeros() as u8;
					from_bb &= from_bb - 1;
					f(c * 6 + t, from, mailbox[to as usize] as usize, to);
				}
			}
		}
	}
}

/// Every active threat feature for `persp` (sorted): for checks and tests
pub fn features(pieces: &[[Bitboard; 6]; 2], persp: Color, flip: bool) -> Vec<usize> {
	let mut out = Vec::new();
	let threats = crate::board::piece_threats_of(pieces);
	for_each_threat(&threats, pieces, |a, from, q, to| {
		if let Some(i) = feature(persp, flip, a, from, q, to) {
			out.push(i);
		}
	});
	out.sort_unstable();
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Every pair the index can be asked for lands inside the block, and no two pairs share an index
	#[test]
	fn index_is_a_bijection() {
		let mut seen = vec![false; THREAT_FEATURES];
		let mut n = 0;
		for a in 0..12 {
			for from in 0..64 {
				if a % 6 == PAWN && !(8..56).contains(&from) {
					continue;
				}
				let mut targets = TABLES.attacks[a][from];
				while targets != 0 {
					let to = targets.trailing_zeros() as usize;
					targets &= targets - 1;
					for q in 0..12 {
						if let Some(i) = relative_index(a, from, q, to) {
							assert!(i < THREAT_FEATURES);
							assert!(!seen[i], "index {i} used twice");
							seen[i] = true;
							n += 1;
						}
					}
				}
			}
		}
		// everything except the semi-excluded half of same-type pairs is reachable; all reachable indices distinct
		assert!(n > THREAT_FEATURES * 9 / 10, "only {n} of {THREAT_FEATURES} indices used");
	}
}
