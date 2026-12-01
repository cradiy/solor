const exportsByName = Object.create(null);
const pages = new Map();

export async function preparePage(name) {
    const load = pages.get(name);
    if (!load) throw `Unknown page ${name}`;
    try {
        return await load();
    } catch (error) {
        throw String(error);
    }
}

function moduleLoader(filename, dependencies) {
    const url = new URL(filename, import.meta.url);
    let loading;
    return () => {
        loading ??= (async () => {
            await Promise.all(dependencies.map(load => load()));
            const main = initSync();
            const response = await fetch(url, { cache: "no-cache" });
            if (!response.ok) {
                throw new Error(`${filename} returned HTTP ${response.status}`);
            }
            const imports = {
                env: { memory: main.memory },
                __wasm_split: { ...main, ...exportsByName },
            };
            const { instance } = await WebAssembly.instantiateStreaming(response, imports);
            Object.assign(exportsByName, instance.exports);
            return main;
        })().catch(error => {
            loading = undefined;
            throw error;
        });
        return loading;
    };
}

function registerPage(name, entryName, load) {
    pages.set(name, async () => {
        const main = await load();
        const entry = main[entryName];
        if (typeof entry !== "function") throw new Error(`Missing entry for page ${name}`);
        return entry;
    });
}
