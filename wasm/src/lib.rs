//! EEternalRS in the browser, split the way the native engine is (Reckless's layout): `www/engine.js` runs a
//! listener worker (`start_uci`, then `command` for each line), a main-loop worker (`engine_main`, never
//! returns: it's busy for whole searches) and one worker per search thread (`search_worker`, never returns),
//! all on this module's shared memory.

use eeternal_rs::{platform, search::search_types::SharedData, threads, uci};
use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/js/host.js")]
extern "C" {
	fn emit(is_error: bool, line: &str);
	fn now() -> f64;
	#[wasm_bindgen(js_name = workerReady)]
	fn worker_ready();
}

thread_local! {
	/// The listener's end
	static LISTENER: RefCell<Option<(Arc<SharedData>, Sender<String>)>> = const { RefCell::new(None) };
}

/// The main loop's end, from `start_uci` to `engine_main`
static MAIN_LOOP: Mutex<Option<(Arc<SharedData>, Receiver<String>)>> = Mutex::new(None);

#[wasm_bindgen]
pub fn start_uci() {
	platform::set_host(emit, now);
	eeternal_rs::initialize();

	let shared = uci::new_shared();
	let (tx, rx) = mpsc::channel();
	*MAIN_LOOP.lock().unwrap() = Some((Arc::clone(&shared), rx));
	LISTENER.with_borrow_mut(|listener| *listener = Some((shared, tx)));
}

/// One UCI line. Returns false after `quit`.
#[wasm_bindgen]
pub fn command(line: &str) -> bool {
	LISTENER.with_borrow(|listener| {
		let (shared, tx) = listener.as_ref().expect("start_uci() first");
		uci::listen(line, shared, tx)
	})
}

/// Start the search workers first: the thread pool takes one as soon as it's made
#[wasm_bindgen]
pub fn engine_main() {
	let (shared, rx) = MAIN_LOOP.lock().unwrap().take().expect("start_uci() first, once");
	uci::message_loop(shared, rx);
}

#[wasm_bindgen]
pub fn search_worker() {
	threads::worker_loop(worker_ready)
}
