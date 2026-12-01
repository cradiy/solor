export async function storageRoot() {
    if (!globalThis.navigator?.storage?.getDirectory) {
        throw new DOMException("Origin-private storage requires a secure browser context", "NotSupportedError");
    }
    return navigator.storage.getDirectory();
}

export function storageCanMutate() {
    return typeof globalThis.navigator?.locks?.request === "function";
}

export function storageCanWrite() {
    return storageCanMutate()
        && typeof globalThis.FileSystemFileHandle?.prototype.createWritable === "function";
}

export async function pickDirectoryForEdit() {
    if (typeof window.showDirectoryPicker !== "function" || !storageCanWrite()) {
        throw new DOMException("Browser writable directory selection is unavailable", "NotSupportedError");
    }
    try {
        return await window.showDirectoryPicker({ mode: "readwrite" });
    } catch (error) {
        if (error.name === "AbortError") return null;
        throw error;
    }
}

function lockManager() {
    if (!storageCanMutate()) {
        throw new DOMException("Browser storage mutations require Web Locks", "NotSupportedError");
    }
    return navigator.locks;
}

export async function createStorageFile(directory, name, key) {
    await lockManager().request(key, async () => {
        try {
            await directory.getFileHandle(name);
        } catch (error) {
            if (error.name === "NotFoundError") {
                await directory.getFileHandle(name, { create: true });
                return;
            }
            if (error.name !== "TypeMismatchError") throw error;
        }
        throw new DOMException("An entry already exists at this path", "AlreadyExistsError");
    });
}

export async function deleteStorageFile(directory, name, key) {
    await lockManager().request(key, async () => {
        await directory.getFileHandle(name);
        await directory.removeEntry(name);
    });
}

export function prepareSelectedFile(directory, name, key, create) {
    if (!create) return directory.getFileHandle(name);
    return lockManager().request(key, () => directory.getFileHandle(name, { create: true }));
}

export async function openStorageWriter(directory, name, key, append, existingOnly, signal) {
    return new Promise((resolve, reject) => {
        lockManager().request(key, { signal }, async () => {
            let stream;
            try {
                const file = await directory.getFileHandle(name, { create: !existingOnly });
                signal.throwIfAborted();
                const offset = append ? (await file.getFile()).size : 0;
                signal.throwIfAborted();
                stream = await file.createWritable({ keepExistingData: append });
                if (offset !== 0) await stream.seek(offset);
                signal.throwIfAborted();
                const released = new Promise(done => signal.addEventListener("abort", done, { once: true }));
                resolve(stream);
                await released;
            } finally {
                // Keep the lock until any pending staged output has been discarded.
                if (stream) await stream.abort().catch(() => {});
            }
        }).catch(reject);
    });
}
