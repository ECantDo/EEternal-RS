# EEternalRS in the browser

The engine compiled to WebAssembly, with multi-threaded (Lazy SMP) search on Web Workers.

```
./build.sh          # -> www/pkg (nightly + rust-src, wasm-bindgen-cli 0.2.129)
www/serve.py        # http://localhost:8099, the demo page
```

## How it fits together

The threading is laid out like Reckless's, natively and on wasm alike: a persistent thread pool (`threads.rs`,
one worker per search thread, searches sent to them as scoped closures) and a UCI main loop that blocks for a
whole search while a listener answers `stop` / `isready` / `quit` (`uci::listen`).

- `src/lib.rs` (this crate) is the JS-facing wrapper, one export per worker role: `start_uci` + `command(line)`
  for the listener, `engine_main` for the main loop, `search_worker` for each pool worker. `js/host.js` is
  what the engine calls back into: printing a line (`postMessage` from whichever worker printed it) and the clock.
- `www/engine.js` starts the listener, the search workers, then the main loop, all instantiating the same module
  on one shared `WebAssembly.Memory`. `Engine.start({ threads, onLine })`, then `send("go ...")`.
- In the engine: `platform.rs` (output + clock hooks, `outln!`/`errln!`), `threads.rs` (natively each pool
  worker is a std thread; on wasm `make_worker_thread` hands the worker's channel to an idle Web Worker in
  `worker_loop`), and the `simd128` NNUE backend (bit-identical to AVX2: same bench node count).


## Hosting

Shared memory needs a cross-origin isolated page, so whatever serves `www/` must send

```
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
```

and `.wasm` as `application/wasm`. Every search thread is a worker, so `Threads` can't go above the
number of workers `Engine.start` made (default `navigator.hardwareConcurrency`). Memory tops out at
1 GiB, so Hash does at 512 MB.

## Numbers (lab machine, 24 threads, 2026-10-26, already under load)

| | bench nodes | bench nps |
|---|---|---|
| native AVX2, big net | 3579665 | ~1.2M |
| wasm simd128, big net | 3579665 | 777k |
| wasm simd128, small net | 3374139 | 1.02M |

Only the main thread searches for now (Lazy SMP is still to come, see the TODO in `ThreadPool::execute_searches`),
so the demo's thread-scaling table shows about 1x until then. With the earlier test version of Lazy SMP it scaled
to 9.7x nps at 16 threads in the browser.
