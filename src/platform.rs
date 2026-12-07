//! What the engine needs from its host that `wasm32-unknown-unknown` doesn't have: a place to print UCI
//! lines and a clock. Natively both are just std. On wasm, the embedder (the `wasm/` crate) installs them
//! once with `set_host` before anything runs; stdout there is a sink and `std::time::Instant::now` panics.

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;

#[cfg(target_arch = "wasm32")]
pub use wasm::{Instant, set_host};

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
