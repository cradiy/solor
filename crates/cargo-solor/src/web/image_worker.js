import init, { decode } from "./solor_image_decoder.js";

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
        const image = decode(data);
        self.postMessage({ image }, image[3].map(frame => frame[1].buffer));
    } catch (error) {
        self.postMessage({ error: String(error) });
    }
};
