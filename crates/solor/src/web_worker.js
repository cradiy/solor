const bitmap = {};
const svg = {};

export function imageWorkerAvailable() {
    return typeof Worker === "function" && typeof globalThis.__solorImageWorkerUrl === "string";
}

export function svgWorkerAvailable() {
    return !svg.disabled && typeof Worker === "function" && typeof globalThis.__solorSvgWorkerUrl === "string";
}

export function startImageDecode(bytes) {
    const data = bytes.slice();
    return send(bitmap, globalThis.__solorImageWorkerUrl, data, [data.buffer]);
}

export function startSvgRaster(bytes, reuse, region, mask) {
    const source = reuse && svg.worker ? new Uint8Array() : bytes.slice();
    const crop = region.slice();
    return send(svg, globalThis.__solorSvgWorkerUrl, { source, crop, mask }, [source.buffer, crop.buffer]);
}

function send(client, url, message, transfer) {
    clearTimeout(client.idle);
    let cancel = () => {};
    const result = new Promise((resolve, reject) => {
        try {
            client.worker ??= new Worker(url, { type: "module" });
        } catch (error) {
            client.disabled = true;
            console.warn("Solor image worker unavailable:", error);
            resolve(null);
            return;
        }
        const worker = client.worker;
        const finish = () => {
            worker.onmessage = null;
            worker.onerror = null;
            worker.onmessageerror = null;
            cancel = () => {};
        };
        const stop = () => {
            finish();
            worker.terminate();
            client.worker = undefined;
            resolve(null);
        };
        const unavailable = error => {
            client.disabled = true;
            console.warn("Solor image worker unavailable:", error);
            stop();
        };
        cancel = stop;
        worker.onmessage = ({ data }) => {
            if ("unavailable" in data) {
                unavailable(data.unavailable);
            } else {
                finish();
                // Drop the parsed document and its Wasm heap after a zoom session.
                if (client === svg) {
                    client.idle = setTimeout(() => {
                        worker.terminate();
                        client.worker = undefined;
                    }, 30000);
                }
                if ("error" in data) reject(data.error);
                else resolve(data.image);
            }
        };
        worker.onerror = event => {
            event.preventDefault();
            unavailable(event.message || "Could not load worker module");
        };
        worker.onmessageerror = unavailable;
        try {
            worker.postMessage(message, transfer);
        } catch (error) {
            unavailable(error);
        }
    });
    return { result, cancel: () => cancel() };
}
