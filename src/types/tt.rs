use crate::types::moves::Move;
use crate::types::score::Score;
use std::cell::UnsafeCell;
#[cfg(feature = "nightly")]
use std::hint::{Locality, prefetch_read};
use std::sync::atomic::{AtomicI16, AtomicU8, AtomicU64, Ordering};

const AGE_CYCLE: u8 = 1 << 5;
const AGE_MASK: u8 = AGE_CYCLE - 1;

const CLUSTER_SIZE: usize = 3;

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
#[repr(u8)]
pub enum Bound {
	None = 0, // Use as an `is_empty` check
	Exact = 1,
	Lower = 2, // fail-high: true score >= stored score
	Upper = 3, // fail-low:  true score <= stored score
}

#[derive(Copy, Clone)]
pub struct Flags {
	data: u8, // <is empty?>
}

impl Flags {
	pub const fn new(bound: Bound, tt_pv: bool, age: u8) -> Self {
		debug_assert!(age <= AGE_MASK);

		Self {
			data: (bound as u8) | ((tt_pv as u8) << 2) | (age << 3),
		}
	}

	pub const fn empty() -> Self {
		Self::new(Bound::None, false, 0)
	}

	pub const fn bound(self) -> Bound {
		match self.data & 0b11 {
			0 => Bound::None, // USE FOR checking if exists
			1 => Bound::Exact,
			2 => Bound::Lower,
			3 => Bound::Upper,
			_ => unreachable!(),
		}
	}

	pub const fn tt_pv(self) -> bool {
		(self.data & (1 << 2)) != 0
	}

	pub const fn age(self) -> u8 {
		self.data >> 3
	}
}

#[derive(Copy, Clone)]
#[repr(C)]
struct TTEntry {
	// 8 bytes -> 64 bits
	verify: u16,  // 2
	mv: Move,     // 2
	score: i16,   // 2
	depth: u8,    // 1
	flags: Flags, // 1
}

const _: () = assert!(std::mem::size_of::<TTEntry>() == 8);

impl TTEntry {
	pub fn new(
		verification: u16,
		mv: Move,
		score: i16,
		depth: u8,
		bound: Bound,
		age: u8,
		tt_pv: bool,
	) -> Self {
		Self {
			verify: verification,
			mv,
			score,
			depth,
			flags: Flags::new(bound, tt_pv, age),
		}
	}

	fn empty() -> Self {
		Self {
			verify: 0,
			mv: Move::NONE,
			score: 0,
			depth: 0,
			flags: Flags::empty(),
		}
	}

	// Struct <-> u64 is just a reinterpretation of the same 8 bytes — no
	// manual shifting, the fields are already laid out by `repr(C)`.
	fn to_bits(self) -> u64 {
		unsafe { std::mem::transmute(self) }
	}

	fn from_bits(bits: u64) -> Self {
		unsafe { std::mem::transmute(bits) }
	}
}

#[repr(align(32), C)]
struct TTCluster { // 30 bytes, padded to 32
	entries: [AtomicU64; CLUSTER_SIZE], // 8 bytes * 3 = 24
	evals: [AtomicI16; CLUSTER_SIZE], // 2 byts * 3 = 6
	// keys: u64,
}

impl TTCluster {
	fn empty() -> Self {
		let empty = TTEntry::empty().to_bits();
		Self {
			entries: [
				AtomicU64::new(empty),
				AtomicU64::new(empty),
				AtomicU64::new(empty),
			],
			evals: [AtomicI16::new(0), AtomicI16::new(0), AtomicI16::new(0)],
		}
	}

	fn load(&self, i: usize) -> TTEntry {
		TTEntry::from_bits(self.entries[i].load(Ordering::Relaxed))
	}

	fn store(&self, i: usize, entry: TTEntry, static_eval: i16) {
		self.entries[i].store(entry.to_bits(), Ordering::Relaxed);
		self.evals[i].store(static_eval, Ordering::Relaxed);
	}
}

const _: () = assert!(std::mem::size_of::<TTCluster>() == 32);

pub struct ProbeResult {
	pub score: Option<i32>, // a usable cutoff, as now
	pub best_move: Move,
	pub depth: i32,    // -1 if nothing found
	pub tt_score: i32, // from_tt_score(entry.score), Score::NONE if nothing found
	pub static_eval: i32,
	pub bound: Bound, // Bound::None if nothing found
	pub tt_pv: bool,  // Was this position a PV position at some point?
}

/// The clusters sit in an `UnsafeCell` so `resize` works through a shared reference (the UCI listener
/// thread keeps one), like Reckless's TT. Entries are atomics; only the Vec itself is unsynchronised.
pub struct TranspositionTable {
	clusters: UnsafeCell<Vec<TTCluster>>,
	age: AtomicU8,
}

// SAFETY: see `resize`, the only `&self` method that changes the Vec
unsafe impl Sync for TranspositionTable {}

impl TranspositionTable {
	pub fn new(size_mb: usize) -> Self {
		Self {
			clusters: UnsafeCell::new(Self::allocate(size_mb)),
			age: AtomicU8::new(0),
		}
	}

	fn allocate(size_mb: usize) -> Vec<TTCluster> {
		let cluster_bytes = size_of::<TTCluster>();
		let num_clusters = (size_mb * 1024 * 1024 / cluster_bytes).max(1);
		let mut clusters = Vec::with_capacity(num_clusters);
		crate::platform::advise_huge_pages(clusters.as_ptr(), num_clusters * cluster_bytes);
		clusters.resize_with(num_clusters, TTCluster::empty);
		clusters
	}

	fn clusters(&self) -> &Vec<TTCluster> {
		// SAFETY: nothing replaces the Vec while a reference from here is alive (see `resize`)
		unsafe { &*self.clusters.get() }
	}

	/// Must not run while anything searches with this table (the UCI main loop only calls it between searches)
	pub fn resize(&self, size_mb: usize) {
		let clusters = Self::allocate(size_mb);
		// SAFETY: no search is running, so nobody holds a reference into the old Vec
		unsafe { *self.clusters.get() = clusters };
		self.age.store(0, Ordering::Relaxed);
	}

	pub fn clear(&mut self) {
		self.clusters
			.get_mut()
			.iter_mut()
			.for_each(|c| *c = TTCluster::empty());
		self.age.store(0, Ordering::Relaxed);
	}

	pub fn new_search(&self) {
		let age = self.age.load(Ordering::Relaxed);
		self.age.store((age + 1) & AGE_MASK, Ordering::Relaxed);
	}

	fn index(&self, key: u64) -> usize {
		(((key as u128) * (self.clusters().len() as u128)) >> 64) as usize
	}

	fn verification_key(key: u64) -> u16 {
		key as u16
	}

	fn to_tt_score(score: i32, ply: i32) -> i32 {
		use crate::types::score::Score;
		// mates and tablebase wins/losses are distances from the root: stored as distances from this node
		if score >= Score::TB_WIN_IN_MAX {
			score + ply
		} else if score <= -Score::TB_WIN_IN_MAX {
			score - ply
		} else {
			score
		}
	}

	fn from_tt_score(score: i32, ply: i32) -> i32 {
		use crate::types::score::Score;
		if score >= Score::TB_WIN_IN_MAX {
			score - ply
		} else if score <= -Score::TB_WIN_IN_MAX {
			score + ply
		} else {
			score
		}
	}

	pub fn probe(&self, key: u64, depth: i32, alpha: i32, beta: i32, ply: i32) -> ProbeResult {
		// return         ProbeResult { score: None, best_move: Move::NONE, depth: -1 };
		let cluster = &self.clusters()[self.index(key)];
		let verify = Self::verification_key(key);

		for i in 0..CLUSTER_SIZE {
			let entry: TTEntry = cluster.load(i);
			if entry.flags.bound() == Bound::None || entry.verify != verify {
				continue;
			}

			let static_eval: i32 = cluster.evals[i].load(Ordering::Relaxed) as i32;

			// Found the entry for this position. Read everything it stores, up front:
			// the stored score (adjusted for mate distance from this ply), its bound, and its depth.
			let entry_depth = entry.depth as i32;
			let bound = entry.flags.bound();
			let tt_score = Self::from_tt_score(entry.score as i32, ply);

			// Can the caller return this score right now (a TT cutoff)? Two gates:
			//   1. the entry was searched at least as deep as we're about to search, and
			//   2. its bound proves the result for this window:
			//      Exact always; Upper ("at most tt_score") only if that's <= alpha;
			//      Lower ("at least tt_score") only if that's >= beta.
			let deep_enough = entry_depth >= depth;
			let bound_ok = match bound {
				Bound::Exact => true,
				Bound::Upper => tt_score <= alpha,
				Bound::Lower => tt_score >= beta,
				Bound::None => false,
			};
			let cutoff = deep_enough && bound_ok;

			return ProbeResult {
				// Only set when the search may return it immediately (same behavior as before)
				score: if cutoff { Some(tt_score) } else { None },
				best_move: entry.mv,
				depth: entry_depth,
				// Always set when an entry was found, whether it allows a cutoff or not:
				// singular extensions use these as a rough "how good was the TT move" estimate
				tt_score,
				static_eval,
				bound,
				tt_pv: entry.flags.tt_pv(),
			};
		}

		// Nothing stored for this position
		ProbeResult {
			score: None,
			best_move: Move::NONE,
			depth: -1,
			tt_score: Score::NONE,
			static_eval: Score::NONE,
			bound: Bound::None,
			tt_pv: false,
		}
	}

	pub fn store(
		&self,
		key: u64,
		mv: Move,
		depth: i32,
		score: i32,
		static_eval: i32,
		bound: Bound,
		ply: i32,
		is_on_pv: bool,
	) {
		let cluster = &self.clusters()[self.index(key)];
		let verify = Self::verification_key(key);
		let age = self.age.load(Ordering::Relaxed);
		let depth_u8 = depth.clamp(0, u8::MAX as i32) as u8;
		let stored_score =
			Self::to_tt_score(score, ply).clamp(i16::MIN as i32, i16::MAX as i32) as i16;

		let mut target: Option<usize> = None;
		for i in 0..CLUSTER_SIZE {
			let existing = cluster.load(i);
			if existing.flags.bound() == Bound::None {
				target = Some(i);
				break;
			}
			if existing.verify == verify {
				if existing.depth as i32 > depth && existing.flags.age() == age {
					return;
				}
				target = Some(i);
				break;
			}
		}

		let target = target.unwrap_or_else(|| {
			(0..CLUSTER_SIZE)
				.min_by_key(|&i| {
					let e = cluster.load(i);
					let staleness = age.wrapping_sub(e.flags.age()) as i32 & AGE_MASK as i32;
					e.depth as i32 - staleness * 4
				})
				.unwrap()
		});

		let existing = cluster.load(target);
		let mv = if mv == Move::NONE && existing.verify == verify {
			existing.mv
		} else {
			mv
		};

		cluster.store(
			target,
			TTEntry::new(verify, mv, stored_score, depth_u8, bound, age, is_on_pv),
			static_eval.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
		);
	}

	pub fn hashfull(&self) -> usize {
		let age = self.age.load(Ordering::Relaxed);
		let mut total = 0;
		let mut filled = 0;
		for cluster in self.clusters().iter().take(1000) {
			for i in 0..CLUSTER_SIZE {
				total += 1;
				let e = cluster.load(i);
				if e.flags.bound() != Bound::None && e.flags.age() == age {
					filled += 1;
				}
			}
		}
		if total == 0 { 0 } else { filled * 1000 / total }
	}

	#[cfg(feature = "prefetch")]
	pub fn prefetch(&self, key: u64) {
		let idx = self.index(key);

		#[cfg(feature = "nightly")]
		{
			use std::hint::{Locality, prefetch_read};
			prefetch_read(self.clusters().as_ptr().wrapping_add(idx), Locality::L1);
		}

		#[cfg(not(feature = "nightly"))]
		#[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
		unsafe {
			#[cfg(target_arch = "x86")]
			use std::arch::x86::{_MM_HINT_T0, _mm_prefetch};
			#[cfg(target_arch = "x86_64")]
			use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};

			_mm_prefetch(self.clusters().as_ptr().add(idx) as *const i8, _MM_HINT_T0);
		}
	}
}
