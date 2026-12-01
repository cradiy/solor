let decoder;

export function imageWorkerAvailable() {
    return typeof Worker === "function" && typeof globalThis.__solorImageWorkerUrl === "string";
}

// Rust admits one request at a time and cancels it before releasing the slot.
export function startImageDecode(bytes) {
    let cancel = () => {};
    const result = new Promise((resolve, reject) => {
        try {
            decoder ??= new Worker(globalThis.__solorImageWorkerUrl, { type: "module" });
        } catch (error) {
            console.warn("Solor image worker unavailable:", error);
            resolve(null);
            return;
        }
        const worker = decoder;
        const finish = () => {
            worker.onmessage = null;
            worker.onerror = null;
            worker.onmessageerror = null;
            cancel = () => {};
        };
        const stop = () => {
            finish();
            worker.terminate();
            decoder = undefined;
            resolve(null);
        };
        const unavailable = error => {
            console.warn("Solor image worker unavailable:", error);
            stop();
        };
        cancel = stop;
        worker.onmessage = ({ data }) => {
            if ("unavailable" in data) {
                unavailable(data.unavailable);
            } else {
                finish();
                if ("error" in data) reject(data.error);
                else resolve(data.image);
            }
        };
        worker.onerror = event => {
            event.preventDefault();
            unavailable(event.message);
        };
        worker.onmessageerror = unavailable;
        try {
            worker.postMessage(bytes, [bytes.buffer]);
        } catch (error) {
            unavailable(error);
        }
    });
    return { result, cancel: () => cancel() };
}
