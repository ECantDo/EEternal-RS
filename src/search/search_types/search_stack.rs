use crate::types::MAX_PLY;
use std::ops::{Index, IndexMut};

/// Entries before ply 0, so looking back from near the root (e.g. `stack[ply - 4]` at ply 1) lands on
/// a default entry instead of going out of bounds. They are never written to, so they always hold
/// `T::default()`, which should read as "no data".
const PADDING: usize = 8;
const SIZE: usize = MAX_PLY + PADDING + 8;

/// Per-ply data for the current search path, indexed by `ply` (as `i32`), for any entry type.
pub struct SearchStack<T: Copy + Default> {
	data: [T; SIZE],
}

impl<T: Copy + Default> Default for SearchStack<T> {
	fn default() -> Self {
		Self {
			data: [T::default(); SIZE],
		}
	}
}

impl<T: Copy + Default> Index<i32> for SearchStack<T> {
	type Output = T;

	fn index(&self, ply: i32) -> &T {
		debug_assert!(ply + PADDING as i32 >= 0);
		&self.data[(ply + PADDING as i32) as usize]
	}
}

impl<T: Copy + Default> IndexMut<i32> for SearchStack<T> {
	fn index_mut(&mut self, ply: i32) -> &mut T {
		debug_assert!(ply + PADDING as i32 >= 0);
		&mut self.data[(ply + PADDING as i32) as usize]
	}
}
