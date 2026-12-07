// One engine thread, in one of three roles (see src/lib.rs): "uci" makes the shared memory and listens,
// "main" runs the UCI main loop, "search" is a thread pool worker. The last two never return.
import initWasm, * as wasm from "./pkg/eeternal_wasm.js";

self.onmessage = async ({ data }) => {
	if (data.role === "uci") {
		const exports = await initWasm({ module_or_path: data.module, memory: data.memory });
		wasm.start_uci();
		self.onmessage = ({ data }) => wasm.command(data);
		self.postMessage({ type: "ready", memory: exports.memory });
		return;
	}

	await initWasm({ module_or_path: data.module, memory: data.memory, thread_stack_size: data.stackSize });
	if (data.role === "main") {
		self.postMessage({ type: "ready" });
		wasm.engine_main();
	} else {
		wasm.search_worker(); // posts "ready" itself
	}
};
