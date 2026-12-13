pub struct Settings;

impl Settings {
	pub const DEFAULT_TT_SIZE_MB: usize = 16;
	/// `SharedData::tb_cache`
	pub const TB_CACHE_SIZE_MB: usize = 16;
	pub const TT_MIN_SIZE: usize = 1;
	#[cfg(not(target_arch = "wasm32"))]
	pub const TT_MAX_SIZE: usize = 16_384;
	/// The wasm build's shared memory tops out at 1 GiB
	#[cfg(target_arch = "wasm32")]
	pub const TT_MAX_SIZE: usize = 512;
}
