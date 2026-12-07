// Imported by the wasm module, so it runs in whichever worker called it
export function emit(isError, line) {
	self.postMessage({ type: "line", error: isError, line });
}

export function now() {
	// performance.now() alone counts from each worker's own start; the search hands Instants between threads
	return performance.timeOrigin + performance.now();
}

export function workerReady() {
	self.postMessage({ type: "ready" });
}
