//! The search threads, laid out like Reckless's `threadpool.rs` (without the NUMA parts): one persistent
//! worker per search thread, each fed closures over a rendezvous channel, and searches run as scoped tasks
//! on them so they can borrow the pool's `SearchData`.
//!
//! Natively a worker is a std thread. On wasm std can't start threads, so the page starts Web Workers on the
//! engine's shared memory and each calls `worker_loop`, which takes the receiving end of a worker channel
//! from here and runs the same receive loop a native worker does.

use std::sync::{
	Arc, Condvar, Mutex,
	atomic::Ordering,
	mpsc::{Receiver, SyncSender},
};
use std::thread::Scope;

use crate::{
	search::{
		NoOutput, PrintOutput, iterative_deepening,
		search_types::{SearchData, SharedData},
	},
	types::moves::Move,
};

pub struct ThreadPool {
	pub workers: Vec<WorkerThread>,
	pub vector: Vec<SearchData>,
}

impl ThreadPool {
	/// The most threads a search may use (the `Threads` option's max)
	#[cfg(not(target_arch = "wasm32"))]
	pub fn available_threads() -> usize {
		const MINIMUM_THREADS: usize = 512;

		match std::thread::available_parallelism() {
			Ok(threads) => (4 * threads.get()).max(MINIMUM_THREADS),
			Err(_) => MINIMUM_THREADS,
		}
	}

	/// Each search thread needs a Web Worker of its own, so as many as the page started
	#[cfg(target_arch = "wasm32")]
	pub fn available_threads() -> usize {
		wasm::workers().clamp(1, wasm::MAX_WORKERS)
	}

	/// How many threads `SharedData`'s node counter needs room for
	pub fn max_threads() -> usize {
		#[cfg(not(target_arch = "wasm32"))]
		return Self::available_threads();
		#[cfg(target_arch = "wasm32")]
		return wasm::MAX_WORKERS;
	}

	pub fn new(shared: Arc<SharedData>) -> Self {
		shared.nodes.set_threads(1);

		let workers = make_worker_threads(1);
		let vector = make_thread_data(shared, &workers);

		Self { workers, vector }
	}

	pub fn set_count(&mut self, threads: usize) {
		let threads = threads.clamp(1, Self::available_threads());
		let shared = Arc::clone(&self.vector[0].shared_data);

		shared.nodes.set_threads(threads);

		self.workers.drain(..).for_each(WorkerThread::join);
		self.workers = make_worker_threads(threads);

		std::mem::drop(self.vector.drain(..));
		self.vector = make_thread_data(shared, &self.workers);
	}

	pub const fn len(&self) -> usize {
		self.vector.len()
	}

	pub fn main_thread(&mut self) -> &mut SearchData {
		&mut self.vector[0]
	}

	/// Fresh history/killers/PV on every thread
	pub fn clear(&mut self) {
		let shared = Arc::clone(&self.vector[0].shared_data);

		std::mem::drop(self.vector.drain(..));
		self.vector = make_thread_data(shared, &self.workers);
	}

	/// Lazy SMP: every thread runs the same iterative deepening on its own `SearchData` (boards and time
	/// managers already set), sharing the TT, the stop flag and the node counts. Helpers help only by filling
	/// the TT; the move played is the main thread's (`vector[0]`). Helpers should have no time limit: they stop
	/// when the main thread does. Blocks until every thread is done.
	pub fn execute_searches(&mut self) -> Move {
		let shared = Arc::clone(&self.vector[0].shared_data);
		shared.tt.new_search();
		shared.nodes.reset();
		shared.tb_hits.store(0, std::sync::atomic::Ordering::Relaxed);

		let mut best = Move::NONE;

		std::thread::scope(|scope| {
			let mut handlers = Vec::new();

			let (t1, rest) = self.vector.split_first_mut().unwrap();
			let (w1, rest_workers) = self.workers.split_first().unwrap();
			let best = &mut best;

			handlers.push(scope.spawn_into(
				move || {
					*best = iterative_deepening::<PrintOutput>(t1);
					t1.shared_data.stop.store(true, Ordering::Relaxed);
				},
				w1,
			));

			// Lazy SMP helpers: the same search, silent and with no time limit, helping through the TT
			for (t, w) in rest.iter_mut().zip(rest_workers) {
				handlers.push(scope.spawn_into(
					move || {
						iterative_deepening::<NoOutput>(t);
					},
					w,
				));
			}

			for handler in handlers {
				handler.join();
			}
		});

		best
	}
}

pub struct WorkerThread {
	#[cfg(not(target_arch = "wasm32"))]
	handle: std::thread::JoinHandle<()>,
	comms: WorkSender,
}

impl WorkerThread {
	pub fn join(self) {
		drop(self.comms); // Drop the sender to signal the worker thread to finish
		// A Web Worker can't be joined: it goes back to waiting in `worker_loop`
		#[cfg(not(target_arch = "wasm32"))]
		self.handle.join().expect("Worker thread panicked");
	}
}

// Handle for communicating with a worker thread.
// Contains a sender for sending messages to the worker thread,
// and a receiver for receiving messages from the worker thread.
struct WorkSender {
	// INVARIANT: Each send must be matched by a receive.
	sender: SyncSender<Box<dyn FnOnce() + Send>>,
	completion_signal: Arc<(Mutex<bool>, Condvar)>,
}

/// Handle for the receiver side of a worker thread.
struct WorkReceiver {
	receiver: Receiver<Box<dyn FnOnce() + Send>>,
	completion_signal: Arc<(Mutex<bool>, Condvar)>,
}

impl WorkReceiver {
	/// A worker's life: run whatever it's sent until its `WorkerThread` is dropped
	fn run(self) {
		while let Ok(work) = self.receiver.recv() {
			work();
			let (lock, cvar) = &*self.completion_signal;
			let mut completed = lock.lock().unwrap();
			*completed = true;
			drop(completed); // Release the lock before notifying
			cvar.notify_one();
		}
	}
}

fn make_work_channel() -> (WorkSender, WorkReceiver) {
	let (sender, receiver) = std::sync::mpsc::sync_channel(0);
	let completion_signal = Arc::new((Mutex::new(false), Condvar::new()));

	(
		WorkSender {
			sender,
			completion_signal: Arc::clone(&completion_signal),
		},
		WorkReceiver {
			receiver,
			completion_signal,
		},
	)
}

pub struct ReceiverHandle<'scope> {
	completion_signal: &'scope Arc<(Mutex<bool>, Condvar)>,
	received: bool,
}

impl ReceiverHandle<'_> {
	pub fn join(mut self) {
		let (lock, cvar) = &**self.completion_signal;
		let mut completed = lock.lock().unwrap();
		while !*completed {
			completed = cvar.wait(completed).unwrap();
		}
		drop(completed);
		self.received = true;
	}
}

impl Drop for ReceiverHandle<'_> {
	fn drop(&mut self) {
		// When the receiver handle is dropped, we ensure that we have received something.
		assert!(
			self.received,
			"ReceiverHandle was dropped without receiving a value"
		);
	}
}

pub trait ScopeExt<'scope, 'env> {
	fn spawn_into<F>(&'scope self, f: F, comms: &'scope WorkerThread) -> ReceiverHandle<'scope>
	where
		F: FnOnce() + Send + 'scope;
}

impl<'scope, 'env> ScopeExt<'scope, 'env> for Scope<'scope, 'env> {
	fn spawn_into<F>(&'scope self, f: F, thread: &'scope WorkerThread) -> ReceiverHandle<'scope>
	where
		F: FnOnce() + Send + 'scope,
	{
		// Safety: This file is structured such that threads never hold the data longer than is permissible.
		let f = unsafe {
			std::mem::transmute::<
				Box<dyn FnOnce() + Send + 'scope>,
				Box<dyn FnOnce() + Send + 'static>,
			>(Box::new(f))
		};

		// Reset the completion flag before sending the task
		{
			let (lock, _) = &*thread.comms.completion_signal;
			let mut completed = lock.lock().unwrap();
			*completed = false;
		}

		thread
			.comms
			.sender
			.send(f)
			.expect("Failed to send function to worker thread");

		ReceiverHandle {
			completion_signal: &thread.comms.completion_signal,
			// Important: We start with `received` as false.
			received: false,
		}
	}
}

#[cfg(not(target_arch = "wasm32"))]
fn make_worker_thread() -> WorkerThread {
	let (sender, receiver) = make_work_channel();
	let handle = std::thread::spawn(move || receiver.run());
	WorkerThread {
		handle,
		comms: sender,
	}
}

/// The next idle Web Worker picks up the receiving end (in `worker_loop`)
#[cfg(target_arch = "wasm32")]
fn make_worker_thread() -> WorkerThread {
	let (sender, receiver) = make_work_channel();
	wasm::hand_out(receiver);
	WorkerThread { comms: sender }
}

fn make_worker_threads(num_threads: usize) -> Vec<WorkerThread> {
	std::iter::repeat_with(make_worker_thread)
		.take(num_threads)
		.collect()
}

/// Each thread's `SearchData` is made on that thread, so its memory starts out near it
fn make_thread_data(shared: Arc<SharedData>, worker_threads: &[WorkerThread]) -> Vec<SearchData> {
	std::thread::scope(|scope| -> Vec<SearchData> {
		let handles = worker_threads
			.iter()
			.enumerate()
			.map(|(index, worker)| {
				let (tx, rx) = std::sync::mpsc::channel();
				let shared = Arc::clone(&shared);
				let join_handle = scope.spawn_into(
					move || {
						tx.send(Box::new(SearchData::for_thread(shared, index)))
							.unwrap();
					},
					worker,
				);
				(rx, join_handle)
			})
			.collect::<Vec<_>>();

		let mut thread_data: Vec<SearchData> = Vec::with_capacity(handles.len());
		for (rx, handle) in handles {
			let td = rx.recv().unwrap();
			thread_data.push(*td);
			handle.join();
		}

		thread_data
	})
}

#[cfg(target_arch = "wasm32")]
pub use wasm::worker_loop;

#[cfg(target_arch = "wasm32")]
mod wasm {
	use super::WorkReceiver;
	use std::collections::VecDeque;
	use std::sync::atomic::{AtomicUsize, Ordering};
	use std::sync::{Condvar, Mutex};

	/// Room in the node counter; engine.js never starts more
	pub const MAX_WORKERS: usize = 256;

	/// Worker channels made by `make_worker_thread` that no Web Worker has taken yet
	static WAITING: Mutex<VecDeque<WorkReceiver>> = Mutex::new(VecDeque::new());
	static HANDED_OUT: Condvar = Condvar::new();
	static WORKERS: AtomicUsize = AtomicUsize::new(0);

	pub fn workers() -> usize {
		WORKERS.load(Ordering::Relaxed)
	}

	pub(super) fn hand_out(receiver: WorkReceiver) {
		WAITING.lock().unwrap().push_back(receiver);
		HANDED_OUT.notify_one();
	}

	/// A Web Worker's whole life: be a pool worker whenever the pool needs one. Never returns. `on_ready`
	/// runs once the worker counts towards `available_threads`.
	pub fn worker_loop(on_ready: impl FnOnce()) -> ! {
		WORKERS.fetch_add(1, Ordering::Relaxed);
		on_ready();
		loop {
			let receiver = {
				let mut waiting = WAITING.lock().unwrap();
				loop {
					match waiting.pop_front() {
						Some(receiver) => break receiver,
						None => waiting = HANDED_OUT.wait(waiting).unwrap(),
					}
				}
			};
			receiver.run();
		}
	}
}
