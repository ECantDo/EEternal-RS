//! What the engine needs from its host that `wasm32-unknown-unknown` doesn't have: a place to print UCI
//! lines and a clock. Natively both are just std. On wasm, the embedder (the `wasm/` crate) installs them
//! once with `set_host` before anything runs; stdout there is a sink and `std::time::Instant::now` panics.

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;

#[cfg(target_arch = "wasm32")]
pub use wasm::{Instant, set_host};

/// Asks Linux to back a big allocation with 2 MB pages (the nets, the hash table)e
/// Only a hint: does nothing on other systems, or where huge pages are turned off.
pub fn advise_huge_pages<T>(ptr: *const T, bytes: usize) {
	#[cfg(any(target_os = "linux", target_os = "android"))]
	{
		const HUGE_PAGE: usize = 2 << 20;
		const MADV_HUGEPAGE: i32 = 14;
		unsafe extern "C" {
			fn madvise(addr: *mut std::ffi::c_void, length: usize, advice: i32) -> i32;
		}
		// Only the whole huge pages inside it: madvise wants a page-aligned start, and the rest couldn't use one
		let start = (ptr as usize).next_multiple_of(HUGE_PAGE);
		let end = (ptr as usize + bytes) & !(HUGE_PAGE - 1);
		if start < end {
			// SAFETY: the range is inside the caller's allocation, and this advice never changes what's in it
			unsafe { madvise(start as *mut _, end - start, MADV_HUGEPAGE) };
		}
	}
	#[cfg(not(any(target_os = "linux", target_os = "android")))]
	let _ = (ptr, bytes);
}

/// `println!` for UCI output: on wasm the line goes to the embedder instead of stdout
#[cfg(not(target_arch = "wasm32"))]
#[macro_export]
macro_rules! outln {
	($($arg:tt)*) => { println!($($arg)*) };
}

#[cfg(target_arch = "wasm32")]
#[macro_export]
macro_rules! outln {
	($($arg:tt)*) => { $crate::platform::wasm::line(false, &format!($($arg)*)) };
}

/// `eprintln!`, same idea
#[cfg(not(target_arch = "wasm32"))]
#[macro_export]
macro_rules! errln {
	($($arg:tt)*) => { eprintln!($($arg)*) };
}

#[cfg(target_arch = "wasm32")]
#[macro_export]
macro_rules! errln {
	($($arg:tt)*) => { $crate::platform::wasm::line(true, &format!($($arg)*)) };
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
	use std::sync::OnceLock;
	use std::time::Duration;

	struct Host {
		/// `(is_error, line)`, called from whichever thread printed it
		line: fn(bool, &str),
		/// Milliseconds since some fixed point that every thread agrees on (`performance.timeOrigin +
		/// performance.now()`: a plain `performance.now()` counts from each Web Worker's own start)
		now_ms: fn() -> f64,
	}

	static HOST: OnceLock<Host> = OnceLock::new();

	pub fn set_host(line: fn(bool, &str), now_ms: fn() -> f64) {
		let _ = HOST.set(Host { line, now_ms });
	}

	pub fn line(is_error: bool, text: &str) {
		if let Some(host) = HOST.get() {
			(host.line)(is_error, text);
		}
	}

	fn now_ms() -> f64 {
		HOST.get().map_or(0.0, |host| (host.now_ms)())
	}

	/// The bits of `std::time::Instant` the engine uses
	#[derive(Clone, Copy, Debug)]
	pub struct Instant(f64);

	impl Instant {
		pub fn now() -> Self {
			Self(now_ms())
		}

		pub fn elapsed(&self) -> Duration {
			Duration::from_secs_f64((now_ms() - self.0).max(0.0) / 1000.0)
		}
	}
}
