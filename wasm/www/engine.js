// EEternalRS as a UCI engine in the browser:
//
//   const engine = await Engine.start({ threads: 8, onLine: line => console.log(line) });
//   engine.send("position startpos");
//   engine.send("go movetime 1000");
//
// `threads` Web Workers search, one listens for UCI commands (answering `stop`/`isready` at once) and one
// runs the UCI main loop, which is busy for whole searches. They share one WebAssembly.Memory, which needs a
// cross-origin isolated page: serve it with `Cross-Origin-Opener-Policy: same-origin` and
// `Cross-Origin-Embedder-Policy: require-corp` (see serve.py).
const WASM_URL = new URL("./pkg/eeternal_wasm_bg.wasm", import.meta.url);

// Shadow stack per search thread. Nothing guards it on wasm (an overflow silently corrupts the heap), and a
// 255-ply search needs well under 1 MiB, so this is plenty.
const SEARCH_STACK = 4 << 20;
// The engine's node counter has room for this many (threads.rs MAX_WORKERS)
const MAX_THREADS = 256;
// The build's own memory (pkg/eeternal_wasm.js: `initial`), for when `maxMemoryMiB` makes the memory here
const INITIAL_PAGES = 280;
const PAGE = 64 << 10;

export class Engine {
	/**
	 * Starts the workers. `threads` (default: every core) is the most `setoption name Threads` will allow.
	 * `maxMemoryMiB` lowers the shared memory's ceiling from the build's 1 GiB: browsers reserve all of it up front,
	 * which phones and iPads refuse. Hash and every thread's stack have to fit under it.
	 */
	static async start({ threads = navigator.hardwareConcurrency || 4, maxMemoryMiB = null, onLine = () => {} } = {}) {
		if (!globalThis.crossOriginIsolated) {
			throw new Error("SharedArrayBuffer is unavailable: the page needs COOP/COEP headers");
		}
		const module = await WebAssembly.compileStreaming(fetch(WASM_URL));
		const engine = new Engine(onLine);

		const uci = engine.#spawn();
		const ceiling = maxMemoryMiB
			? new WebAssembly.Memory({ initial: INITIAL_PAGES, maximum: Math.ceil((maxMemoryMiB << 20) / PAGE), shared: true })
			: undefined;
		const { memory } = await engine.#ready(uci, { role: "uci", module, memory: ceiling });
		engine.#uci = uci;

		// The search workers before the main loop: its thread pool takes one straight away
		const searchers = Array.from({ length: Math.min(threads, MAX_THREADS) }, () => engine.#spawn());
		await Promise.all(searchers.map((w) => engine.#ready(w, { role: "search", module, memory, stackSize: SEARCH_STACK })));
		await engine.#ready(engine.#spawn(), { role: "main", module, memory, stackSize: SEARCH_STACK });
		engine.maxThreads = searchers.length;
		return engine;
	}

	#uci = null;
	#workers = [];
	#waiters = [];

	constructor(onLine) {
		this.onLine = onLine;
	}

	/** Sends one UCI command */
	send(command) {
		this.#uci.postMessage(command);
	}

	/** Sends `command` and resolves with the first line `done(line)` accepts (e.g. "bestmove", "readyok") */
	ask(command, done) {
		const answer = new Promise((resolve) => this.#waiters.push({ done, resolve }));
		this.send(command);
		return answer;
	}

	terminate() {
		this.#workers.forEach((w) => w.terminate());
		this.#workers = [];
	}

	#spawn() {
		// Written out in full (not a const) so bundlers like Vite see the worker and bundle it
		const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
		worker.addEventListener("message", ({ data }) => {
			if (data.type !== "line") return;
			this.onLine(data.line, data.error);
			this.#waiters = this.#waiters.filter((w) => !(w.done(data.line) && (w.resolve(data.line), true)));
		});
		worker.addEventListener("error", (e) => this.onLine(`worker error: ${e.message}`, true));
		this.#workers.push(worker);
		return worker;
	}

	#ready(worker, init) {
		return new Promise((resolve) => {
			const onReady = ({ data }) => {
				if (data.type !== "ready") return;
				worker.removeEventListener("message", onReady);
				resolve(data);
			};
			worker.addEventListener("message", onReady);
			worker.postMessage(init);
		});
	}
}
