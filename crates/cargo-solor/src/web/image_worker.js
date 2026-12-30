import init, * as codec from "./__DECODER__.js";

let loading;
self.onmessage = async ({ data }) => {
    try {
        loading ??= init();
        await loading;
    } catch (error) {
        self.postMessage({ unavailable: String(error) });
        return;
    }
    try {
        if (data instanceof Uint8Array) {
            const image = codec.decode(data);
            self.postMessage({ image }, image[3].map(frame => frame[1].buffer));
        } else {
            const image = codec.rasterize(data.source, data.crop, data.mask);
            self.postMessage({ image }, [image.buffer]);
        }
    } catch (error) {
        self.postMessage({ error: String(error) });
    }
};
