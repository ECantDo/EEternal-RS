use super::{MAX_MOVES, moves::Move};
use crate::search::see::SEE;
use crate::types::score::Score;
use std::mem::MaybeUninit;

#[repr(C)]
#[derive(Copy, Clone)]
pub struct MoveEntry {
	ordering_score: i32, // 4
	see_score: i16,      // 2
	mv: Move,            // 2
}

impl MoveEntry {
	pub fn default() -> Self {
		Self {
			mv: Move::NONE,
			see_score: SEE::NONE,
			ordering_score: Score::ZERO,
		}
	}

	pub fn mv(&self) -> Move {
		self.mv
	}

	pub fn score(&self) -> i32 {
		self.ordering_score
	}

	pub fn see_score(&self) -> Option<i32> {
		(self.see_score != SEE::NONE).then_some(self.see_score as i32)
	}
}
/// Don't populate the list with 0 - only upto `len` will be populated and needed - don't waste cycles
pub struct MoveList {
	moves: [MaybeUninit<MoveEntry>; MAX_MOVES],
	len: usize,
}

impl MoveList {
	pub fn new() -> Self {
		Self {
			moves: [const { MaybeUninit::uninit() }; MAX_MOVES],
			len: 0,
		}
	}

	/// The entries in use
	#[inline]
	pub fn as_slice(&self) -> &[MoveEntry] {
		// SAFETY: entries 0..len are all initialized (push writes each before len covers it; remove, swap and
		// place_first only move entries within 0..len)
		unsafe { std::slice::from_raw_parts(self.moves.as_ptr() as *const MoveEntry, self.len) }
	}

	#[inline]
	fn as_mut_slice(&mut self) -> &mut [MoveEntry] {
		// SAFETY: as in `as_slice`
		unsafe {
			std::slice::from_raw_parts_mut(self.moves.as_mut_ptr() as *mut MoveEntry, self.len)
		}
	}

	pub const fn is_empty(&self) -> bool {
		self.len == 0
	}

	pub const fn len(&self) -> usize {
		self.len
	}

	pub const fn clear(&mut self) {
		self.len = 0
	}

	pub fn push(&mut self, mv: Move) {
		debug_assert!(self.len < MAX_MOVES, "Move list overflow");
		self.moves[self.len] = MaybeUninit::new(MoveEntry {
			mv,
			see_score: SEE::NONE,
			ordering_score: Score::ZERO,
		});
		self.len += 1;
	}

	pub fn pop(&mut self) -> Move {
		debug_assert!(self.len > 0);
		self.len -= 1;
		// SAFETY: it was below len
		unsafe { self.moves[self.len].assume_init_read().mv }
	}

	pub fn get(&self, idx: usize) -> MoveEntry {
		self.as_slice()[idx]
	}

	/// Swap remove
	pub fn remove(&mut self, idx: usize) -> Move {
		let move_entry = self.as_slice()[idx];
		self.len -= 1;
		self.moves[idx] = self.moves[self.len];
		move_entry.mv
	}

	pub fn place_first(&mut self, idx: usize) {
		debug_assert!(idx < self.len);
		if idx == 0 {
			return;
		}

		let s = self.as_mut_slice();
		let mv = s[idx];
		s.copy_within(0..idx, 1);
		s[0] = mv;
	}

	pub fn swap(&mut self, idx1: usize, idx2: usize) {
		self.as_mut_slice().swap(idx1, idx2);
	}

	/// Index of the first highest-scored entry in `start..end` (`start < end`). One pass with the best score kept
	/// in a register: no bounds check or reload per entry.
	#[inline]
	pub fn best_index(&self, start: usize, end: usize) -> usize {
		let entries = &self.as_slice()[start..end];
		let mut best = 0;
		let mut best_score = entries[0].ordering_score;
		for (i, e) in entries.iter().enumerate().skip(1) {
			if e.ordering_score > best_score {
				best = i;
				best_score = e.ordering_score;
			}
		}
		start + best
	}

	pub fn set_score(&mut self, idx: usize, score: i32) {
		self.as_mut_slice()[idx].ordering_score = score;
	}

	pub fn set_see(&mut self, idx: usize, see: i32) {
		debug_assert!(see.abs() < i16::MAX as i32);
		self.as_mut_slice()[idx].see_score = see as i16;
	}
}

impl std::ops::Index<usize> for MoveList {
	type Output = MoveEntry;
	fn index(&self, i: usize) -> &Self::Output {
		&self.as_slice()[i]
	}
}

impl<'a> IntoIterator for &'a MoveList {
	type Item = MoveEntry;
	type IntoIter = std::iter::Copied<std::slice::Iter<'a, MoveEntry>>;
	fn into_iter(self) -> Self::IntoIter {
		self.as_slice().iter().copied()
	}
}
