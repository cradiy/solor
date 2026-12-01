export async function pickFileForEdit(filters) {
    if (typeof window.showOpenFilePicker !== "function"
        || typeof globalThis.FileSystemFileHandle?.prototype.createWritable !== "function"
        || typeof globalThis.FileSystemFileHandle?.prototype.requestPermission !== "function") {
        throw new DOMException("Browser writable file selection is unavailable", "NotSupportedError");
    }
    const types = filters.map(([description, extensions]) => ({
        description,
        accept: { "application/octet-stream": extensions },
    }));
    let file;
    try {
        [file] = await window.showOpenFilePicker({ types });
    } catch (error) {
        if (error.name === "AbortError") return null;
        throw error;
    }
    if (await file.requestPermission({ mode: "readwrite" }) !== "granted") {
        throw new DOMException("Write access to the selected file was denied", "NotAllowedError");
    }
    return file;
}

export async function pickSaveFile(suggestedName) {
    if (typeof window.showSaveFilePicker !== "function"
        || typeof globalThis.FileSystemFileHandle?.prototype.createWritable !== "function") {
        throw new DOMException("Browser save selection is unavailable", "NotSupportedError");
    }
    try {
        return await window.showSaveFilePicker({ suggestedName });
    } catch (error) {
        if (error.name === "AbortError") return null;
        throw error;
    }
}

export async function openPickedWriter(file, append, signal) {
    signal.throwIfAborted();
    let exclusive = false;
    const stream = await file.createWritable({
        keepExistingData: append,
        get mode() {
            exclusive = true;
            return "exclusive";
        },
    });
    try {
        if (append) {
            // A staged copy and its append offset must be taken under the same file lock.
            if (!exclusive) {
                throw new DOMException("Append requires exclusive browser writers", "NotSupportedError");
            }
            const { size } = await file.getFile();
            if (size !== 0) await stream.seek(size);
        }
        signal.throwIfAborted();
        signal.addEventListener("abort", () => {
            void stream.abort().catch(() => {});
        }, { once: true });
        return stream;
    } catch (error) {
        await stream.abort().catch(() => {});
        throw error;
    }
}
