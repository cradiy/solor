async function withBookmarks(mode, operation) {
    const database = await new Promise((resolve, reject) => {
        const request = indexedDB.open("solor-file-bookmarks", 1);
        request.onupgradeneeded = () => request.result.createObjectStore("files");
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
    try {
        return await new Promise((resolve, reject) => {
            const transaction = database.transaction("files", mode);
            const request = operation(transaction.objectStore("files"));
            transaction.oncomplete = () => resolve(request.result);
            transaction.onabort = () => reject(transaction.error);
        });
    } finally {
        database.close();
    }
}

export async function storeFileBookmark(file) {
    const id = crypto.randomUUID();
    await withBookmarks("readwrite", files => files.add(file, id));
    return id;
}

export async function restoreFileBookmark(id) {
    const file = await withBookmarks("readonly", files => files.get(id));
    if (!file) throw new DOMException("File bookmark was not found", "NotFoundError");
    const options = { mode: "readwrite" };
    if (await file.queryPermission(options) !== "granted"
        && await file.requestPermission(options) !== "granted") {
        throw new DOMException("Write access to the bookmarked file was denied", "NotAllowedError");
    }
    return file;
}

export async function releaseFileBookmark(id) {
    await withBookmarks("readwrite", files => files.delete(id));
}
