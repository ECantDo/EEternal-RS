// Architecture ported from Reckless: the accumulator lives on the search thread
// (as a `Network`), not on `Board`. `push`/`pop` just record *what* is about to
// change; the actual feature add/remove math only happens lazily inside
// `evaluate()`, which walks back to the last accurate ply on the stack and
// replays deltas forward. Internal search nodes that never call `evaluate()`
// (i.e. every non-leaf node) pay zero NNUE cost.
//
// Two nets, the Stockfish way: a big one and a small one, both baked into the
// binary, same topology apart from the hidden size:
//   (768x4hm -> H)x2, CReLU + pairwise -> (H -> 16 -> 32 -> 1)x8, SCReLU,
//   H = 1024 (big) or 512 (small)
// The big one is stronger per node; the small one is about 1.4x as fast, which
// should be the better trade without AVX2 (the scalar path), so that's the
// default there. UCI option `Net` (big | small) overrides it.
//
// Inputs: horizontally mirrored, with 4 king buckets, the same as bullet's
// `ChessBucketsMirrored::new(KING_BUCKETS_4)` (bullet/examples/eeternal_viri.rs).
// Each perspective whose king is on files e-h sees the board flipped
// left-to-right (`square ^ 7`), and picks one of 4 blocks of input weights from
// its own king's square (see `KING_BUCKET_LAYOUT`). A king move that crosses the
// d/e line or into another bucket changes every feature of its perspective, so
// that's the one "can't update, must refresh" case: `ensure_accurate` refreshes
// from the board instead of replaying.
//
// Output: each perspective's accumulator is clamped to 0..QA and its first half
// multiplied by its second half (pairwise), giving H/2 values per side, stm's
// first. Those H values feed one of 8 layer stacks (H -> 16 -> 32 -> 1), picked
// by piece count, `(pieces - 2) / 4`. Layer 1's 16 outputs reach layer 2 twice
// (dual activation): squared-clamped, then clamped, so layer 2 takes 32. Everything after the accumulator is ints:
// layer 1's inputs are bytes 0..127 (127 = 1.0) and its weights i8 x QL1, the
// hidden activations 0..ONE, and layer 2 and 3's weights i8 x QH. See
// `forward::output`.

use std::alloc::{Layout, alloc_zeroed, handle_alloc_error};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{
	board::Board,
	types::{
		MAX_PLY, UP_DIR,
		bitboard::Bitboard,
		color::Color,
		moves::Move,
		piece::{Piece, PieceType},
		square::Square,
	},
};

pub const INPUT_SIZE: usize = 768;
pub const KING_BUCKETS: usize = 4;
/// Rows of piece input weights (i16): one block of 768 per king bucket
pub const INPUT_ROWS: usize = INPUT_SIZE * KING_BUCKETS;

/// Threat inputs (Cargo feature `threats`, see `nnue_threats`): its 66,864 rows after the king buckets' 3072, i8 like
/// Stockfish's (half the bytes to stream per row; widened to i16 as they're added; the trainer clips them to 127), perspective relative and mirrored like the piece features, not king bucketed. They live in their own accumulator
/// (`StackEntry::threat`), updated from the parent ply's pair list, and are added to the piece accumulator before
/// the pairwise activation.
pub const THREAT_ROWS: usize = if cfg!(feature = "threats") {
	crate::nnue_threats::THREAT_FEATURES
} else {
	0
};
const THREATS: bool = THREAT_ROWS > 0;
/// Layer stacks, picked by piece count
pub const STACKS: usize = 8;
pub const L1: usize = 16;
pub const L2: usize = 32;
/// Layer 2's inputs: dual activation, each layer 1 output squared-clamped (SCReLU) and clamped (CReLU), in that order
pub const L2_IN: usize = 2 * L1;

pub const BIG_HIDDEN: usize = 1024;
pub const SMALL_HIDDEN: usize = 512;
pub const QA: i32 = 255; // pairwise: 255 * 255 >> 9 = 127, the top activation
/// Layer 1's weight scale (i8): its weights are small, so the trainer clips them to +-0.99, and 0.99 * 128 = 127
pub const QL1: i32 = 128;
/// Layer 1's sum for 1.0: inputs are 0..127, weights x QL1
const L1_ONE: i32 = 127 * QL1;
/// Layers 2 and 3's weight scale (i8): the trainer clips them to +-1.98, and 1.98 * 64 = 127
pub const QH: i32 = 64;
/// 1.0 for the hidden activations and for layer 2 and 3's sums and biases
const ONE: i32 = 127 * QH;
/// Output x SCALE = centipawns. Must match the trainer's SCALE (400, like master's nets)
pub const SCALE: i32 = 400;

// pairwise works on 32 values per side at a time, so each half must be a multiple of 32
const _: () = assert!(BIG_HIDDEN % 64 == 0 && SMALL_HIDDEN % 64 == 0);

/// King bucket by the king's square seen from its own side (black's is `sq ^ 56`), files mirrored to a-d (so g1
/// counts as b1). Rank 1 corner / center, rank 2, then everything further up. Must match the trainer's KING_BUCKETS_4.
#[rustfmt::skip]
const KING_BUCKET_LAYOUT: [usize; 32] = [
	0, 0, 1, 1, // rank 1: a/b (castled, mirrored g/h) | c/d (center, mirrored e/f)
	2, 2, 2, 2, // rank 2
	3, 3, 3, 3, // ranks 3-8
	3, 3, 3, 3,
	3, 3, 3, 3,
	3, 3, 3, 3,
	3, 3, 3, 3,
	3, 3, 3, 3,
];

// =====================================================================================================================
// Which net
// =====================================================================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NetSize {
	Big,
	Small,
}

impl NetSize {
	pub const fn name(self) -> &'static str {
		match self {
			NetSize::Big => "big",
			NetSize::Small => "small",
		}
	}

	pub fn parse(s: &str) -> Option<Self> {
		match s.to_ascii_lowercase().as_str() {
			"big" => Some(NetSize::Big),
			"small" => Some(NetSize::Small),
			_ => None,
		}
	}
}

/// The big net with SIMD (AVX2, wasm's simd128 or ARM's NEON), the small one on the scalar path (`target_feature` is a compile-time flag: the release
/// builds for x86-64-v2 have no AVX2, `target-cpu=native` builds on an AVX2 machine do)
pub const DEFAULT_NET: NetSize = if cfg!(any(
	target_feature = "avx2",
	target_feature = "simd128",
	all(target_arch = "aarch64", target_feature = "neon")
)) {
	NetSize::Big
} else {
	NetSize::Small
};

static USE_SMALL: AtomicBool = AtomicBool::new(matches!(DEFAULT_NET, NetSize::Small));

/// The net searches use from now on (`NNUE::reset` picks it up)
pub fn set_net(net: NetSize) {
	USE_SMALL.store(net == NetSize::Small, Ordering::Relaxed);
}

pub fn active_net() -> NetSize {
	if USE_SMALL.load(Ordering::Relaxed) {
		NetSize::Small
	} else {
		NetSize::Big
	}
}

// =====================================================================================================================
// Network parameters (weights/biases) - global, reference-counted, swappable at runtime
// =====================================================================================================================

/* `repr(C)` pins the field order/padding to match the raw file layout exactly
(piece input weights i16 x QA, threat input weights i8 x QA (none without
`threats`), input biases i16 x QA, then per stack: l1 weights i8 x QL1 and
biases i32 x L1_ONE, l2 and l3 weights i8 x QH and biases i32 x ONE, no gaps: every i8 block is a
multiple of 4 bytes, so the i32s after it need no padding) - required for the
straight byte copy in `params_from_bytes`. `align(64)` rounds the size up to a
multiple of 64, which bullet's padding of the saved file matches.

The file has each stack's l1 and l2 weights as [neuron][input]; `params_from_bytes`
rearranges both in place. l1 to [input / 4][neuron][4] (see `l1_stack`), the
layout the sparse layer 1 wants: the weights for 4 inputs and all 16 neurons are
64 bytes in a row. l2 to [input][neuron] (see `l2_stack`), so layer 2 adds each
input's 32 weights to the 32 sums at once. */
#[repr(C, align(64))]
pub struct NNUEParams<const H: usize> {
	input_weights: [[i16; H]; INPUT_ROWS],
	threat_weights: [[i8; H]; THREAT_ROWS],
	input_biases: [i16; H],

	l1_weights: [[[i8; H]; L1]; STACKS],
	l1_biases: [[i32; L1]; STACKS],

	l2_weights: [[[i8; L2_IN]; L2]; STACKS],
	l2_biases: [[i32; L2]; STACKS],

	l3_weights: [[i8; L2]; STACKS],
	l3_biases: [i32; STACKS],
}

impl<const H: usize> NNUEParams<H> {
	/// Stack `stack`'s l1 weights as one flat run of H * 16 bytes, grouped: the weight from input `i` to neuron `j`
	/// is at `(i / 4) * 64 + j * 4 + i % 4`.
	fn l1_stack(&self, stack: usize) -> &[i8] {
		self.l1_weights[stack].as_flattened()
	}

	/// Stack `stack`'s l2 weights as one flat run of 32 * 32 bytes, transposed: the weight from input `j` to neuron
	/// `k` is at `j * 32 + k`.
	fn l2_stack(&self, stack: usize) -> &[i8] {
		self.l2_weights[stack].as_flattened()
	}

	/// File order ([neuron][input]) to the orders `l1_stack` and `l2_stack` describe, once at load
	fn arrange_hidden_weights(&mut self) {
		for stack in &mut self.l1_weights {
			let file = *stack;
			let grouped = stack.as_flattened_mut();
			for (j, row) in file.iter().enumerate() {
				for (i, &w) in row.iter().enumerate() {
					grouped[(i / 4) * (L1 * 4) + j * 4 + i % 4] = w;
				}
			}
		}
		for stack in &mut self.l2_weights {
			let file = *stack;
			let transposed = stack.as_flattened_mut();
			for (k, row) in file.iter().enumerate() {
				for (j, &w) in row.iter().enumerate() {
					transposed[j * L2 + k] = w;
				}
			}
		}
	}
}

/// Place the trained networks at these paths (relative to this file); the
/// `embed-nnue` feature (on by default) bakes them into the binary.
/// EEternalRS_Datagen/net_check.sh finds them by the `-<hidden>x2` in the name.
///
/// Multilayer nets are rearranged at load, so each process copies them to the heap (unlike master's single-layer
/// nets, which are used straight from the binary).
#[cfg(feature = "embed-nnue")]
const BIG_BYTES: &[u8] = include_bytes!("nnue/768x4hm-1024x2-16-32-1-s8.bin");
#[cfg(feature = "embed-nnue")]
const SMALL_BYTES: &[u8] = include_bytes!("nnue/768x4hm-512x2-16-32-1-s8.bin");

static BIG_PARAMS: RwLock<Option<&'static NNUEParams<BIG_HIDDEN>>> = RwLock::new(None);
static SMALL_PARAMS: RwLock<Option<&'static NNUEParams<SMALL_HIDDEN>>> = RwLock::new(None);

/// Copies a raw network file straight into a fresh heap `NNUEParams` (the big
/// one is 6 MB, too big to build on the stack first). Never freed: a net loaded
/// with `EvalFile` lives as long as the process, like the embedded ones.
/// Little-endian, same as the old C++ `loadFromPtr`/`memcpy`.
fn params_from_bytes<const H: usize>(bytes: &[u8]) -> Result<&'static NNUEParams<H>, String> {
	let expected_len = size_of::<NNUEParams<H>>();
	if bytes.len() != expected_len {
		return Err(format!(
			"NNUE file wrong size: got {} bytes, expected exactly {expected_len}",
			bytes.len()
		));
	}

	// SAFETY: `NNUEParams` is `#[repr(C)]` and made up entirely of integer
	// arrays (no niches), so zeroed memory is a valid value and overwriting it
	// with exactly `size_of::<NNUEParams>()` bytes is well-defined.
	let mut params = unsafe {
		let layout = Layout::new::<NNUEParams<H>>();
		let ptr = alloc_zeroed(layout) as *mut NNUEParams<H>;
		if ptr.is_null() {
			handle_alloc_error(layout);
		}
		crate::platform::advise_huge_pages(ptr, expected_len);
		std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, expected_len);
		Box::from_raw(ptr)
	};
	params.arrange_hidden_weights();
	Ok(Box::leak(params))
}

/// Whether the net searches will use is loaded. Individual `NNUE` instances
/// snapshot the globals at construction/reset time (see `NNUE::new`), so this
/// is mainly useful for startup logging.
pub fn is_loaded() -> bool {
	match active_net() {
		NetSize::Big => BIG_PARAMS.read().unwrap().is_some(),
		NetSize::Small => SMALL_PARAMS.read().unwrap().is_some(),
	}
}

/// Mirrors `initNNUEEmbedded()` - loads both networks baked in at compile
/// time via the `embed-nnue` feature. Returns false (and loads nothing) if that
/// feature isn't enabled, same as "no embedded network found".
pub fn try_init_embedded() -> bool {
	#[cfg(feature = "embed-nnue")]
	{
		// Multilayer nets are rearranged at load (`arrange_hidden_weights`), so they're copied, not used in place
		load_unless_same(&BIG_PARAMS, &BIG_LOADED, BIG_BYTES).expect("embedded big net");
		load_unless_same(&SMALL_PARAMS, &SMALL_LOADED, SMALL_BYTES).expect("embedded small net");
		true
	}
	#[cfg(not(feature = "embed-nnue"))]
	{
		false
	}
}

/// Mirrors `initNNUE(filename)` - loads a network from disk at runtime, e.g.
/// via `setoption name EvalFile value <path>`. The file's size says whether
/// it's a big or a small net; it replaces that one, and searches switch to it.
/// Loads `bytes` into `slot`, unless the net there already has exactly these weights. Loaded nets are never freed,
/// and testers resend every option before each game (fastchess does): without this check each game kept another
/// copy of the same net, ~3 MB a game per engine (0505, 2026-12-06: 40 engines at ~700 MB each ran the box out
/// of memory).
fn load_unless_same<const H: usize>(
	slot: &RwLock<Option<&'static NNUEParams<H>>>,
	loaded: &RwLock<u64>,
	bytes: &[u8],
) -> Result<(), String> {
	// The params in memory are rearranged (`arrange_hidden_weights`), so compare the file bytes' hash instead
	let hash = {
		use std::hash::{Hash, Hasher};
		let mut h = std::collections::hash_map::DefaultHasher::new();
		bytes.hash(&mut h);
		h.finish()
	};
	if slot.read().unwrap().is_some() && *loaded.read().unwrap() == hash {
		return Ok(());
	}
	*slot.write().unwrap() = Some(params_from_bytes(bytes)?);
	*loaded.write().unwrap() = hash;
	Ok(())
}

/// Hash of the file bytes each slot's net was loaded from (see `load_unless_same`)
static BIG_LOADED: RwLock<u64> = RwLock::new(0);
static SMALL_LOADED: RwLock<u64> = RwLock::new(0);

pub fn init_from_file(path: &str) -> Result<NetSize, String> {
	let bytes =
		std::fs::read(path).map_err(|e| format!("Failed to open NNUE file '{path}': {e}"))?;
	let net = if bytes.len() == size_of::<NNUEParams<BIG_HIDDEN>>() {
		load_unless_same(&BIG_PARAMS, &BIG_LOADED, &bytes)?;
		NetSize::Big
	} else if bytes.len() == size_of::<NNUEParams<SMALL_HIDDEN>>() {
		load_unless_same(&SMALL_PARAMS, &SMALL_LOADED, &bytes)?;
		NetSize::Small
	} else {
		return Err(format!(
			"NNUE file '{path}' is {} bytes, expected {} (big) or {} (small)",
			bytes.len(),
			size_of::<NNUEParams<BIG_HIDDEN>>(),
			size_of::<NNUEParams<SMALL_HIDDEN>>()
		));
	};
	set_net(net);
	Ok(net)
}

// =====================================================================================================================
// Neuron permutation (offline, for the sparse layer 1)
// =====================================================================================================================

/// The UCI `permute <in.bin> <out.bin> <fens.txt>` command: reorders a net file's accumulator neurons so the rarely
/// active ones sit together, which makes layer 1's all-zero groups of 4 (the ones it skips) more common. Run it on a
/// trained net before embedding it; `fens.txt` is a sample of positions to count activity on, one FEN per line (from
/// bullet's `viri_sample_fens`). The eval doesn't change: that's checked before the file is written. Returns a summary.
pub fn permute_file(input: &str, output: &str, fens_path: &str) -> Result<String, String> {
	let bytes = std::fs::read(input).map_err(|e| format!("can't read '{input}': {e}"))?;
	let fens =
		std::fs::read_to_string(fens_path).map_err(|e| format!("can't read '{fens_path}': {e}"))?;
	let boards = fens
		.lines()
		.map(str::trim)
		.filter(|l| !l.is_empty())
		.map(|fen| Board::parse_fen_string(fen).map_err(|e| format!("bad FEN '{fen}': {e}")))
		.collect::<Result<Vec<_>, _>>()?;
	if boards.is_empty() {
		return Err(format!("no positions in '{fens_path}'"));
	}

	let (permuted, summary) = if bytes.len() == size_of::<NNUEParams<BIG_HIDDEN>>() {
		permute::<BIG_HIDDEN>(&bytes, &boards)?
	} else if bytes.len() == size_of::<NNUEParams<SMALL_HIDDEN>>() {
		permute::<SMALL_HIDDEN>(&bytes, &boards)?
	} else {
		return Err(format!(
			"'{input}' is {} bytes, not a big or small net",
			bytes.len()
		));
	};
	std::fs::write(output, permuted).map_err(|e| format!("can't write '{output}': {e}"))?;
	Ok(summary)
}

/// Neuron pair `i` (accumulator values `i` and `i + H/2`) gives a non-zero pairwise input
fn pair_active<const H: usize>(side: &[i16; H], i: usize) -> bool {
	let a = (side[i] as i32).clamp(0, QA);
	let b = (side[i + H / 2] as i32).clamp(0, QA);
	(a * b + 256) >> 9 > 0
}

/// Pairs sorted from most to least often active, applied to a copy of the file. Pair `i` is accumulator neurons `i` and
/// `i + H/2`, and also layer 1's inputs `i` (stm) and `H/2 + i` (the other side), so moving a pair moves an input
/// weight and bias column in each half and a layer 1 input in each half, all the same way.
fn permute<const H: usize>(bytes: &[u8], boards: &[Board]) -> Result<(Vec<u8>, String), String> {
	let params = params_from_bytes::<H>(bytes)?;
	let mut net = Network::new(Some(params));

	let mut counts = vec![0u64; H / 2];
	for board in boards {
		let acc = net.pairwise_input(board);
		for side in [&acc.white, &acc.black] {
			for (i, count) in counts.iter_mut().enumerate() {
				*count += pair_active(side, i) as u64;
			}
		}
	}
	let mut order: Vec<usize> = (0..H / 2).collect();
	order.sort_by_key(|&i| std::cmp::Reverse(counts[i]));

	// How many groups of 4 layer 1 has to run, before and after
	let (mut before, mut after) = (0u64, 0u64);
	for board in boards {
		let acc = net.pairwise_input(board);
		for side in [&acc.white, &acc.black] {
			for g in 0..H / 8 {
				before += (4 * g..4 * g + 4).any(|i| pair_active(side, i)) as u64;
				after += (4 * g..4 * g + 4).any(|i| pair_active(side, order[i])) as u64;
			}
		}
	}

	// New position n takes old position src(n), within each half
	let src = |n: usize| {
		if n < H / 2 {
			order[n]
		} else {
			H / 2 + order[n - H / 2]
		}
	};
	let mut out = bytes.to_vec();
	// the accumulator's columns: (where the block starts, its rows of H, bytes per weight)
	let blocks = [
		(
			std::mem::offset_of!(NNUEParams<H>, input_weights),
			INPUT_ROWS,
			2,
		),
		(
			std::mem::offset_of!(NNUEParams<H>, threat_weights),
			THREAT_ROWS,
			1,
		),
		(std::mem::offset_of!(NNUEParams<H>, input_biases), 1, 2),
	];
	for (offset, rows, size) in blocks {
		for row in 0..rows {
			let start = offset + row * H * size;
			for n in 0..H {
				let from = start + src(n) * size;
				out[start + n * size..start + (n + 1) * size]
					.copy_from_slice(&bytes[from..from + size]);
			}
		}
	}
	let l1_rows = std::mem::offset_of!(NNUEParams<H>, l1_weights);
	for row in 0..STACKS * L1 {
		let start = l1_rows + row * H;
		for n in 0..H {
			out[start + n] = bytes[start + src(n)];
		}
	}

	// The same net, so the same evals
	let mut permuted = Network::new(Some(params_from_bytes::<H>(&out)?));
	for (n, board) in boards.iter().enumerate() {
		net.reset(board);
		permuted.reset(board);
		if net.evaluate(board) != permuted.evaluate(board) {
			return Err(format!(
				"the permuted net evaluates position {} differently, nothing written",
				n + 1
			));
		}
	}

	let groups = (boards.len() * 2 * H / 8) as f64;
	let active = counts.iter().sum::<u64>() as f64 / (boards.len() * 2 * H / 2) as f64;
	Ok((
		out,
		format!(
			"{} positions: {:.1}% of layer 1's inputs non-zero; groups of 4 to run {:.1}% -> {:.1}%; evals unchanged",
			boards.len(),
			100.0 * active,
			100.0 * before as f64 / groups,
			100.0 * after as f64 / groups
		),
	))
}

// =====================================================================================================================
// Accumulator
// =====================================================================================================================

#[derive(Clone, Copy)]
#[repr(C, align(64))]
struct Accumulator<const H: usize> {
	white: [i16; H],
	black: [i16; H],
}

impl<const H: usize> Default for Accumulator<H> {
	fn default() -> Self {
		Self {
			white: [0; H],
			black: [0; H],
		}
	}
}

/// Piece(0..11 via color/piece_type) x 64 squares:
/// White{Pawn..King} = 0..5, Black{Pawn..King} = 6..11.
fn feature_index(piece: Piece, square: Square) -> usize {
	let piece_type_idx = piece.piece_type() as usize;
	let color_idx = piece.color() as usize;
	(color_idx * PieceType::NUM + piece_type_idx) * 64 + square as usize
}

/// How one perspective sees the board, from its own king's square: mirrored or
/// not, and which king bucket's block of input weights it uses.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct KingSlot {
	/// The king is on files e-h, so every square's file is flipped
	flip: bool,
	/// First input row of the king bucket's block, `768 * bucket`
	offset: usize,
}

fn king_slot(color: Color, king: Square) -> KingSlot {
	let own = match color {
		Color::White => king as usize,
		Color::Black => king as usize ^ 56,
	};
	let (rank, file) = (own / 8, own % 8);
	let flip = file >= 4;
	let file = if flip { 7 - file } else { file };
	KingSlot {
		flip,
		offset: INPUT_SIZE * KING_BUCKET_LAYOUT[rank * 4 + file],
	}
}

/// Each perspective's slot (indexed by colour) in `board`.
fn king_slots(board: &Board) -> [KingSlot; 2] {
	[
		king_slot(Color::White, board.king_square(Color::White)),
		king_slot(Color::Black, board.king_square(Color::Black)),
	]
}

/// Feature add/remove and the output dot-product, with AVX2 / AVX-512, wasm simd128 and ARM NEON
/// backends selected at compile time and a portable scalar fallback otherwise.
/// This is the same split Reckless uses (`mod forward { mod vectorized; mod scalar; }`).

///
/// AVX2 only activates if the crate is actually *compiled* with it enabled -
/// `cfg(target_feature = "avx2")` reflects compile flags, not the host CPU.
/// Build with `RUSTFLAGS="-C target-feature=+avx2"` (or `target-cpu=native`,
/// or a `.cargo/config.toml` `[build] rustflags`) to turn this on; otherwise
/// you silently get the scalar path even on an AVX2 machine.
mod forward {
	use super::{
		Accumulator, KingSlot, L1_ONE, L2, L2_IN, NNUEParams, ONE, QH, SCALE, feature_index,
	};
	use crate::types::{color::Color, piece::Piece, square::Square};

	/// The input row for white's perspective and for black's (colours swapped and
	/// the board flipped top-to-bottom), each flipped left-to-right when that
	/// perspective's king is on files e-h and offset to its king bucket's block.
	pub(super) fn indices(piece: Piece, square: Square, slots: [KingSlot; 2]) -> (usize, usize) {
		let white_sq = if slots[0].flip {
			square.flip_file()
		} else {
			square
		};
		let black_sq = if slots[1].flip {
			square.flip_rank().flip_file()
		} else {
			square.flip_rank()
		};
		let mirrored_piece = Piece::new(!piece.color(), piece.piece_type());
		(
			slots[0].offset + feature_index(piece, white_sq),
			slots[1].offset + feature_index(mirrored_piece, black_sq),
		)
	}

	/// One perspective's input row: the same as that half of `indices`.
	pub(super) fn index(persp: Color, piece: Piece, square: Square, slot: KingSlot) -> usize {
		let (piece, square) = match persp {
			Color::White => (piece, square),
			Color::Black => (
				Piece::new(!piece.color(), piece.piece_type()),
				square.flip_rank(),
			),
		};
		let square = if slot.flip {
			square.flip_file()
		} else {
			square
		};
		slot.offset + feature_index(piece, square)
	}

	// ---- one perspective, any number of rows in one pass (Finny refreshes, one-sided replays) ----

	/// `cache += added - removed`, and `out` gets the result too, in one pass over the half.
	pub fn refresh_rows<const H: usize>(
		cache: &mut [i16; H],
		out: &mut [i16; H],
		params: &NNUEParams<H>,
		add: &[usize],
		sub: &[usize],
	) {
		let (cache, out) = (cache.as_mut_ptr(), out.as_mut_ptr());
		// SAFETY: `cache` is read and written chunk by chunk, each chunk read before it's written; `out` is a
		// separate `&mut` borrow, so it can't overlap `cache`
		unsafe {
			#[cfg(target_feature = "avx512bw")]
			avx512::rows::<H>(cache, cache, out, params, add, sub);
			#[cfg(all(target_feature = "avx2", not(target_feature = "avx512bw")))]
			avx2::rows::<H>(cache, cache, out, params, add, sub);
			#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
			simd128::rows::<H>(cache, cache, out, params, add, sub);
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			neon::rows::<H>(cache, cache, out, params, add, sub);
			#[cfg(not(any(
				target_feature = "avx2",
				target_feature = "simd128",
				all(target_arch = "aarch64", target_feature = "neon")
			)))]
			scalar::rows::<H>(cache, cache, out, params, add, sub);
		}
	}

	/// `out = input + added - removed`, in one pass over the half.
	pub fn replay_rows<const H: usize>(
		input: &[i16; H],
		out: &mut [i16; H],
		params: &NNUEParams<H>,
		add: &[usize],
		sub: &[usize],
	) {
		let out = out.as_mut_ptr();
		// SAFETY: `input` is a shared borrow and `out` an exclusive one, so they don't overlap
		unsafe {
			#[cfg(target_feature = "avx512bw")]
			avx512::rows::<H>(input.as_ptr(), out, out, params, add, sub);
			#[cfg(all(target_feature = "avx2", not(target_feature = "avx512bw")))]
			avx2::rows::<H>(input.as_ptr(), out, out, params, add, sub);
			#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
			simd128::rows::<H>(input.as_ptr(), out, out, params, add, sub);
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			neon::rows::<H>(input.as_ptr(), out, out, params, add, sub);
			#[cfg(not(any(
				target_feature = "avx2",
				target_feature = "simd128",
				all(target_arch = "aarch64", target_feature = "neon")
			)))]
			scalar::rows::<H>(input.as_ptr(), out, out, params, add, sub);
		}
	}

	/// `out = input + added - removed` with threat rows (i8, widened to i16), in one pass over the half.
	pub fn replay_threat_rows<const H: usize>(
		input: &[i16; H],
		out: &mut [i16; H],
		params: &NNUEParams<H>,
		add: &[usize],
		sub: &[usize],
	) {
		let (input, out, w) = (input.as_ptr(), out.as_mut_ptr(), &params.threat_weights[..]);
		// SAFETY: `input` is a shared borrow and `out` an exclusive one, so they don't overlap
		unsafe {
			#[cfg(target_feature = "avx512bw")]
			avx512::threat_rows::<H>(input, out, w, add, sub);
			#[cfg(all(target_feature = "avx2", not(target_feature = "avx512bw")))]
			avx2::threat_rows::<H>(input, out, w, add, sub);
			#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
			simd128::threat_rows::<H>(input, out, w, add, sub);
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			neon::threat_rows::<H>(input, out, w, add, sub);
			#[cfg(not(any(
				target_feature = "avx2",
				target_feature = "simd128",
				all(target_arch = "aarch64", target_feature = "neon")
			)))]
			scalar::threat_rows::<H>(input, out, w, add, sub);
		}
	}

	// ---- fused updates: `out = input + added - removed`, in one pass over the accumulator ----

	/// Quiet moves and quiet promotions: one feature added, one removed
	pub fn add_sub<const H: usize>(
		out: &mut Accumulator<H>,
		input: &Accumulator<H>,
		params: &NNUEParams<H>,
		add: (Piece, Square),
		sub: (Piece, Square),
		slots: [KingSlot; 2],
	) {
		let add = indices(add.0, add.1, slots);
		let sub = indices(sub.0, sub.1, slots);

		#[cfg(target_feature = "avx512bw")]
		unsafe {
			avx512::add_sub(out, input, params, add, sub);
		}
		#[cfg(all(target_feature = "avx2", not(target_feature = "avx512bw")))]
		unsafe {
			avx2::add_sub(out, input, params, add, sub);
		}
		#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
		simd128::add_sub(out, input, params, add, sub);
		#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
		neon::add_sub(out, input, params, add, sub);
		#[cfg(not(any(
			target_feature = "avx2",
			target_feature = "simd128",
			all(target_arch = "aarch64", target_feature = "neon")
		)))]
		scalar::add_sub(out, input, params, add, sub);
	}

	/// Captures, en passant and capture-promotions: one added, two removed
	pub fn add_sub2<const H: usize>(
		out: &mut Accumulator<H>,
		input: &Accumulator<H>,
		params: &NNUEParams<H>,
		add: (Piece, Square),
		sub1: (Piece, Square),
		sub2: (Piece, Square),
		slots: [KingSlot; 2],
	) {
		let add = indices(add.0, add.1, slots);
		let sub1 = indices(sub1.0, sub1.1, slots);
		let sub2 = indices(sub2.0, sub2.1, slots);

		#[cfg(target_feature = "avx512bw")]
		unsafe {
			avx512::add_sub2(out, input, params, add, sub1, sub2);
		}
		#[cfg(all(target_feature = "avx2", not(target_feature = "avx512bw")))]
		unsafe {
			avx2::add_sub2(out, input, params, add, sub1, sub2);
		}
		#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
		simd128::add_sub2(out, input, params, add, sub1, sub2);
		#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
		neon::add_sub2(out, input, params, add, sub1, sub2);
		#[cfg(not(any(
			target_feature = "avx2",
			target_feature = "simd128",
			all(target_arch = "aarch64", target_feature = "neon")
		)))]
		scalar::add_sub2(out, input, params, add, sub1, sub2);
	}

	/// Castling: king and rook both move, two added, two removed
	pub fn add2_sub2<const H: usize>(
		out: &mut Accumulator<H>,
		input: &Accumulator<H>,
		params: &NNUEParams<H>,
		add1: (Piece, Square),
		add2: (Piece, Square),
		sub1: (Piece, Square),
		sub2: (Piece, Square),
		slots: [KingSlot; 2],
	) {
		let add1 = indices(add1.0, add1.1, slots);
		let add2 = indices(add2.0, add2.1, slots);
		let sub1 = indices(sub1.0, sub1.1, slots);
		let sub2 = indices(sub2.0, sub2.1, slots);

		#[cfg(target_feature = "avx512bw")]
		unsafe {
			avx512::add2_sub2(out, input, params, add1, add2, sub1, sub2);
		}
		#[cfg(all(target_feature = "avx2", not(target_feature = "avx512bw")))]
		unsafe {
			avx2::add2_sub2(out, input, params, add1, add2, sub1, sub2);
		}
		#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
		simd128::add2_sub2(out, input, params, add1, add2, sub1, sub2);
		#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
		neon::add2_sub2(out, input, params, add1, add2, sub1, sub2);
		#[cfg(not(any(
			target_feature = "avx2",
			target_feature = "simd128",
			all(target_arch = "aarch64", target_feature = "neon")
		)))]
		scalar::add2_sub2(out, input, params, add1, add2, sub1, sub2);
	}

	/// The eval for `stm` in centipawns: CReLU + pairwise on both halves, then layer stack `stack`. AVX2 and the
	/// scalar path each do pairwise and layer 1 their own way, with the same integer maths, so they agree exactly.
	pub fn output<const H: usize>(
		acc: &Accumulator<H>,
		stm: Color,
		params: &NNUEParams<H>,
		stack: usize,
	) -> i32 {
		output_with(acc, None, stm, params, stack)
	}

	/// `output` of `acc + threat` (i16 lanes, wrapping), the sum made as pairwise reads them instead of copied first
	pub fn output_with<const H: usize>(
		acc: &Accumulator<H>,
		threat: Option<&Accumulator<H>>,
		stm: Color,
		params: &NNUEParams<H>,
		stack: usize,
	) -> i32 {
		let (us, them) = match stm {
			Color::White => (&acc.white, &acc.black),
			Color::Black => (&acc.black, &acc.white),
		};
		let threat_sides = threat.map(|t| match stm {
			Color::White => (&t.white, &t.black),
			Color::Black => (&t.black, &t.white),
		});

		// 0..127 each: x[i] = (clamp(side[i]) * clamp(side[i + H/2]) + 256) >> 9 (rounded), stm's H/2 first
		// Not zeroed first: the pairwise calls below write every byte before anything reads it
		#[cfg(any(
			target_feature = "avx2",
			all(target_arch = "aarch64", target_feature = "neon")
		))]
		let mut x_buf = std::mem::MaybeUninit::<[u8; H]>::uninit();
		// SAFETY: only written to until both halves are full (see above)
		#[cfg(any(
			target_feature = "avx2",
			all(target_arch = "aarch64", target_feature = "neon")
		))]
		let x: &mut [u8; H] = unsafe { &mut *x_buf.as_mut_ptr() };
		#[cfg(not(any(
			target_feature = "avx2",
			all(target_arch = "aarch64", target_feature = "neon")
		)))]
		let x = &mut [0u8; H];
		let (x_us, x_them) = x.split_at_mut(H / 2);

		#[cfg(target_feature = "avx2")]
		let l1 = unsafe {
			match threat_sides {
				Some((t_us, t_them)) => {
					avx2::pairwise_sum(us, t_us, x_us);
					avx2::pairwise_sum(them, t_them, x_them);
				}
				None => {
					avx2::pairwise(us, x_us);
					avx2::pairwise(them, x_them);
				}
			}
			avx2::layer1(x, params.l1_stack(stack), &params.l1_biases[stack])
		};
		#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
		let l1 = unsafe {
			match threat_sides {
				Some((t_us, t_them)) => {
					neon::pairwise_sum(us, t_us, x_us);
					neon::pairwise_sum(them, t_them, x_them);
				}
				None => {
					neon::pairwise(us, x_us);
					neon::pairwise(them, x_them);
				}
			}
			neon::layer1(x, params.l1_stack(stack), &params.l1_biases[stack])
		};
		#[cfg(not(any(
			target_feature = "avx2",
			all(target_arch = "aarch64", target_feature = "neon")
		)))]
		let l1 = {
			match threat_sides {
				Some((t_us, t_them)) => {
					let mut a = *us;
					let mut b = *them;
					for (o, &v) in a.iter_mut().zip(t_us.iter()) {
						*o = o.wrapping_add(v);
					}
					for (o, &v) in b.iter_mut().zip(t_them.iter()) {
						*o = o.wrapping_add(v);
					}
					scalar::pairwise(&a, x_us);
					scalar::pairwise(&b, x_them);
				}
				None => {
					scalar::pairwise(us, x_us);
					scalar::pairwise(them, x_them);
				}
			}
			scalar::layer1(&x, params.l1_stack(stack), &params.l1_biases[stack])
		};

		// Layers 2 and 3 are small (16 x 32 and 32 x 1), plain ints on both paths. Their inputs keep more precision
		// than layer 1's bytes: activations in units of ONE (0..8128), so a weighted sum is in units of ONE * QH
		// and dividing by QH brings it back to ONE, where the biases are.
		// Written as whole-array steps so they vectorize: layer 2 adds each input times its 32 weights to all 32
		// sums (the weights are stored input-major for this, see `NNUEParams::l2_stack`).
		// Dual activation: SCReLU of each layer 1 output, then its CReLU (in units of ONE: L1_ONE is 2 * ONE)
		let mut h1 = [0i32; L2_IN];
		for (j, &sum) in l1.iter().enumerate() {
			h1[j] = screlu(sum, L1_ONE);
			h1[L2_IN / 2 + j] = sum.clamp(0, L1_ONE) / (L1_ONE / ONE);
		}
		let mut sums = [0i32; L2];
		for (&h, weights) in h1.iter().zip(params.l2_stack(stack).chunks_exact(L2)) {
			for (sum, &w) in sums.iter_mut().zip(weights) {
				*sum += h * w as i32;
			}
		}
		let mut h2 = [0i32; L2];
		for ((h, &sum), &bias) in h2.iter_mut().zip(&sums).zip(&params.l2_biases[stack]) {
			*h = screlu(bias + sum / QH, ONE);
		}

		let sum: i32 = h2
			.iter()
			.zip(&params.l3_weights[stack])
			.map(|(&h, &w)| h * w as i32)
			.sum();
		(params.l3_biases[stack] + sum / QH) * SCALE / ONE
	}

	/// SCReLU on a layer sum in units of `one` (L1_ONE or ONE): clamp to 0..1 and square, in units of ONE (0..8128)
	fn screlu(sum: i32, one: i32) -> i32 {
		let c = sum.clamp(0, one);
		c * c / (one * one / ONE) // L1_ONE: 16256² / 32512 = 8128, still well inside an i32
	}

	// ---- scalar fallback: portable, relies on LLVM auto-vectorization ----
	// Multilayer: wasm uses this module's pairwise + layer 1 (its row updates come from the simd128 module)
	#[cfg(not(any(
		target_feature = "avx2",
		all(target_arch = "aarch64", target_feature = "neon")
	)))]
	#[cfg_attr(target_feature = "simd128", allow(dead_code))]
	mod scalar {
		use super::{Accumulator, NNUEParams};
		use crate::nnue::{L1, QA};

		/// `out1[i] = out2[i] = input[i] + sum(added rows) - sum(removed rows)`; `input` may be `out1` (in place).
		pub unsafe fn rows<const H: usize>(
			input: *const i16,
			out1: *mut i16,
			out2: *mut i16,
			params: &NNUEParams<H>,
			add: &[usize],
			sub: &[usize],
		) {
			let w = &params.input_weights;
			for i in 0..H {
				let mut v = unsafe { *input.add(i) };
				for &a in add {
					v = v.wrapping_add(w[a][i]);
				}
				for &s in sub {
					v = v.wrapping_sub(w[s][i]);
				}
				unsafe {
					*out1.add(i) = v;
					*out2.add(i) = v;
				}
			}
		}

		/// `out = input + sum(added rows) - sum(removed rows)`, i8 rows
		pub unsafe fn threat_rows<const H: usize>(
			input: *const i16,
			out: *mut i16,
			w: &[[i8; H]],
			add: &[usize],
			sub: &[usize],
		) {
			for i in 0..H {
				let mut v = unsafe { *input.add(i) };
				for &a in add {
					v = v.wrapping_add(w[a][i] as i16);
				}
				for &s in sub {
					v = v.wrapping_sub(w[s][i] as i16);
				}
				unsafe { *out.add(i) = v };
			}
		}

		// Fused updates. Wrapping math like the SIMD versions: an intermediate sum may overflow i16,
		// the final value is still right.
		pub fn add_sub<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub: (usize, usize),
		) {
			let w = &params.input_weights;
			for i in 0..H {
				out.white[i] = input.white[i]
					.wrapping_add(w[add.0][i])
					.wrapping_sub(w[sub.0][i]);
			}
			for i in 0..H {
				out.black[i] = input.black[i]
					.wrapping_add(w[add.1][i])
					.wrapping_sub(w[sub.1][i]);
			}
		}

		pub fn add_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			for i in 0..H {
				out.white[i] = input.white[i]
					.wrapping_add(w[add.0][i])
					.wrapping_sub(w[sub1.0][i])
					.wrapping_sub(w[sub2.0][i]);
			}
			for i in 0..H {
				out.black[i] = input.black[i]
					.wrapping_add(w[add.1][i])
					.wrapping_sub(w[sub1.1][i])
					.wrapping_sub(w[sub2.1][i]);
			}
		}

		pub fn add2_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add1: (usize, usize),
			add2: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			for i in 0..H {
				out.white[i] = input.white[i]
					.wrapping_add(w[add1.0][i])
					.wrapping_add(w[add2.0][i])
					.wrapping_sub(w[sub1.0][i])
					.wrapping_sub(w[sub2.0][i]);
			}
			for i in 0..H {
				out.black[i] = input.black[i]
					.wrapping_add(w[add1.1][i])
					.wrapping_add(w[add2.1][i])
					.wrapping_sub(w[sub1.1][i])
					.wrapping_sub(w[sub2.1][i]);
			}
		}

		/// `out[i] = (clamp(side[i]) * clamp(side[i + H/2]) + 256) >> 9` for i < H/2: 0..127, rounded
		pub fn pairwise<const H: usize>(side: &[i16; H], out: &mut [u8]) {
			for i in 0..H / 2 {
				let a = (side[i] as i32).clamp(0, QA);
				let b = (side[i + H / 2] as i32).clamp(0, QA);
				out[i] = ((a * b + 256) >> 9) as u8;
			}
		}

		/// Layer 1's sums for one stack (biases + weights . x), skipping each group of 4 inputs that's all 0. The
		/// weights are grouped (see `NNUEParams::l1_stack`): 64 bytes per group, neuron j's 4 at j * 4.
		pub fn layer1<const H: usize>(
			x: &[u8; H],
			weights: &[i8],
			biases: &[i32; L1],
		) -> [i32; L1] {
			let mut sums = *biases;
			for (xs, ws) in x.chunks_exact(4).zip(weights.chunks_exact(L1 * 4)) {
				if xs == [0; 4] {
					continue;
				}
				for (j, sum) in sums.iter_mut().enumerate() {
					for k in 0..4 {
						*sum += xs[k] as i32 * ws[j * 4 + k] as i32;
					}
				}
			}
			sums
		}
	}

	// ---- wasm SIMD backend: the AVX2 one at half the width (8 lanes); `i32x4_dot_i16x8` is `madd` ----
	#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
	mod simd128 {
		use super::{Accumulator, NNUEParams};
		use std::arch::wasm32::*;

		unsafe fn load(src: *const i16) -> v128 {
			unsafe { v128_load(src as *const v128) }
		}

		unsafe fn store(dst: *mut i16, v: v128) {
			unsafe { v128_store(dst as *mut v128, v) }
		}

		/// `out1 = out2 = input + sum(added rows) - sum(removed rows)`, 8 lanes at a time; `input` may be `out1`
		pub unsafe fn rows<const H: usize>(
			input: *const i16,
			out1: *mut i16,
			out2: *mut i16,
			params: &NNUEParams<H>,
			add: &[usize],
			sub: &[usize],
		) {
			let w = &params.input_weights;
			unsafe {
				for i in (0..H).step_by(8) {
					let mut v = load(input.add(i));
					for &a in add {
						v = i16x8_add(v, load(w[a].as_ptr().add(i)));
					}
					for &s in sub {
						v = i16x8_sub(v, load(w[s].as_ptr().add(i)));
					}
					store(out1.add(i), v);
					store(out2.add(i), v);
				}
			}
		}

		/// `out = input + sum(added rows) - sum(removed rows)`, i8 rows widened to i16, 8 lanes at a time
		pub unsafe fn threat_rows<const H: usize>(
			input: *const i16,
			out: *mut i16,
			w: &[[i8; H]],
			add: &[usize],
			sub: &[usize],
		) {
			unsafe {
				for i in (0..H).step_by(8) {
					let mut v = load(input.add(i));
					for &a in add {
						v = i16x8_add(v, i16x8_load_extend_i8x8(w[a].as_ptr().add(i)));
					}
					for &s in sub {
						v = i16x8_sub(v, i16x8_load_extend_i8x8(w[s].as_ptr().add(i)));
					}
					store(out.add(i), v);
				}
			}
		}

		fn add_sub_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub: &[i16; H],
		) {
			for i in (0..H).step_by(8) {
				unsafe {
					let acc = load(input.as_ptr().add(i));
					let add = load(w_add.as_ptr().add(i));
					let sub = load(w_sub.as_ptr().add(i));
					store(out.as_mut_ptr().add(i), i16x8_sub(i16x8_add(acc, add), sub));
				}
			}
		}

		fn add_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			for i in (0..H).step_by(8) {
				unsafe {
					let acc = load(input.as_ptr().add(i));
					let add = load(w_add.as_ptr().add(i));
					let sub1 = load(w_sub1.as_ptr().add(i));
					let sub2 = load(w_sub2.as_ptr().add(i));
					let res = i16x8_sub(i16x8_add(acc, add), i16x8_add(sub1, sub2));
					store(out.as_mut_ptr().add(i), res);
				}
			}
		}

		fn add2_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add1: &[i16; H],
			w_add2: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			for i in (0..H).step_by(8) {
				unsafe {
					let acc = load(input.as_ptr().add(i));
					let add1 = load(w_add1.as_ptr().add(i));
					let add2 = load(w_add2.as_ptr().add(i));
					let sub1 = load(w_sub1.as_ptr().add(i));
					let sub2 = load(w_sub2.as_ptr().add(i));
					let res =
						i16x8_sub(i16x8_add(acc, i16x8_add(add1, add2)), i16x8_add(sub1, sub2));
					store(out.as_mut_ptr().add(i), res);
				}
			}
		}

		// Fused wrappers: each feature is (white index, black index), see `forward::indices`
		pub fn add_sub<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub: (usize, usize),
		) {
			let w = &params.input_weights;
			add_sub_half(&mut out.white, &input.white, &w[add.0], &w[sub.0]);
			add_sub_half(&mut out.black, &input.black, &w[add.1], &w[sub.1]);
		}

		pub fn add_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			add_sub2_half(
				&mut out.white,
				&input.white,
				&w[add.0],
				&w[sub1.0],
				&w[sub2.0],
			);
			add_sub2_half(
				&mut out.black,
				&input.black,
				&w[add.1],
				&w[sub1.1],
				&w[sub2.1],
			);
		}

		pub fn add2_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add1: (usize, usize),
			add2: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			add2_sub2_half(
				&mut out.white,
				&input.white,
				&w[add1.0],
				&w[add2.0],
				&w[sub1.0],
				&w[sub2.0],
			);
			add2_sub2_half(
				&mut out.black,
				&input.black,
				&w[add1.1],
				&w[add2.1],
				&w[sub1.1],
				&w[sub2.1],
			);
		}
	}

	// ---- ARM NEON backend (aarch64, where NEON is always on): simd128's row updates at the same width
	#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
	mod neon {
		use super::{Accumulator, NNUEParams};
		use crate::nnue::{L1, QA};
		use std::arch::aarch64::*;

		#[inline(always)]
		unsafe fn load(src: *const i16) -> int16x8_t {
			unsafe { vld1q_s16(src) }
		}

		#[inline(always)]
		unsafe fn store(dst: *mut i16, v: int16x8_t) {
			unsafe { vst1q_s16(dst, v) }
		}

		#[inline(always)]
		unsafe fn load_i8(src: *const i8) -> int16x8_t {
			unsafe { vmovl_s8(vld1_s8(src)) }
		}

		pub unsafe fn rows<const H: usize>(
			input: *const i16,
			out1: *mut i16,
			out2: *mut i16,
			params: &NNUEParams<H>,
			add: &[usize],
			sub: &[usize],
		) {
			let w = &params.input_weights;
			unsafe {
				for i in (0..H).step_by(8) {
					let mut v = load(input.add(i));
					for &a in add {
						v = vaddq_s16(v, load(w[a].as_ptr().add(i)));
					}
					for &s in sub {
						v = vsubq_s16(v, load(w[s].as_ptr().add(i)));
					}
					store(out1.add(i), v);
					store(out2.add(i), v);
				}
			}
		}

		pub unsafe fn threat_rows<const H: usize>(
			input: *const i16,
			out: *mut i16,
			w: &[[i8; H]],
			add: &[usize],
			sub: &[usize],
		) {
			unsafe {
				for i in (0..H).step_by(8) {
					let mut v = load(input.add(i));
					for &a in add {
						v = vaddq_s16(v, load_i8(w[a].as_ptr().add(i)));
					}
					for &s in sub {
						v = vsubq_s16(v, load_i8(w[s].as_ptr().add(i)));
					}
					store(out.add(i), v);
				}
			}
		}

		fn add_sub_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub: &[i16; H],
		) {
			for i in (0..H).step_by(8) {
				unsafe {
					let acc = load(input.as_ptr().add(i));
					let add = load(w_add.as_ptr().add(i));
					let sub = load(w_sub.as_ptr().add(i));
					store(out.as_mut_ptr().add(i), vsubq_s16(vaddq_s16(acc, add), sub));
				}
			}
		}

		fn add_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			for i in (0..H).step_by(8) {
				unsafe {
					let acc = load(input.as_ptr().add(i));
					let add = load(w_add.as_ptr().add(i));
					let sub1 = load(w_sub1.as_ptr().add(i));
					let sub2 = load(w_sub2.as_ptr().add(i));
					let res = vsubq_s16(vaddq_s16(acc, add), vaddq_s16(sub1, sub2));
					store(out.as_mut_ptr().add(i), res);
				}
			}
		}

		fn add2_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add1: &[i16; H],
			w_add2: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			for i in (0..H).step_by(8) {
				unsafe {
					let acc = load(input.as_ptr().add(i));
					let add1 = load(w_add1.as_ptr().add(i));
					let add2 = load(w_add2.as_ptr().add(i));
					let sub1 = load(w_sub1.as_ptr().add(i));
					let sub2 = load(w_sub2.as_ptr().add(i));
					let res =
						vsubq_s16(vaddq_s16(acc, vaddq_s16(add1, add2)), vaddq_s16(sub1, sub2));
					store(out.as_mut_ptr().add(i), res);
				}
			}
		}

		// Fused wrappers: each feature is (white index, black index), see `forward::indices`
		pub fn add_sub<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub: (usize, usize),
		) {
			let w = &params.input_weights;
			add_sub_half(&mut out.white, &input.white, &w[add.0], &w[sub.0]);
			add_sub_half(&mut out.black, &input.black, &w[add.1], &w[sub.1]);
		}

		pub fn add_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			add_sub2_half(
				&mut out.white,
				&input.white,
				&w[add.0],
				&w[sub1.0],
				&w[sub2.0],
			);
			add_sub2_half(
				&mut out.black,
				&input.black,
				&w[add.1],
				&w[sub1.1],
				&w[sub2.1],
			);
		}

		pub fn add2_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add1: (usize, usize),
			add2: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			add2_sub2_half(
				&mut out.white,
				&input.white,
				&w[add1.0],
				&w[add2.0],
				&w[sub1.0],
				&w[sub2.0],
			);
			add2_sub2_half(
				&mut out.black,
				&input.black,
				&w[add1.1],
				&w[add2.1],
				&w[sub1.1],
				&w[sub2.1],
			);
		}

		#[inline(always)]
		unsafe fn pair8(a: int16x8_t, b: int16x8_t) -> uint8x8_t {
			unsafe {
				let zero = vdupq_n_s16(0);
				let qa = vdupq_n_s16(QA as i16);
				let a = vreinterpretq_u16_s16(vminq_s16(vmaxq_s16(a, zero), qa));
				let b = vreinterpretq_u16_s16(vminq_s16(vmaxq_s16(b, zero), qa));
				vmovn_u16(vrshrq_n_u16::<9>(vmulq_u16(a, b)))
			}
		}

		pub unsafe fn pairwise<const H: usize>(side: &[i16; H], out: &mut [u8]) {
			debug_assert_eq!(out.len(), H / 2);
			let s = side.as_ptr();
			unsafe {
				for i in (0..H / 2).step_by(8) {
					vst1_u8(
						out.as_mut_ptr().add(i),
						pair8(load(s.add(i)), load(s.add(i + H / 2))),
					);
				}
			}
		}

		pub unsafe fn pairwise_sum<const H: usize>(
			side: &[i16; H],
			extra: &[i16; H],
			out: &mut [u8],
		) {
			debug_assert_eq!(out.len(), H / 2);
			let (s, e) = (side.as_ptr(), extra.as_ptr());
			unsafe {
				for i in (0..H / 2).step_by(8) {
					let a = vaddq_s16(load(s.add(i)), load(e.add(i)));
					let b = vaddq_s16(load(s.add(i + H / 2)), load(e.add(i + H / 2)));
					vst1_u8(out.as_mut_ptr().add(i), pair8(a, b));
				}
			}
		}

		#[inline(always)]
		unsafe fn dot4(acc: int32x4_t, x: int8x16_t, w: int8x16_t) -> int32x4_t {
			#[cfg(target_feature = "dotprod")]
			unsafe {
				vdotq_s32(acc, w, x)
			}
			#[cfg(not(target_feature = "dotprod"))]
			unsafe {
				// products fit i16 (127 * 128), and so does a pair of them; widen on the last add
				let lo = vmull_s8(vget_low_s8(w), vget_low_s8(x));
				let hi = vmull_high_s8(w, x);
				vaddq_s32(acc, vpaddlq_s16(vpaddq_s16(lo, hi)))
			}
		}

		pub unsafe fn layer1<const H: usize>(
			x: &[u8; H],
			weights: &[i8],
			biases: &[i32; L1],
		) -> [i32; L1] {
			const { assert!(L1 == 16) };
			debug_assert_eq!(weights.len(), H * L1);
			unsafe {
				let b = biases.as_ptr();
				let mut acc = [
					vld1q_s32(b),
					vld1q_s32(b.add(4)),
					vld1q_s32(b.add(8)),
					vld1q_s32(b.add(12)),
				];
				let w = weights.as_ptr();
				for g in 0..H / 4 {
					let group =
						u32::from_ne_bytes([x[4 * g], x[4 * g + 1], x[4 * g + 2], x[4 * g + 3]]);
					if group == 0 {
						continue;
					}
					let xs = vreinterpretq_s8_u32(vdupq_n_u32(group));
					let wg = w.add(g * L1 * 4);
					for (c, a) in acc.iter_mut().enumerate() {
						*a = dot4(*a, xs, vld1q_s8(wg.add(16 * c)));
					}
				}
				let mut sums = [0i32; L1];
				let o = sums.as_mut_ptr();
				for (c, a) in acc.iter().enumerate() {
					vst1q_s32(o.add(4 * c), *a);
				}
				sums
			}
		}
	}

	// ---- AVX2 backend: direct port of the original evaluateNNUE/addWeightsSIMD/
	// subWeightsSIMD intrinsics. Uses unaligned loads/stores (loadu/storeu) so it
	// doesn't depend on the accumulator/weight arrays having any particular
	// alignment - a few cycles slower per load than aligned intrinsics on paper,
	// but a non-issue on any CPU that actually has AVX2 (Sandy Bridge or newer).
	// Multilayer: pairwise + layer 1 live here, so AVX-512 builds use this module too (only its row updates are
	// replaced by the AVX-512 ones there)
	#[cfg(target_feature = "avx2")]
	#[cfg_attr(target_feature = "avx512bw", allow(dead_code))]
	mod avx2 {
		use super::{Accumulator, NNUEParams};
		use crate::nnue::{BIG_HIDDEN, L1, QA};
		use std::arch::x86_64::*;

		/// `out1 = out2 = input + sum(added rows) - sum(removed rows)`, 16 lanes at a time: each chunk is loaded once,
		/// gets every row, and is stored once. `input` may be `out1` (in place: each chunk is read before it's written).
		#[target_feature(enable = "avx2")]
		pub unsafe fn rows<const H: usize>(
			input: *const i16,
			out1: *mut i16,
			out2: *mut i16,
			params: &NNUEParams<H>,
			add: &[usize],
			sub: &[usize],
		) {
			let w = &params.input_weights;
			unsafe {
				for i in (0..H).step_by(16) {
					let mut v = _mm256_loadu_si256(input.add(i) as *const __m256i);
					for &a in add {
						v = _mm256_add_epi16(
							v,
							_mm256_loadu_si256(w[a].as_ptr().add(i) as *const __m256i),
						);
					}
					for &s in sub {
						v = _mm256_sub_epi16(
							v,
							_mm256_loadu_si256(w[s].as_ptr().add(i) as *const __m256i),
						);
					}
					_mm256_storeu_si256(out1.add(i) as *mut __m256i, v);
					_mm256_storeu_si256(out2.add(i) as *mut __m256i, v);
				}
			}
		}

		/// `out = input + sum(added rows) - sum(removed rows)`, i8 rows widened to i16.
		/// 128 lanes (8 registers) at a time, like Reckless: the 8 adds of a row are independent of each other (one
		/// register made every add wait on the one before), and an added and a removed row go in together. i16
		/// adds wrap, so the order doesn't change the result.
		#[target_feature(enable = "avx2")]
		pub unsafe fn threat_rows<const H: usize>(
			input: *const i16,
			out: *mut i16,
			w: &[[i8; H]],
			add: &[usize],
			sub: &[usize],
		) {
			const REGS: usize = 8;
			const LANES: usize = 16;
			const { assert!(H % (REGS * LANES) == 0) };
			unsafe {
				let row = |r: *const i8, k: usize| {
					_mm256_cvtepi8_epi16(_mm_loadu_si128(r.add(k * LANES) as *const __m128i))
				};
				let pairs = add.len().min(sub.len());
				for base in (0..H).step_by(REGS * LANES) {
					let mut v = [_mm256_setzero_si256(); REGS];
					for (k, r) in v.iter_mut().enumerate() {
						*r = _mm256_loadu_si256(input.add(base + k * LANES) as *const __m256i);
					}
					for j in 0..pairs {
						let (a, s) = (w[add[j]].as_ptr().add(base), w[sub[j]].as_ptr().add(base));
						for (k, r) in v.iter_mut().enumerate() {
							*r = _mm256_add_epi16(*r, _mm256_sub_epi16(row(a, k), row(s, k)));
						}
					}
					for &x in &add[pairs..] {
						let a = w[x].as_ptr().add(base);
						for (k, r) in v.iter_mut().enumerate() {
							*r = _mm256_add_epi16(*r, row(a, k));
						}
					}
					for &x in &sub[pairs..] {
						let s = w[x].as_ptr().add(base);
						for (k, r) in v.iter_mut().enumerate() {
							*r = _mm256_sub_epi16(*r, row(s, k));
						}
					}
					for (k, r) in v.iter().enumerate() {
						_mm256_storeu_si256(out.add(base + k * LANES) as *mut __m256i, *r);
					}
				}
			}
		}

		#[target_feature(enable = "avx2")]
		unsafe fn add_sub_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub: &[i16; H],
		) {
			unsafe {
				for i in (0..H).step_by(16) {
					// Load in each of the values
					let acc = _mm256_loadu_si256(input.as_ptr().add(i) as *const __m256i);
					let add = _mm256_loadu_si256(w_add.as_ptr().add(i) as *const __m256i);
					let sub = _mm256_loadu_si256(w_sub.as_ptr().add(i) as *const __m256i);

					// Do math
					let res = _mm256_sub_epi16(_mm256_add_epi16(acc, add), sub);

					// Store it into the new acc (since it's in a stack)
					_mm256_storeu_si256(out.as_mut_ptr().add(i) as *mut __m256i, res);
				}
			}
		}

		#[target_feature(enable = "avx2")]
		unsafe fn add_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			unsafe {
				for i in (0..H).step_by(16) {
					// Load in each of the values
					let acc = _mm256_loadu_si256(input.as_ptr().add(i) as *const __m256i);
					let add = _mm256_loadu_si256(w_add.as_ptr().add(i) as *const __m256i);
					let sub1 = _mm256_loadu_si256(w_sub1.as_ptr().add(i) as *const __m256i);
					let sub2 = _mm256_loadu_si256(w_sub2.as_ptr().add(i) as *const __m256i);

					// Do math
					let res =
						_mm256_sub_epi16(_mm256_add_epi16(acc, add), _mm256_add_epi16(sub1, sub2));

					// Store it into the new acc (since it's in a stack)
					_mm256_storeu_si256(out.as_mut_ptr().add(i) as *mut __m256i, res);
				}
			}
		}
		#[target_feature(enable = "avx2")]
		unsafe fn add2_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add1: &[i16; H],
			w_add2: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			unsafe {
				for i in (0..H).step_by(16) {
					// Load in each of the values
					let acc = _mm256_loadu_si256(input.as_ptr().add(i) as *const __m256i);
					let add1 = _mm256_loadu_si256(w_add1.as_ptr().add(i) as *const __m256i);
					let add2 = _mm256_loadu_si256(w_add2.as_ptr().add(i) as *const __m256i);
					let sub1 = _mm256_loadu_si256(w_sub1.as_ptr().add(i) as *const __m256i);
					let sub2 = _mm256_loadu_si256(w_sub2.as_ptr().add(i) as *const __m256i);

					// Do math
					let res = _mm256_sub_epi16(
						_mm256_add_epi16(acc, _mm256_add_epi16(add1, add2)),
						_mm256_add_epi16(sub1, sub2),
					);

					// Store it into the new acc (since it's in a stack)
					_mm256_storeu_si256(out.as_mut_ptr().add(i) as *mut __m256i, res);
				}
			}
		}

		// Fused wrappers: each feature is (white index, black index), see `forward::indices`
		pub unsafe fn add_sub<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub: (usize, usize),
		) {
			let w = &params.input_weights;
			unsafe {
				add_sub_half(&mut out.white, &input.white, &w[add.0], &w[sub.0]);
				add_sub_half(&mut out.black, &input.black, &w[add.1], &w[sub.1]);
			}
		}

		pub unsafe fn add_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			unsafe {
				add_sub2_half(
					&mut out.white,
					&input.white,
					&w[add.0],
					&w[sub1.0],
					&w[sub2.0],
				);
				add_sub2_half(
					&mut out.black,
					&input.black,
					&w[add.1],
					&w[sub1.1],
					&w[sub2.1],
				);
			}
		}

		pub unsafe fn add2_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add1: (usize, usize),
			add2: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			unsafe {
				add2_sub2_half(
					&mut out.white,
					&input.white,
					&w[add1.0],
					&w[add2.0],
					&w[sub1.0],
					&w[sub2.0],
				);
				add2_sub2_half(
					&mut out.black,
					&input.black,
					&w[add1.1],
					&w[add2.1],
					&w[sub1.1],
					&w[sub2.1],
				);
			}
		}

		/// 16 accumulator values clamped to 0..QA
		#[target_feature(enable = "avx2")]
		unsafe fn crelu(p: *const i16) -> __m256i {
			let v = unsafe { _mm256_loadu_si256(p as *const __m256i) };
			_mm256_min_epi16(
				_mm256_max_epi16(v, _mm256_setzero_si256()),
				_mm256_set1_epi16(QA as i16),
			)
		}

		/// `pairwise` of `side + extra` (wrapping i16 adds, as the summed accumulator would have had)
		#[target_feature(enable = "avx2")]
		pub unsafe fn pairwise_sum<const H: usize>(
			side: &[i16; H],
			extra: &[i16; H],
			out: &mut [u8],
		) {
			debug_assert_eq!(out.len(), H / 2);
			let (s, e) = (side.as_ptr(), extra.as_ptr());
			let ld = |i: usize| unsafe {
				_mm256_add_epi16(
					_mm256_loadu_si256(s.add(i) as *const __m256i),
					_mm256_loadu_si256(e.add(i) as *const __m256i),
				)
			};
			let zero = _mm256_setzero_si256();
			let qa = _mm256_set1_epi16(QA as i16);
			unsafe {
				for i in (0..H / 2).step_by(32) {
					let p0 = _mm256_mulhrs_epi16(
						_mm256_slli_epi16::<6>(_mm256_min_epi16(_mm256_max_epi16(ld(i), zero), qa)),
						_mm256_min_epi16(ld(i + H / 2), qa),
					);
					let p1 = _mm256_mulhrs_epi16(
						_mm256_slli_epi16::<6>(_mm256_min_epi16(
							_mm256_max_epi16(ld(i + 16), zero),
							qa,
						)),
						_mm256_min_epi16(ld(i + 16 + H / 2), qa),
					);
					let packed =
						_mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_packus_epi16(p0, p1));
					_mm256_storeu_si256(out.as_mut_ptr().add(i) as *mut __m256i, packed);
				}
			}
		}

		/// 16 accumulator values capped at QA but not at 0: pairwise's second factor. If it's negative the product is
		/// too (the first factor is >= 0), and packus turns that into 0, the same as clamping it first.
		#[target_feature(enable = "avx2")]
		unsafe fn cap(p: *const i16) -> __m256i {
			let v = unsafe { _mm256_loadu_si256(p as *const __m256i) };
			_mm256_min_epi16(v, _mm256_set1_epi16(QA as i16))
		}

		/// `out[i] = (clamp(side[i]) * clamp(side[i + H/2]) + 256) >> 9` for i < H/2, 32 at a time. mulhrs is
		/// `(x * y + 2^14) >> 15`, so with `x = a << 6` (<= 16320, fits an i16) it's exactly that rounded `a * b >> 9`.
		#[target_feature(enable = "avx2")]
		pub unsafe fn pairwise<const H: usize>(side: &[i16; H], out: &mut [u8]) {
			debug_assert_eq!(out.len(), H / 2);
			let s = side.as_ptr();
			unsafe {
				for i in (0..H / 2).step_by(32) {
					let p0 = _mm256_mulhrs_epi16(
						_mm256_slli_epi16::<6>(crelu(s.add(i))),
						cap(s.add(i + H / 2)),
					);
					let p1 = _mm256_mulhrs_epi16(
						_mm256_slli_epi16::<6>(crelu(s.add(i + 16))),
						cap(s.add(i + 16 + H / 2)),
					);
					// packus works per 128-bit lane (p0 0-7, p1 0-7, p0 8-15, p1 8-15); the permute puts them in order
					let packed =
						_mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_packus_epi16(p0, p1));
					_mm256_storeu_si256(out.as_mut_ptr().add(i) as *mut __m256i, packed);
				}
			}
		}

		/// `acc + ` each i32 lane's 4 u8 x i8 products summed. With VNNI (AVX-VNNI, or AVX-512 VNNI) that's one
		/// dpbusd; without it, maddubs (adjacent pairs added to i16: x <= 127 so a pair is at most 2 * 127 * 127, no
		/// saturation) then madd with 1s to add those pairs. The same result either way.
		#[inline(always)]
		unsafe fn dot4(acc: __m256i, x: __m256i, w: __m256i) -> __m256i {
			#[cfg(target_feature = "avxvnni")]
			unsafe {
				_mm256_dpbusd_avx_epi32(acc, x, w)
			}
			#[cfg(all(
				not(target_feature = "avxvnni"),
				target_feature = "avx512vnni",
				target_feature = "avx512vl"
			))]
			unsafe {
				_mm256_dpbusd_epi32(acc, x, w)
			}
			#[cfg(not(any(
				target_feature = "avxvnni",
				all(target_feature = "avx512vnni", target_feature = "avx512vl")
			)))]
			unsafe {
				_mm256_add_epi32(
					acc,
					_mm256_madd_epi16(_mm256_maddubs_epi16(x, w), _mm256_set1_epi16(1)),
				)
			}
		}

		/// For each 8-bit mask, the positions of its set bits (the rest 0): one 16-byte store writes a whole
		/// 8-group chunk's non-zero indices, however many there are
		static NNZ: [[u16; 8]; 256] = {
			let mut t = [[0u16; 8]; 256];
			let mut m = 0;
			while m < 256 {
				let (mut n, mut b) = (0, 0);
				while b < 8 {
					if m & (1 << b) != 0 {
						t[m][n] = b as u16;
						n += 1;
					}
					b += 1;
				}
				m += 1;
			}
			t
		};

		/// Layer 1's sums for one stack (biases + weights . x), over only the groups of 4 inputs that aren't all 0;
		/// after pairwise, most are. Each group's 4 bytes go to every lane and meet the 64 bytes of weights for
		/// those 4 inputs and all 16 neurons (see `NNUEParams::l1_stack`), and `dot4` leaves each neuron's 4
		/// products summed in its own i32 lane.
		#[target_feature(enable = "avx2")]
		pub unsafe fn layer1<const H: usize>(
			x: &[u8; H],
			weights: &[i8],
			biases: &[i32; L1],
		) -> [i32; L1] {
			const { assert!(H <= BIG_HIDDEN) };
			debug_assert_eq!(weights.len(), H * L1);
			let zero = _mm256_setzero_si256();
			let mut sums = *biases;
			unsafe {
				// The non-zero groups: 8 per 32 bytes. Read as an i32 a group is > 0 exactly when it isn't all 0,
				// since each byte is <= 127.
				// (8 spare: a chunk's store always writes 8 indices, only `popcount` of them count)
				// Not zeroed: only the first `count` are read, and those have all been written
				let mut groups = [std::mem::MaybeUninit::<u16>::uninit(); BIG_HIDDEN / 4 + 8];
				let mut count = 0;
				for c in (0..H).step_by(32) {
					let v = _mm256_loadu_si256(x.as_ptr().add(c) as *const __m256i);
					let mask = _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpgt_epi32(v, zero)))
						as usize;
					let idx = _mm_add_epi16(
						_mm_loadu_si128(NNZ.get_unchecked(mask).as_ptr() as *const __m128i),
						_mm_set1_epi16((c / 4) as i16),
					);
					_mm_storeu_si128(
						(groups.as_mut_ptr() as *mut u16).add(count) as *mut __m128i,
						idx,
					);
					count += mask.count_ones() as usize;
				}

				let x32 = x.as_ptr() as *const i32;
				// Two sums per register, for every other group: a VNNI dot product takes ~5 cycles, and with one sum
				// each would wait for the one before (four sums weren't faster)
				let mut lo = _mm256_loadu_si256(sums.as_ptr() as *const __m256i); // neurons 0-7
				let mut hi = _mm256_loadu_si256(sums.as_ptr().add(8) as *const __m256i); // 8-15
				let (mut lo2, mut hi2) = (zero, zero);
				let group = |g: u16| {
					let g = g as usize;
					let w = weights.as_ptr().add(g * L1 * 4);
					(
						_mm256_set1_epi32(x32.add(g).read_unaligned()),
						_mm256_loadu_si256(w as *const __m256i),
						_mm256_loadu_si256(w.add(32) as *const __m256i),
					)
				};
				let groups = std::slice::from_raw_parts(groups.as_ptr() as *const u16, count);
				let mut pairs = groups.chunks_exact(2);
				for pair in &mut pairs {
					let (xg, w0, w1) = group(pair[0]);
					lo = dot4(lo, xg, w0);
					hi = dot4(hi, xg, w1);
					let (xg, w0, w1) = group(pair[1]);
					lo2 = dot4(lo2, xg, w0);
					hi2 = dot4(hi2, xg, w1);
				}
				if let &[g] = pairs.remainder() {
					let (xg, w0, w1) = group(g);
					lo = dot4(lo, xg, w0);
					hi = dot4(hi, xg, w1);
				}
				lo = _mm256_add_epi32(lo, lo2);
				hi = _mm256_add_epi32(hi, hi2);
				_mm256_storeu_si256(sums.as_mut_ptr() as *mut __m256i, lo);
				_mm256_storeu_si256(sums.as_mut_ptr().add(8) as *mut __m256i, hi);
			}
			sums
		}
	}

	// ---- AVX-512: the AVX2 kernels above at twice the width, 32 i16 lanes per instruction ----
	// Needs AVX-512BW for the 16-bit lane ops (F alone only has 32/64-bit ones); it replaces the AVX2 module on any
	// build with it (target-cpu=x86-64-v4 / native, or the per-CPU contributor builds). Same integer math in the same
	// order per lane, so the results are bit-identical to AVX2 and scalar: the bench node count doesn't change.
	#[cfg(target_feature = "avx512bw")]
	mod avx512 {
		use super::{Accumulator, NNUEParams};
		use std::arch::x86_64::*;

		const LANES: usize = 32;

		#[inline(always)]
		unsafe fn load(src: *const i16) -> __m512i {
			unsafe { _mm512_loadu_si512(src as *const _) }
		}

		#[inline(always)]
		unsafe fn store(dst: *mut i16, v: __m512i) {
			unsafe { _mm512_storeu_si512(dst as *mut _, v) }
		}

		/// `out1 = out2 = input + sum(added rows) - sum(removed rows)`, 32 lanes at a time: each chunk is loaded once,
		/// gets every row, and is stored once. `input` may be `out1` (in place: each chunk is read before it's written).
		#[target_feature(enable = "avx512bw")]
		pub unsafe fn rows<const H: usize>(
			input: *const i16,
			out1: *mut i16,
			out2: *mut i16,
			params: &NNUEParams<H>,
			add: &[usize],
			sub: &[usize],
		) {
			const { assert!(H % LANES == 0) };
			let w = &params.input_weights;
			unsafe {
				for i in (0..H).step_by(LANES) {
					let mut v = load(input.add(i));
					for &a in add {
						v = _mm512_add_epi16(v, load(w[a].as_ptr().add(i)));
					}
					for &s in sub {
						v = _mm512_sub_epi16(v, load(w[s].as_ptr().add(i)));
					}
					store(out1.add(i), v);
					store(out2.add(i), v);
				}
			}
		}

		/// `out = input + sum(added rows) - sum(removed rows)`, i8 rows widened to i16.
		/// 256 lanes (8 registers) at a time, as in the AVX2 version: independent adds instead of one chain, and an
		/// added and a removed row go in together (i16 adds wrap, so the order doesn't change the result).
		#[target_feature(enable = "avx512bw")]
		pub unsafe fn threat_rows<const H: usize>(
			input: *const i16,
			out: *mut i16,
			w: &[[i8; H]],
			add: &[usize],
			sub: &[usize],
		) {
			const REGS: usize = 8;
			const { assert!(H % (REGS * LANES) == 0) };
			unsafe {
				let row = |r: *const i8, k: usize| {
					_mm512_cvtepi8_epi16(_mm256_loadu_si256(r.add(k * LANES) as *const __m256i))
				};
				let pairs = add.len().min(sub.len());
				for base in (0..H).step_by(REGS * LANES) {
					let mut v = [_mm512_setzero_si512(); REGS];
					for (k, r) in v.iter_mut().enumerate() {
						*r = load(input.add(base + k * LANES));
					}
					for j in 0..pairs {
						let (a, s) = (w[add[j]].as_ptr().add(base), w[sub[j]].as_ptr().add(base));
						for (k, r) in v.iter_mut().enumerate() {
							*r = _mm512_add_epi16(*r, _mm512_sub_epi16(row(a, k), row(s, k)));
						}
					}
					for &x in &add[pairs..] {
						let a = w[x].as_ptr().add(base);
						for (k, r) in v.iter_mut().enumerate() {
							*r = _mm512_add_epi16(*r, row(a, k));
						}
					}
					for &x in &sub[pairs..] {
						let s = w[x].as_ptr().add(base);
						for (k, r) in v.iter_mut().enumerate() {
							*r = _mm512_sub_epi16(*r, row(s, k));
						}
					}
					for (k, r) in v.iter().enumerate() {
						store(out.add(base + k * LANES), *r);
					}
				}
			}
		}

		#[target_feature(enable = "avx512bw")]
		unsafe fn add_sub_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub: &[i16; H],
		) {
			const { assert!(H % LANES == 0) };
			unsafe {
				for i in (0..H).step_by(LANES) {
					let acc = load(input.as_ptr().add(i));
					let add = load(w_add.as_ptr().add(i));
					let sub = load(w_sub.as_ptr().add(i));
					let res = _mm512_sub_epi16(_mm512_add_epi16(acc, add), sub);
					store(out.as_mut_ptr().add(i), res);
				}
			}
		}

		#[target_feature(enable = "avx512bw")]
		unsafe fn add_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			const { assert!(H % LANES == 0) };
			unsafe {
				for i in (0..H).step_by(LANES) {
					let acc = load(input.as_ptr().add(i));
					let add = load(w_add.as_ptr().add(i));
					let sub1 = load(w_sub1.as_ptr().add(i));
					let sub2 = load(w_sub2.as_ptr().add(i));
					let res =
						_mm512_sub_epi16(_mm512_add_epi16(acc, add), _mm512_add_epi16(sub1, sub2));
					store(out.as_mut_ptr().add(i), res);
				}
			}
		}

		#[target_feature(enable = "avx512bw")]
		unsafe fn add2_sub2_half<const H: usize>(
			out: &mut [i16; H],
			input: &[i16; H],
			w_add1: &[i16; H],
			w_add2: &[i16; H],
			w_sub1: &[i16; H],
			w_sub2: &[i16; H],
		) {
			const { assert!(H % LANES == 0) };
			unsafe {
				for i in (0..H).step_by(LANES) {
					let acc = load(input.as_ptr().add(i));
					let add1 = load(w_add1.as_ptr().add(i));
					let add2 = load(w_add2.as_ptr().add(i));
					let sub1 = load(w_sub1.as_ptr().add(i));
					let sub2 = load(w_sub2.as_ptr().add(i));
					let res = _mm512_sub_epi16(
						_mm512_add_epi16(acc, _mm512_add_epi16(add1, add2)),
						_mm512_add_epi16(sub1, sub2),
					);
					store(out.as_mut_ptr().add(i), res);
				}
			}
		}

		// Fused wrappers: each feature is (white index, black index), see `forward::indices`
		pub unsafe fn add_sub<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub: (usize, usize),
		) {
			let w = &params.input_weights;
			unsafe {
				add_sub_half(&mut out.white, &input.white, &w[add.0], &w[sub.0]);
				add_sub_half(&mut out.black, &input.black, &w[add.1], &w[sub.1]);
			}
		}

		pub unsafe fn add_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			unsafe {
				add_sub2_half(
					&mut out.white,
					&input.white,
					&w[add.0],
					&w[sub1.0],
					&w[sub2.0],
				);
				add_sub2_half(
					&mut out.black,
					&input.black,
					&w[add.1],
					&w[sub1.1],
					&w[sub2.1],
				);
			}
		}

		pub unsafe fn add2_sub2<const H: usize>(
			out: &mut Accumulator<H>,
			input: &Accumulator<H>,
			params: &NNUEParams<H>,
			add1: (usize, usize),
			add2: (usize, usize),
			sub1: (usize, usize),
			sub2: (usize, usize),
		) {
			let w = &params.input_weights;
			unsafe {
				add2_sub2_half(
					&mut out.white,
					&input.white,
					&w[add1.0],
					&w[add2.0],
					&w[sub1.0],
					&w[sub2.0],
				);
				add2_sub2_half(
					&mut out.black,
					&input.black,
					&w[add1.1],
					&w[add2.1],
					&w[sub1.1],
					&w[sub2.1],
				);
			}
		}
	}
}

// =====================================================================================================================
// Lazy per-ply stack
// =====================================================================================================================

/// Everything needed to replay one ply's worth of feature changes without
/// looking at the board: which move was played, what piece made it, and what
/// (if anything) it captured - captured purely from move state, mirroring
/// exactly what `Board::make_move` itself branches on.
#[derive(Clone, Copy, Default)]
struct MoveDelta {
	mv: Move,
	piece: Piece,
	captured: Piece,
	/// A castle's rook (from, to): in Chess960 where it starts comes from the board
	rook: (Square, Square),
}

impl MoveDelta {
	/// `mv` about to be played on `board` (the position before it)
	fn new(mv: Move, board: &Board) -> Self {
		let piece = board.get_piece_on_square(mv.from());
		if mv.is_castling() {
			let rook = board.castling_rook_squares(piece.color(), mv.flag());
			// `to` can be the castling rook's square in Chess960: nothing's captured
			Self {
				mv,
				piece,
				captured: Piece::None,
				rook,
			}
		} else {
			Self {
				mv,
				piece,
				captured: board.get_piece_on_square(mv.to()),
				rook: (Square::None, Square::None),
			}
		}
	}

	/// A king moving across the d/e line (mirroring) or into another king
	/// bucket changes every feature of its perspective.
	fn needs_refresh(self) -> bool {
		self.piece.piece_type() == PieceType::King
			&& king_slot(self.piece.color(), self.mv.from())
				!= king_slot(self.piece.color(), self.mv.to())
	}

	/// The (piece, square) features this move adds and removes, the same cases as `apply_delta`:
	/// `(added, n_added, removed, n_removed)`.
	fn changes(self) -> ([(Piece, Square); 2], usize, [(Piece, Square); 2], usize) {
		let (mv, piece) = (self.mv, self.piece);
		let (from, to, stm) = (mv.from(), mv.to(), piece.color());
		if mv.is_castling() {
			let (rook_from, rook_to) = self.rook;
			let rook = Piece::new(stm, PieceType::Rook);
			(
				[(piece, to), (rook, rook_to)],
				2,
				[(piece, from), (rook, rook_from)],
				2,
			)
		} else if mv.is_en_passant() {
			let captured_pawn = Piece::new(!stm, PieceType::Pawn);
			(
				[(piece, to); 2],
				1,
				[(piece, from), (captured_pawn, to.shift(-UP_DIR[stm]))],
				2,
			)
		} else {
			let final_piece = if mv.is_promotion() {
				Piece::new(stm, mv.promotion_piece_type())
			} else {
				piece
			};
			if mv.is_capture() {
				(
					[(final_piece, to); 2],
					1,
					[(piece, from), (self.captured, to)],
					2,
				)
			} else {
				([(final_piece, to); 2], 1, [(piece, from); 2], 1)
			}
		}
	}
}

/// King slots per perspective: 4 buckets x mirrored or not
const SLOTS: usize = KING_BUCKETS * 2;

fn slot_index(slot: KingSlot) -> usize {
	(slot.offset / INPUT_SIZE) * 2 + slot.flip as usize
}

/// One perspective's accumulator half for one king slot, and the pieces it was built from.
#[derive(Clone, Copy)]
struct FinnyEntry<const H: usize> {
	acc: [i16; H],
	pieces: [[Bitboard; PieceType::NUM]; 2],
}

/// Finny table: for each perspective and king slot, the last accumulator half built in that slot. A refresh (a king
/// crossed into another slot) starts from it and only adds/removes the pieces that differ from then, usually a
/// handful, instead of every piece on the board from the biases.
struct FinnyTable<const H: usize> {
	/// `[perspective * SLOTS + slot]`
	entries: Box<[FinnyEntry<H>]>,
	/// The weights the entries were built from; different weights (a new EvalFile) start the table over
	params: Option<&'static NNUEParams<H>>,
}

impl<const H: usize> FinnyTable<H> {
	fn new() -> Self {
		let empty = FinnyEntry {
			acc: [0; H],
			pieces: [[Bitboard::default(); PieceType::NUM]; 2],
		};
		Self {
			entries: vec![empty; 2 * SLOTS].into_boxed_slice(),
			params: None,
		}
	}

	/// Every entry back to "no pieces": just the biases. The first refresh in a slot then adds every piece.
	fn clear(&mut self, params: &'static NNUEParams<H>) {
		for e in self.entries.iter_mut() {
			e.acc = params.input_biases;
			e.pieces = [[Bitboard::default(); PieceType::NUM]; 2];
		}
		self.params = Some(params);
	}

	/// `persp`'s accumulator half for `board`, with its king in `slot`, into `out`.
	fn refresh(
		&mut self,
		params: &'static NNUEParams<H>,
		board: &Board,
		persp: Color,
		slot: KingSlot,
		out: &mut [i16; H],
	) {
		if !self.params.is_some_and(|p| std::ptr::eq(p, params)) {
			self.clear(params);
		}
		let e = &mut self.entries[persp as usize * SLOTS + slot_index(slot)];
		// At most 32 of each: the first refresh in a slot adds every piece
		let (mut add, mut sub) = ([0usize; 32], [0usize; 32]);
		let (mut n_add, mut n_sub) = (0, 0);
		for color in [Color::White, Color::Black] {
			for pt in PieceType::ALL {
				let now = board.colored_pieces(color, pt);
				let was = e.pieces[color as usize][pt as usize];
				if now == was {
					continue;
				}
				let piece = Piece::new(color, pt);
				for square in now & !was {
					add[n_add] = forward::index(persp, piece, square, slot);
					n_add += 1;
				}
				for square in was & !now {
					sub[n_sub] = forward::index(persp, piece, square, slot);
					n_sub += 1;
				}
				e.pieces[color as usize][pt as usize] = now;
			}
		}
		forward::refresh_rows(&mut e.acc, out, params, &add[..n_add], &sub[..n_sub]);
	}
}

#[derive(Clone, Copy, Default)]
struct StackEntry<const H: usize> {
	accumulator: Accumulator<H>,
	accurate: bool,
	delta: MoveDelta,
	/// Per colour: how that perspective sees the board (mirroring and king
	/// bucket). Only meaningful while `accurate`.
	slots: [KingSlot; 2],
	/// Threat builds: the threat features' sum (no biases) and each perspective's mirroring it was built with. Only
	/// meaningful while `threat_ok`.
	threat: Accumulator<H>,
	threat_flip: [bool; 2],
	threat_ok: bool,
}

/// A position's attacker/attacked pairs, sorted
#[derive(Clone, Copy)]
struct ThreatList {
	keys: [u32; crate::nnue_threats::MAX_THREATS],
	len: usize,
}

impl Default for ThreatList {
	fn default() -> Self {
		Self {
			keys: [0; crate::nnue_threats::MAX_THREATS],
			len: 0,
		}
	}
}

impl ThreatList {
	fn of(board: &Board) -> Self {
		let mut list = Self::default();
		// the board's own threat maps (kept up to date by make_move), traced back to the attacking pieces
		let mut threats = [[Bitboard::default(); 6]; 2];
		for (c, color) in [Color::White, Color::Black].into_iter().enumerate() {
			for (t, pt) in PieceType::ALL.into_iter().enumerate() {
				threats[c][t] = board.piece_type_attacks(color, pt);
			}
		}
		crate::nnue_threats::for_each_threat(
			&threats,
			&piece_bitboards(board),
			|a, from, q, to| {
				list.keys[list.len] = crate::nnue_threats::pack(a, from, q, to);
				list.len += 1;
			},
		);
		// `for_each_threat` goes attacker by attacker, square by square, target by target: already in key order
		debug_assert!(list.keys[..list.len].is_sorted());
		list
	}

	fn as_slice(&self) -> &[u32] {
		&self.keys[..self.len]
	}
}

/// `board`'s pieces as [colour][type] bitboards (White = 0; Pawn..King)
fn piece_bitboards(board: &Board) -> [[Bitboard; 6]; 2] {
	const TYPES: [PieceType; 6] = [
		PieceType::Pawn,
		PieceType::Knight,
		PieceType::Bishop,
		PieceType::Rook,
		PieceType::Queen,
		PieceType::King,
	];
	let mut out = [[Bitboard::default(); 6]; 2];
	for (c, color) in [Color::White, Color::Black].into_iter().enumerate() {
		for (t, &pt) in TYPES.iter().enumerate() {
			out[c][t] = board.colored_pieces(color, pt);
		}
	}
	out
}

/// Rows (of `weights`, the net's `threat_weights`) of the threat pairs, for one perspective, written to the front of
/// `out`; returns how many
fn threat_rows_of<const H: usize>(
	keys: &[u32],
	persp: Color,
	flip: bool,
	weights: &[[i8; H]],
	out: &mut [usize],
) -> usize {
	debug_assert_eq!(weights.len(), crate::nnue_threats::THREAT_FEATURES);
	let mut n = 0;
	for &key in keys {
		let (a, from, q, to) = crate::nnue_threats::unpack(key);
		let i = crate::nnue_threats::feature_or_past_end(persp, flip, a, from, q, to);
		// The rows are all over a 68 MB table: start fetching each one now, they're only read once all are known. The
		// first line is enough, the CPU's own prefetcher follows along the row. (A pair left out prefetches some
		// address past the table, which is harmless.)
		#[cfg(all(feature = "prefetch", target_arch = "x86_64"))]
		// SAFETY: a prefetch never faults, whatever the address
		unsafe {
			use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
			_mm_prefetch::<_MM_HINT_T0>(weights.as_ptr().wrapping_add(i) as *const i8);
		}
		// Always written, only kept when the pair has a row
		out[n] = i;
		n += (i < weights.len()) as usize;
	}
	n
}

/// Most pairs gone + new `ensure_threats` updates by; past it (or past the pairs the position has, about) it builds
/// from zero instead
const MAX_DIRTY: usize = 96;

/// `BEYOND[f][s]`: the squares past `s` on the line from `f` through `s` (empty when they're not on one line)
static BEYOND: [[u64; 64]; 64] = {
	let mut t = [[0u64; 64]; 64];
	let dirs: [(i32, i32); 8] = [
		(1, 0),
		(-1, 0),
		(0, 1),
		(0, -1),
		(1, 1),
		(1, -1),
		(-1, 1),
		(-1, -1),
	];
	let mut f = 0;
	while f < 64 {
		let mut d = 0;
		while d < 8 {
			let (df, dr) = dirs[d];
			// the squares from `f` along this direction, in order
			let mut ray = [0usize; 8];
			let mut n = 0;
			let (mut file, mut rank) = ((f % 8) as i32 + df, (f / 8) as i32 + dr);
			while file >= 0 && file < 8 && rank >= 0 && rank < 8 {
				ray[n] = (rank * 8 + file) as usize;
				n += 1;
				file += df;
				rank += dr;
			}
			let mut i = 0;
			while i < n {
				let mut past = 0u64;
				let mut j = i + 1;
				while j < n {
					past |= 1u64 << ray[j];
					j += 1;
				}
				t[f][ray[i]] = past;
				i += 1;
			}
			d += 1;
		}
		f += 1;
	}
	t
};

/// The pieces, for working out which threat pairs moves change without listing them all (the way Stockfish's
/// `do_move` finds its dirty threats): taking a piece off a square or putting one on changes only
///   * the pairs of the piece itself (it attacks from there)
///   * the pairs attacking that square (pawns, knights, kings, sliders)
///   * the pairs of sliders whose rays cross the square (they now see past it, or stop at it)
/// and each of those is found from that square. Pieces are colour * 6 + type (White = 0), 12 = empty; sliders see
/// through the enemy king, as the board's threat maps do.
struct ThreatWalk {
	pieces: [[u64; 6]; 2],
	occ: u64,
	mailbox: [u8; 64],
}

impl ThreatWalk {
	fn of(board: &Board) -> Self {
		let bbs = piece_bitboards(board);
		let mut walk = Self {
			pieces: [[0; 6]; 2],
			occ: 0,
			mailbox: [12; 64],
		};
		for c in 0..2 {
			for t in 0..6 {
				let mut b = bbs[c][t].0;
				walk.pieces[c][t] = b;
				walk.occ |= b;
				while b != 0 {
					walk.mailbox[b.trailing_zeros() as usize] = (c * 6 + t) as u8;
					b &= b - 1;
				}
			}
		}
		walk
	}

	/// What a piece of colour `c` sees through: everything but the enemy king
	#[inline]
	fn view(&self, c: usize) -> u64 {
		self.occ ^ self.pieces[1 - c][5]
	}

	/// Squares piece `a` on `from` attacks, as the board's threat maps have it
	#[inline]
	fn attacks(&self, a: usize, from: u8) -> u64 {
		use crate::attacking::*;
		let sq = Square::new(from);
		let c = a / 6;
		match a % 6 {
			0 => get_pawn_attacks(sq, if c == 0 { Color::White } else { Color::Black }).0,
			1 => get_knight_attacks(sq).0,
			2 => get_bishop_attacks(sq, Bitboard(self.view(c))).0,
			3 => get_rook_attacks(sq, Bitboard(self.view(c))).0,
			4 => get_queen_attacks(sq, Bitboard(self.view(c))).0,
			_ => get_king_attacks(sq).0,
		}
	}

	/// Puts piece `a` on the empty square `sq` (`on`) or takes it off. The pairs that appear go to `appear`, the ones
	/// that go to `vanish`; false if either list would overflow.
	fn toggle(
		&mut self,
		a: usize,
		sq: u8,
		on: bool,
		appear: &mut [u32],
		na: &mut usize,
		vanish: &mut [u32],
		nv: &mut usize,
	) -> bool {
		use crate::attacking::*;
		use crate::nnue_threats::pack;
		let s = Square::new(sq);
		let bit = 1u64 << sq;
		debug_assert_eq!(self.occ & bit != 0, !on);

		// sliders whose rays reach `sq` (not the piece on it). Putting a piece on `sq` or taking it off changes only
		// their pair with `sq` and their pairs past `sq` on that same line; this set is the same either way.
		let mut sliders = [(0u8, 0u8); 16];
		let mut n = 0;
		for c in 0..2 {
			let view = Bitboard(self.view(c));
			let p = &self.pieces[c];
			let mut from = (get_bishop_attacks(s, view).0 & (p[2] | p[4]))
				| (get_rook_attacks(s, view).0 & (p[3] | p[4]));
			from &= !bit;
			while from != 0 {
				let f = from.trailing_zeros() as u8;
				from &= from - 1;
				sliders[n] = (self.mailbox[f as usize], f);
				n += 1;
			}
		}

		// the piece's own pairs and the non-sliders attacking `sq`: there only while the piece is
		let own = |walk: &Self, out: &mut [u32], len: &mut usize| -> bool {
			let mut targets = walk.attacks(a, sq) & walk.occ & !bit;
			let room = out.len() - *len;
			let mut attackers = [0u64; 6];
			let mut count = targets.count_ones() as usize;
			for c in 0..2 {
				let colour = if c == 0 { Color::White } else { Color::Black };
				// a pawn of `colour` attacks `sq` from where the other colour's pawn on `sq` would attack
				attackers[c * 3] = get_pawn_attacks(s, !colour).0 & walk.pieces[c][0];
				attackers[c * 3 + 1] = get_knight_attacks(s).0 & walk.pieces[c][1];
				attackers[c * 3 + 2] = get_king_attacks(s).0 & walk.pieces[c][5];
			}
			count += attackers
				.iter()
				.map(|b| b.count_ones() as usize)
				.sum::<usize>();
			if count > room {
				return false;
			}
			while targets != 0 {
				let to = targets.trailing_zeros() as u8;
				targets &= targets - 1;
				out[*len] = pack(a, sq, walk.mailbox[to as usize] as usize, to);
				*len += 1;
			}
			for (k, &b) in attackers.iter().enumerate() {
				let attacker = (k / 3) * 6 + [0, 1, 5][k % 3];
				let mut b = b;
				while b != 0 {
					let from = b.trailing_zeros() as u8;
					b &= b - 1;
					out[*len] = pack(attacker, from, a, sq);
					*len += 1;
				}
			}
			true
		};

		if !on && !own(self, vanish, nv) {
			return false;
		}
		let (c, t) = (a / 6, a % 6);
		self.pieces[c][t] ^= bit;
		self.occ ^= bit;
		self.mailbox[sq as usize] = if on { a as u8 } else { 12 };
		if on && !own(self, appear, na) {
			return false;
		}

		for &(attacker, f) in &sliders[..n] {
			let attacker = attacker as usize;
			// its pair with the piece on `sq`: there only while the piece is
			let (with, past, n_with, n_past) = if on {
				(&mut *appear, &mut *vanish, &mut *na, &mut *nv)
			} else {
				(&mut *vanish, &mut *appear, &mut *nv, &mut *na)
			};
			if *n_with >= with.len() {
				return false;
			}
			with[*n_with] = pack(attacker, f, a, sq);
			*n_with += 1;
			// the slider sees through its enemy king: one on `sq` doesn't block it
			let enemy_king = (1 - attacker / 6) * 6 + 5;
			if a == enemy_king {
				continue;
			}
			// past `sq`: the pieces it reaches while `sq` is empty (up to and including the first one that isn't
			// its enemy king), nearest first
			let mut ray = BEYOND[f as usize][sq as usize] & self.occ;
			while ray != 0 {
				let to = if sq > f {
					ray.trailing_zeros() as u8
				} else {
					63 - ray.leading_zeros() as u8
				};
				ray ^= 1u64 << to;
				if *n_past >= past.len() {
					return false;
				}
				let q = self.mailbox[to as usize] as usize;
				past[*n_past] = pack(attacker, f, q, to);
				*n_past += 1;
				if q != enemy_king {
					break;
				}
			}
		}
		true
	}
}

/// One net's parameters and accumulator stack
struct Network<const H: usize> {
	parameters: Option<&'static NNUEParams<H>>,
	stack: Box<[StackEntry<H>]>,
	index: usize,
	finny: FinnyTable<H>,
	/// `ensure_threats`' working lists, kept here so an eval allocates nothing
	threat_scratch: Box<ThreatScratch>,
}

/// The pairs gone and new since the ply the threat accumulator is updated from, and the rows to add and remove
struct ThreatScratch {
	gone: [u32; MAX_DIRTY],
	new: [u32; MAX_DIRTY],
	add: [usize; crate::nnue_threats::MAX_THREATS],
	sub: [usize; crate::nnue_threats::MAX_THREATS],
}

impl<const H: usize> Network<H> {
	fn new(parameters: Option<&'static NNUEParams<H>>) -> Self {
		Self {
			parameters,
			stack: vec![StackEntry::default(); MAX_PLY + 1].into_boxed_slice(),
			index: 0,
			finny: FinnyTable::new(),
			threat_scratch: Box::new(ThreatScratch {
				gone: [0; MAX_DIRTY],
				new: [0; MAX_DIRTY],
				add: [0; crate::nnue_threats::MAX_THREATS],
				sub: [0; crate::nnue_threats::MAX_THREATS],
			}),
		}
	}

	fn reset(&mut self, board: &Board) {
		self.index = 0;
		self.full_refresh(board);
	}

	/// `board`'s accumulator as pairwise sees it: with threat inputs, the piece and threat accumulators summed (for
	/// `permute`'s statistics)
	fn pairwise_input(&mut self, board: &Board) -> Accumulator<H> {
		self.reset(board);
		let mut sum = self.stack[self.index].accumulator;
		if THREATS && let Some(params) = self.parameters {
			self.ensure_threats(params, board);
			let entry = &self.stack[self.index];
			for (out, t) in [
				(&mut sum.white, &entry.threat.white),
				(&mut sum.black, &entry.threat.black),
			] {
				for (o, &v) in out.iter_mut().zip(t.iter()) {
					*o = o.wrapping_add(v);
				}
			}
		}
		sum
	}

	fn full_refresh(&mut self, board: &Board) {
		let Some(params) = self.parameters else {
			self.stack[self.index].accurate = true;
			return;
		};

		// Each perspective from its king slot's Finny entry, fixing up only the pieces that changed since
		let slots = king_slots(board);
		let entry = &mut self.stack[self.index];
		self.finny.refresh(
			&params,
			board,
			Color::White,
			slots[0],
			&mut entry.accumulator.white,
		);
		self.finny.refresh(
			&params,
			board,
			Color::Black,
			slots[1],
			&mut entry.accumulator.black,
		);

		entry.accurate = true;
		entry.slots = slots;
		entry.threat_ok = false;
	}

	fn push(&mut self, delta: MoveDelta) {
		self.index += 1;
		debug_assert!(
			self.index < self.stack.len(),
			"NNUE accumulator stack overflow"
		);

		let entry = &mut self.stack[self.index];
		entry.accurate = false;
		entry.threat_ok = false;
		entry.delta = delta;
	}

	fn pop(&mut self) {
		debug_assert!(self.index > 0);
		self.index -= 1;
	}

	/// Brings this ply's accumulators up to date without running the net (the eval came from the TT): the children
	/// all start from them, so skipping this would make every child redo this ply's update
	fn update_accumulators(&mut self, board: &Board) {
		let Some(params) = self.parameters else {
			return;
		};
		self.ensure_accurate(&params, board);
		if THREATS {
			self.ensure_threats(params, board);
		}
	}

	fn evaluate(&mut self, board: &Board) -> i32 {
		let Some(params) = self.parameters else {
			return 0;
		};

		self.ensure_accurate(&params, board);
		let stack: usize = (board.occupancies().popcount() - 2) / 4;

		if THREATS {
			self.ensure_threats(params, board);
			let entry = &self.stack[self.index];
			return forward::output_with(
				&entry.accumulator,
				Some(&entry.threat),
				board.side_to_move(),
				&params,
				stack,
			);
		}

		let acc = &self.stack[self.index].accumulator;
		forward::output(acc, board.side_to_move(), &params, stack)
	}

	/// Brings the current ply's threat accumulator up to date: from the parent ply's when that one is up to date and
	/// a perspective's mirroring didn't change (the pairs' difference), from zero otherwise.
	fn ensure_threats(&mut self, params: &'static NNUEParams<H>, board: &Board) {
		let index = self.index;
		if self.stack[index].threat_ok {
			return;
		}
		let flip = [
			king_slot(Color::White, board.king_square(Color::White)).flip,
			king_slot(Color::Black, board.king_square(Color::Black)).flip,
		];
		let (before, after) = self.stack.split_at_mut(index);
		let entry = &mut after[0];
		let scratch = &mut *self.threat_scratch;

		// Update from the nearest ply above whose threat accumulator is up to date (search often skips evaluating a
		// ply): undo the moves since, from this position back to that one, noting the pairs each piece taken off or
		// put back changes. A pair that vanishes going back is one the moves added, one that appears is one they
		// removed. Pairs are board squares and pieces, not features, so a king crossing the d/e line and back in
		// between doesn't matter; only whether each perspective's mirroring is the same as there.
		let base_at = before.iter().rposition(|p| p.threat_ok);
		let (mut gone, mut new) = (0, 0);
		let mut walked =
			base_at.is_some_and(|k| before[k].threat_flip.iter().zip(flip).any(|(&a, b)| a == b));
		if walked {
			let mut walk = ThreatWalk::of(board);
			let k = base_at.unwrap();
			'plies: for e in std::iter::once(&*entry).chain(before[k + 1..].iter().rev()) {
				let (added, n_added, removed, n_removed) = e.delta.changes();
				for (on, &(piece, sq)) in added[..n_added]
					.iter()
					.map(|x| (false, x))
					.chain(removed[..n_removed].iter().map(|x| (true, x)))
				{
					let a = piece.color() as usize * 6 + piece.piece_type() as usize;
					if !walk.toggle(
						a,
						sq as u8,
						on,
						&mut scratch.gone,
						&mut gone,
						&mut scratch.new,
						&mut new,
					) {
						walked = false;
						break 'plies;
					}
				}
			}
			// pairs both added and removed on the way (a piece moving off and back, a slider's ray opening and
			// closing): their rows would cancel, so they're dropped before any row is read
			if walked {
				let mut i = 0;
				while i < new {
					if let Some(j) = scratch.gone[..gone]
						.iter()
						.position(|&g| g == scratch.new[i])
					{
						gone -= 1;
						scratch.gone[j] = scratch.gone[gone];
						new -= 1;
						scratch.new[i] = scratch.new[new];
					} else {
						i += 1;
					}
				}
			}
		}

		let mut list = None;
		for (p, persp) in [Color::White, Color::Black].into_iter().enumerate() {
			let out = match persp {
				Color::White => &mut entry.threat.white,
				Color::Black => &mut entry.threat.black,
			};
			match base_at.map(|k| &before[k]) {
				Some(b) if walked && b.threat_flip[p] == flip[p] => {
					let na = threat_rows_of(
						&scratch.new[..new],
						persp,
						flip[p],
						&params.threat_weights,
						&mut scratch.add,
					);
					let ns = threat_rows_of(
						&scratch.gone[..gone],
						persp,
						flip[p],
						&params.threat_weights,
						&mut scratch.sub,
					);
					let input = match persp {
						Color::White => &b.threat.white,
						Color::Black => &b.threat.black,
					};
					forward::replay_threat_rows(
						input,
						out,
						params,
						&scratch.add[..na],
						&scratch.sub[..ns],
					);
				}
				_ => {
					let list = list.get_or_insert_with(|| ThreatList::of(board));
					let na = threat_rows_of(
						list.as_slice(),
						persp,
						flip[p],
						&params.threat_weights,
						&mut scratch.add,
					);
					// (zeroed only here: most calls take the replay branch and never need it)
					forward::replay_threat_rows(&[0i16; H], out, params, &scratch.add[..na], &[]);
				}
			}
		}
		entry.threat_flip = flip;
		entry.threat_ok = true;
	}

	/// `board` is the position at the current ply. If a king changed slot
	/// (crossed the d/e line or moved into another bucket) anywhere since the
	/// last accurate ply, replaying can't work (that perspective's features all
	/// changed), so this refreshes from `board` instead. The plies in between
	/// stay inaccurate and get rebuilt the same way if search comes back to them.
	fn ensure_accurate(&mut self, params: &'static NNUEParams<H>, board: &Board) {
		if self.stack[self.index].accurate {
			return;
		}

		let mut last_accurate = self.index;
		while !self.stack[last_accurate].accurate {
			debug_assert!(last_accurate > 0, "no accurate accumulator found on stack");
			last_accurate -= 1;
		}

		// Which perspectives' kings changed slot since the last accurate ply: only those need a refresh
		let mut refresh = [false; 2];
		for i in (last_accurate + 1)..=self.index {
			let delta = self.stack[i].delta;
			if delta.needs_refresh() {
				refresh[delta.piece.color() as usize] = true;
			}
		}
		if refresh[0] || refresh[1] {
			self.refresh_sides(params, board, last_accurate, refresh);
			return;
		}

		// No king changed slot, so the slots are the same all the way along
		let slots = self.stack[last_accurate].slots;
		for i in (last_accurate + 1)..=self.index {
			let (before, after) = self.stack.split_at_mut(i);
			let parent = &before[i - 1].accumulator;
			let child = &mut after[0];

			Self::apply_delta(parent, &mut child.accumulator, params, child.delta, slots);

			child.accurate = true;
			child.slots = slots;
		}
	}

	/// A king changed slot since `last_accurate`: that perspective's half comes from the Finny table, and the other
	/// half (if its king didn't move to another slot) is replayed from `last_accurate` in one pass over all the plies'
	/// changes. The plies in between stay inaccurate and get rebuilt the same way if search comes back to them.
	fn refresh_sides(
		&mut self,
		params: &'static NNUEParams<H>,
		board: &Board,
		last_accurate: usize,
		refresh: [bool; 2],
	) {
		let index = self.index;
		let slots = king_slots(board);
		let (before, after) = self.stack.split_at_mut(index);
		let parent = &before[last_accurate];
		let entry = &mut after[0];

		for (p, persp) in [Color::White, Color::Black].into_iter().enumerate() {
			let out = match persp {
				Color::White => &mut entry.accumulator.white,
				Color::Black => &mut entry.accumulator.black,
			};
			// Each ply adds/removes at most 2 features; a long gap (rare) just refreshes this side too
			let plies = index - last_accurate;
			if refresh[p] || plies > 8 {
				self.finny.refresh(params, board, persp, slots[p], out);
				continue;
			}
			// Same slot all along (its king didn't change slot), so `slots[p]` is the slot of every ply
			let (mut add, mut sub) = ([0usize; 16], [0usize; 16]);
			let (mut n_add, mut n_sub) = (0, 0);
			for ply in &before[last_accurate + 1..] {
				let (added, na, removed, nr) = ply.delta.changes();
				for &(piece, square) in &added[..na] {
					add[n_add] = forward::index(persp, piece, square, slots[p]);
					n_add += 1;
				}
				for &(piece, square) in &removed[..nr] {
					sub[n_sub] = forward::index(persp, piece, square, slots[p]);
					n_sub += 1;
				}
			}
			let (added, na, removed, nr) = entry.delta.changes();
			for &(piece, square) in &added[..na] {
				add[n_add] = forward::index(persp, piece, square, slots[p]);
				n_add += 1;
			}
			for &(piece, square) in &removed[..nr] {
				sub[n_sub] = forward::index(persp, piece, square, slots[p]);
				n_sub += 1;
			}
			let input = match persp {
				Color::White => &parent.accumulator.white,
				Color::Black => &parent.accumulator.black,
			};
			forward::replay_rows(input, out, params, &add[..n_add], &sub[..n_sub]);
		}

		entry.accurate = true;
		entry.slots = slots;
	}

	/// Replays one ply's feature changes, branching on move type exactly the
	/// way `Board::make_move` does - one fused `out = input + added - removed`
	/// pass per move instead of toggling features one by one.
	fn apply_delta(
		input: &Accumulator<H>,
		out: &mut Accumulator<H>,
		params: &NNUEParams<H>,
		delta: MoveDelta,
		slots: [KingSlot; 2],
	) {
		let mv = delta.mv;
		let piece = delta.piece;
		let from = mv.from();
		let to = mv.to();
		let stm = piece.color();

		if mv.is_castling() {
			let (rook_from, rook_to) = delta.rook;
			let rook = Piece::new(stm, PieceType::Rook);

			forward::add2_sub2(
				out,
				input,
				params,
				(piece, to),
				(rook, rook_to),
				(piece, from),
				(rook, rook_from),
				slots,
			);
		} else if mv.is_en_passant() {
			let cap_sq = to.shift(-UP_DIR[stm]);
			let captured_pawn = Piece::new(!stm, PieceType::Pawn);

			forward::add_sub2(
				out,
				input,
				params,
				(piece, to),
				(piece, from),
				(captured_pawn, cap_sq),
				slots,
			);
		} else {
			let final_piece = if mv.is_promotion() {
				Piece::new(stm, mv.promotion_piece_type())
			} else {
				piece
			};

			if mv.is_capture() {
				forward::add_sub2(
					out,
					input,
					params,
					(final_piece, to),
					(piece, from),
					(delta.captured, to),
					slots,
				);
			} else {
				forward::add_sub(out, input, params, (final_piece, to), (piece, from), slots);
			}
		}
	}
}

/// Owned by the search thread (put this on `SearchData`/`ThreadData`, not on
/// `Board`). `push`/`pop` are cheap - O(1), no accumulator math - and are
/// meant to be called in lockstep with `Board::make_move`/`undo_move`.
/// `evaluate()` is the only place accumulator work actually happens, and even
/// then only for the plies since the last accurate one. Holds both nets but
/// only keeps the active one's stack up to date.
pub struct NNUE {
	big: Network<BIG_HIDDEN>,
	small: Network<SMALL_HIDDEN>,
	use_small: bool,
	/// This instance always uses this net, whatever `set_net` says (datagen's big-vs-small games)
	forced: Option<NetSize>,
}

impl NNUE {
	/// Snapshots whatever networks are currently loaded globally, and which one
	/// is active. Construct a fresh `NNUE` (or call `reload`) after loading a
	/// different network to pick it up.
	pub fn new() -> Self {
		Self {
			big: Network::new(*BIG_PARAMS.read().unwrap()),
			small: Network::new(*SMALL_PARAMS.read().unwrap()),
			use_small: active_net() == NetSize::Small,
			forced: None,
		}
	}

	/// Pin this instance to one net (`None`: follow `set_net` again). Takes effect at the next `reset`.
	pub fn force_net(&mut self, net: Option<NetSize>) {
		self.forced = net;
	}

	pub fn is_active(&self) -> bool {
		if self.use_small {
			self.small.parameters.is_some()
		} else {
			self.big.parameters.is_some()
		}
	}

	/// Resets the stack to a single, fully-refreshed root accumulator for
	/// `board`, with whichever net is active now (`set_net`). Call this whenever
	/// the position changes wholesale (new search, `position` command) rather
	/// than via incremental moves.
	pub fn reset(&mut self, board: &Board) {
		self.use_small = self.forced.unwrap_or_else(active_net) == NetSize::Small;
		if self.use_small {
			self.small.reset(board);
		} else {
			self.big.reset(board);
		}
	}

	/// Re-fetches the globally loaded networks (e.g. after `setoption EvalFile`)
	/// and rebuilds the accumulator for `board` from scratch.
	pub fn reload(&mut self, board: &Board) {
		self.big.parameters = *BIG_PARAMS.read().unwrap();
		self.small.parameters = *SMALL_PARAMS.read().unwrap();
		self.reset(board);
	}

	/// Records that `mv` is about to be played. Must be called with `board` in
	/// its *pre-move* state, immediately before `board.make_move(mv)`. Does no
	/// accumulator work - just stashes what's needed to replay it later.
	pub fn push(&mut self, mv: Move, board: &Board) {
		let delta = MoveDelta::new(mv, board);
		if self.use_small {
			self.small.push(delta);
		} else {
			self.big.push(delta);
		}
	}

	/// Undoes the last `push`. Pair with `board.undo_move(mv)`.
	pub fn pop(&mut self) {
		if self.use_small {
			self.small.pop();
		} else {
			self.big.pop();
		}
	}

	/// Brings the accumulator at the current ply up to date (if needed) and
	/// evaluates the position. Side-to-move relative, same convention as
	/// `Board::evaluate`.
	pub fn evaluate(&mut self, board: &Board) -> i32 {
		if self.use_small {
			self.small.evaluate(board)
		} else {
			self.big.evaluate(board)
		}
	}

	/// The accumulators without the net's output (see `Network::update_accumulators`)
	pub fn update_accumulators(&mut self, board: &Board) {
		if self.use_small {
			self.small.update_accumulators(board)
		} else {
			self.big.update_accumulators(board)
		}
	}
}

impl Default for NNUE {
	fn default() -> Self {
		Self::new()
	}
}

#[cfg(test)]
#[cfg_attr(feature = "threats", allow(unused_imports, dead_code))]
mod tests {
	use super::{
		Accumulator, BIG_PARAMS, DEFAULT_NET, KingSlot, L1, L2, L2_IN, MoveDelta, NNUE, NNUEParams,
		NetSize, Network, QA, QH, QL1, SCALE, SMALL_PARAMS, STACKS, active_net, forward, king_slot,
		king_slots, set_net, try_init_embedded,
	};
	use crate::board::Board;
	use crate::board::generate_moves::AllMoves;
	use crate::board::make_move::UpdateThreats;
	use crate::types::{
		color::Color,
		moves::Move,
		piece::{Piece, PieceType},
		square::Square,
	};
	use std::sync::Mutex;

	/// The active net is a global; tests that change it take this so they don't race
	static NET_LOCK: Mutex<()> = Mutex::new(());

	const FENS: &[&str] = &[
		"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
		"r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
		"r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
		// kings on the d/e line and near bucket edges, with room to wander across them
		"8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
		"4k3/8/8/3pP3/8/8/8/3K4 w - d6 0 1",
		"8/3k4/8/8/8/8/4K3/8 w - - 0 1",
		"8/8/8/8/8/8/1k6/R3K3 b Q - 0 1",
	];

	fn next(seed: &mut u64) -> u64 {
		*seed ^= *seed << 13;
		*seed ^= *seed >> 7;
		*seed ^= *seed << 17;
		*seed
	}

	/// The lazily updated accumulator must match one built from scratch for the same board.
	fn assert_accurate<const H: usize>(net: &mut Network<H>, board: &Board) {
		let incremental = net.evaluate(board);
		let acc = net.stack[net.index].accumulator;

		let mut fresh = Network::new(net.parameters);
		fresh.reset(board);
		let refreshed = fresh.evaluate(board);
		let fresh_acc = fresh.stack[0].accumulator;

		assert!(
			acc.white == fresh_acc.white && acc.black == fresh_acc.black,
			"accumulator differs, {board}"
		);
		if super::THREATS {
			// the board's incremental threat maps == the trainer's from-scratch ones
			let pieces = super::piece_bitboards(board);
			let fresh_threats = crate::board::piece_threats_of(&pieces);
			for (c, color) in [Color::White, Color::Black].into_iter().enumerate() {
				for (t, pt) in PieceType::ALL.into_iter().enumerate() {
					assert_eq!(
						board.piece_type_attacks(color, pt),
						fresh_threats[c][t],
						"piece threats differ, {board}"
					);
				}
			}
			let (t, ft) = (&net.stack[net.index].threat, &fresh.stack[0].threat);
			assert!(
				t.white == ft.white && t.black == ft.black,
				"threat accumulator differs, {board}"
			);
		}
		assert_eq!(incremental, refreshed, "{board}");
	}

	/// Random weights (threat builds have no embedded net to test with)
	#[cfg(feature = "threats")]
	fn random_params<const H: usize>(mut seed: u64) -> &'static NNUEParams<H> {
		use std::alloc::{Layout, alloc_zeroed};
		let p =
			unsafe { &mut *(alloc_zeroed(Layout::new::<NNUEParams<H>>()) as *mut NNUEParams<H>) };
		for row in p.input_weights.iter_mut() {
			for w in row.iter_mut() {
				*w = (next(&mut seed) % 97) as i16 - 48;
			}
		}
		for row in p.threat_weights.iter_mut() {
			for w in row.iter_mut() {
				*w = (next(&mut seed) % 97) as i8 - 48;
			}
		}
		for b in p.input_biases.iter_mut() {
			*b = (next(&mut seed) % 200) as i16;
		}
		for stack in p.l1_weights.iter_mut() {
			for n in stack.iter_mut() {
				for w in n.iter_mut() {
					*w = (next(&mut seed) % 21) as i8 - 10;
				}
			}
		}
		for stack in p.l2_weights.iter_mut() {
			for n in stack.iter_mut() {
				for w in n.iter_mut() {
					*w = (next(&mut seed) % 21) as i8 - 10;
				}
			}
		}
		for stack in p.l3_weights.iter_mut() {
			for w in stack.iter_mut() {
				*w = (next(&mut seed) % 21) as i8 - 10;
			}
		}
		p
	}

	#[cfg(feature = "threats")]
	#[test]
	fn threats_incremental_matches_refresh() {
		let small = random_params::<{ super::SMALL_HIDDEN }>(7);
		incremental_matches_refresh(|| Network::new(Some(small)));
	}

	/// The threat accumulator built from scratch is the sum of `nnue_threats::features`' rows (what the trainer sees)
	#[cfg(feature = "threats")]
	#[test]
	fn threat_accumulator_is_the_feature_sum() {
		const H: usize = super::SMALL_HIDDEN;
		let params = random_params::<H>(11);
		for fen in FENS {
			let board = Board::parse_fen_string(fen).unwrap();
			let mut net = Network::new(Some(params));
			net.reset(&board);
			net.evaluate(&board);
			let pieces = super::piece_bitboards(&board);
			for persp in [Color::White, Color::Black] {
				let flip = king_slot(persp, board.king_square(persp)).flip;
				let mut want = [0i16; H];
				for i in crate::nnue_threats::features(&pieces, persp, flip) {
					for (w, &x) in want.iter_mut().zip(params.threat_weights[i].iter()) {
						*w = w.wrapping_add(x as i16);
					}
				}
				let got = match persp {
					Color::White => net.stack[0].threat.white,
					Color::Black => net.stack[0].threat.black,
				};
				assert!(got == want, "{fen} {persp:?}");
			}
		}
	}

	/// Random walks shaped like search: go down a few plies, back up some, evaluating along the way (not at every
	/// ply, so the replay covers several plies and king slot changes in the middle of them).
	fn incremental_matches_refresh<const H: usize>(make: impl Fn() -> Network<H>) {
		let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
		let mut refreshes = 0;

		for fen in FENS {
			let root = Board::parse_fen_string(fen).unwrap();
			for _ in 0..30 {
				let mut board = root.clone();
				let mut net = make();
				net.reset(&board);
				let mut played: Vec<Move> = Vec::new();

				for _ in 0..120 {
					let moves = board.generate_all_legal_moves::<AllMoves>();
					let back = played.len() >= 6 || moves.is_empty() || next(&mut seed) % 4 == 0;
					if back && !played.is_empty() {
						let mv = played.pop().unwrap();
						board.undo_move(mv);
						net.pop();
					} else if !moves.is_empty() {
						let mv = moves.get(next(&mut seed) as usize % moves.len()).mv();
						let delta = MoveDelta::new(mv, &board);
						refreshes += delta.needs_refresh() as usize;
						net.push(delta);
						board.make_move::<UpdateThreats>(mv);
						played.push(mv);
					}
					if next(&mut seed) % 3 == 0 {
						assert_accurate(&mut net, &board);
					}
				}
			}
		}
		assert!(
			refreshes > 50,
			"only {refreshes} king slot changes, the test isn't covering refreshes"
		);
	}

	#[cfg(not(feature = "threats"))]
	#[cfg(not(feature = "threats"))]
	#[test]
	fn incremental_matches_refresh_big() {
		assert!(try_init_embedded());
		incremental_matches_refresh(|| Network::new(*BIG_PARAMS.read().unwrap()));
	}

	#[cfg(not(feature = "threats"))]
	#[cfg(not(feature = "threats"))]
	#[test]
	fn incremental_matches_refresh_small() {
		assert!(try_init_embedded());
		incremental_matches_refresh(|| Network::new(*SMALL_PARAMS.read().unwrap()));
	}

	/// A pinned NNUE uses its own net whatever the global choice is (datagen's big-vs-small games)
	#[cfg(not(feature = "threats"))]
	#[test]
	fn forced_net_ignores_set_net() {
		let _guard = NET_LOCK.lock().unwrap();
		assert!(try_init_embedded());
		let board = Board::parse_fen_string(
			"r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
		)
		.unwrap();
		let eval_with = |global: NetSize, forced: Option<NetSize>| {
			set_net(global);
			let mut nnue = NNUE::new();
			nnue.force_net(forced);
			nnue.reset(&board);
			nnue.evaluate(&board)
		};
		let (big, small) = (
			eval_with(NetSize::Big, None),
			eval_with(NetSize::Small, None),
		);
		assert_ne!(big, small, "the two nets should disagree on this position");
		assert_eq!(eval_with(NetSize::Small, Some(NetSize::Big)), big);
		assert_eq!(eval_with(NetSize::Big, Some(NetSize::Small)), small);
		set_net(DEFAULT_NET);
	}

	/// Left-right mirror of a FEN, without castling rights (they don't mirror).
	fn mirror_fen(fen: &str) -> String {
		let parts: Vec<&str> = fen.split(' ').collect();
		let ranks: Vec<String> = parts[0]
			.split('/')
			.map(|r| r.chars().rev().collect())
			.collect();
		let ep = match parts[3] {
			"-" => "-".to_string(),
			sq => {
				let mut c = sq.chars();
				let file = (b'h' - (c.next().unwrap() as u8 - b'a')) as char;
				format!("{file}{}", c.as_str())
			}
		};
		format!(
			"{} {} - {} {} {}",
			ranks.join("/"),
			parts[1],
			ep,
			parts[4],
			parts[5]
		)
	}

	/// Mirrored inputs make the net blind to left vs right, so a position and its mirror image must evaluate the same,
	/// with both nets.
	#[cfg(not(feature = "threats"))]
	#[test]
	fn mirror_image_evaluates_the_same() {
		let _lock = NET_LOCK.lock().unwrap();
		assert!(try_init_embedded());
		for net in [NetSize::Big, NetSize::Small] {
			set_net(net);
			for fen in FENS {
				let no_castling = {
					let p: Vec<&str> = fen.split(' ').collect();
					format!("{} {} - {} {} {}", p[0], p[1], p[3], p[4], p[5])
				};
				let a = Board::parse_fen_string(&no_castling).unwrap();
				let b = Board::parse_fen_string(&mirror_fen(fen)).unwrap();
				let (mut na, mut nb) = (NNUE::new(), NNUE::new());
				na.reset(&a);
				nb.reset(&b);
				assert_eq!(
					na.evaluate(&a),
					nb.evaluate(&b),
					"{net:?}: {no_castling} vs {}",
					mirror_fen(fen)
				);
			}
		}
		set_net(DEFAULT_NET);
	}

	/// `Net` really switches nets: the two give different evals for the same position.
	#[cfg(not(feature = "threats"))]
	#[test]
	fn set_net_switches() {
		let _lock = NET_LOCK.lock().unwrap();
		assert!(try_init_embedded());
		let board = Board::parse_fen_string(FENS[1]).unwrap();
		let mut evals = Vec::new();
		for net in [NetSize::Big, NetSize::Small] {
			set_net(net);
			assert_eq!(active_net(), net);
			let mut nnue = NNUE::new();
			nnue.reset(&board);
			evals.push(nnue.evaluate(&board));
		}
		assert_ne!(evals[0], evals[1]);
		set_net(DEFAULT_NET);
	}

	/// Bullet's `ChessBucketsMirrored::new(KING_BUCKETS_4)`: each perspective flips by *its own* king's file and takes
	/// the bucket from its own king's square. (The symmetry test can't see this - any consistent left/right rule passes
	/// it - so pin the exact feature numbers.)
	#[test]
	fn each_perspective_follows_its_own_king() {
		// White king e1 (flipped, d1 = bucket 1), black king d8 (not flipped; d1 from its side = bucket 1)
		let board = Board::parse_fen_string("3k4/8/8/8/8/8/4P3/4K3 w - - 0 1").unwrap();
		let slots = king_slots(&board);
		assert_eq!(
			slots,
			[
				KingSlot {
					flip: true,
					offset: 768
				},
				KingSlot {
					flip: false,
					offset: 768
				}
			]
		);

		let e2 = Square::new(12);
		let white_pawn = Piece::new(Color::White, PieceType::Pawn);
		// White's view: own pawn (0..63), e2 flipped to d2 = 11. Black's view: an enemy pawn (384..447), e2 seen from
		// black's side is e7 = 52, not flipped. Both in bucket 1's block.
		assert_eq!(
			forward::indices(white_pawn, e2, slots),
			(768 + 11, 768 + 384 + 52)
		);

		// Buckets: g1 -> b1 = 0, c1 = 1, e2 -> d2 = 2, anything from rank 3 up = 3; black's from its own side
		let bucket = |c, sq: u8| king_slot(c, Square::new(sq)).offset / 768;
		assert_eq!(bucket(Color::White, 6), 0); // g1
		assert_eq!(bucket(Color::White, 2), 1); // c1
		assert_eq!(bucket(Color::White, 12), 2); // e2
		assert_eq!(bucket(Color::White, 20), 3); // e3
		assert_eq!(bucket(Color::White, 62), 3); // g8
		assert_eq!(bucket(Color::Black, 62), 0); // g8 = g1 from black's side
		assert_eq!(bucket(Color::Black, 52), 2); // e7 = e2 from black's side
		assert_eq!(bucket(Color::Black, 6), 3); // g1 = g8 from black's side
	}

	/// The (possibly SIMD, zero-skipping) output matches a plain wide-integer version of the same maths over every
	/// input, including positions where many inputs are 0 (few pieces) and none skipped.
	#[cfg(not(feature = "threats"))]
	#[test]
	fn output_matches_reference() {
		fn reference<const H: usize>(
			acc: &Accumulator<H>,
			stm: Color,
			p: &NNUEParams<H>,
			stack: usize,
		) -> i32 {
			let (us, them) = match stm {
				Color::White => (&acc.white, &acc.black),
				Color::Black => (&acc.black, &acc.white),
			};
			let mut x = vec![0i64; H];
			for (side, half) in [us, them].into_iter().zip([0, H / 2]) {
				for i in 0..H / 2 {
					let a = (side[i] as i64).clamp(0, QA as i64);
					let b = (side[i + H / 2] as i64).clamp(0, QA as i64);
					x[half + i] = (a * b + 256) / 512;
				}
			}
			let (one, l1_one) = ((127 * QH) as i64, (127 * QL1) as i64);
			let screlu = |v: i64, o: i64| v.clamp(0, o).pow(2) / (o * o / one);
			let w1 = p.l1_stack(stack);
			let l1: Vec<i64> = (0..L1)
				.map(|j| {
					let dot: i64 = (0..H)
						.map(|i| x[i] * w1[(i / 4) * L1 * 4 + j * 4 + i % 4] as i64)
						.sum();
					p.l1_biases[stack][j] as i64 + dot
				})
				.collect();
			let h1: Vec<i64> = l1
				.iter()
				.map(|&v| screlu(v, l1_one))
				.chain(l1.iter().map(|&v| v.clamp(0, l1_one) * one / l1_one))
				.collect();
			let h2: Vec<i64> = (0..L2)
				.map(|k| {
					let w2 = p.l2_stack(stack);
					let dot: i64 = (0..L2_IN).map(|j| h1[j] * w2[j * L2 + k] as i64).sum();
					screlu(p.l2_biases[stack][k] as i64 + dot / QH as i64, one)
				})
				.collect();
			let out: i64 = p.l3_biases[stack] as i64
				+ (0..L2)
					.map(|k| h2[k] * p.l3_weights[stack][k] as i64)
					.sum::<i64>()
					/ QH as i64;
			(out * SCALE as i64 / one) as i32
		}
		fn check<const H: usize>(mut net: Network<H>) {
			for fen in FENS.iter().chain(&[
				"8/8/4k3/8/8/3K4/8/8 w - - 0 1",
				"8/5k2/8/3q4/8/2K5/8/7R b - - 0 1",
			]) {
				let board = Board::parse_fen_string(fen).unwrap();
				net.reset(&board);
				let params = net.parameters.unwrap();
				let acc = net.stack[0].accumulator;
				let stack = (board.occupancies().popcount() - 2) / 4;
				for stm in [Color::White, Color::Black] {
					assert_eq!(
						forward::output(&acc, stm, &params, stack),
						reference(&acc, stm, &params, stack),
						"{fen}"
					);
				}
			}
		}
		assert!(try_init_embedded());
		check(Network::new(*BIG_PARAMS.read().unwrap()));
		check(Network::new(*SMALL_PARAMS.read().unwrap()));
	}

	/// The load-time rearranging of the l1 and l2 weights: every weight, read straight from the file's
	/// [stack][neuron][input] bytes, lands where `l1_stack` and `l2_stack` say
	#[cfg(not(feature = "threats"))]
	#[test]
	fn hidden_weights_rearranged() {
		fn check<const H: usize>(bytes: &[u8], params: &NNUEParams<H>) {
			let start = std::mem::offset_of!(NNUEParams<H>, l1_weights);
			for stack in 0..STACKS {
				let grouped = params.l1_stack(stack);
				for j in 0..L1 {
					for i in 0..H {
						let file = bytes[start + (stack * L1 + j) * H + i] as i8;
						assert_eq!(
							grouped[(i / 4) * L1 * 4 + j * 4 + i % 4],
							file,
							"stack {stack} neuron {j} input {i}"
						);
					}
				}
			}
			let start = std::mem::offset_of!(NNUEParams<H>, l2_weights);
			for stack in 0..STACKS {
				let transposed = params.l2_stack(stack);
				for k in 0..L2 {
					for j in 0..L2_IN {
						let file = bytes[start + (stack * L2 + k) * L2_IN + j] as i8;
						assert_eq!(
							transposed[j * L2 + k],
							file,
							"l2 stack {stack} neuron {k} input {j}"
						);
					}
				}
			}
		}
		assert!(try_init_embedded());
		check(
			super::BIG_BYTES,
			&BIG_PARAMS.read().unwrap().clone().unwrap(),
		);
		check(
			super::SMALL_BYTES,
			&SMALL_PARAMS.read().unwrap().clone().unwrap(),
		);
	}
}
