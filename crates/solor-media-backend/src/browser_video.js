export function observe_video(video, event, frame) {
    const owner = {
        video, event, frame, context: null,
        retainFrame: typeof VideoFrame === "function",
        request: null, lastFrame: null, revision: 0, step: false,
        lastWidth: 0, lastHeight: 0,
        failed: false, stopped: false, gain: 1,
    };
    const handlers = {
        loadedmetadata: () => event("timeline", ""),
        durationchange: () => event("timeline", ""),
        progress: () => {
            if (video.readyState >= video.HAVE_METADATA) event("timeline", "");
        },
        loadeddata: () => {
            capture(owner, video.currentTime);
            reportPause(owner);
        },
        seeked: () => {
            capture(owner, video.currentTime);
            schedule(owner);
            reportPause(owner);
        },
        canplay: () => event("ready", ""),
        playing: () => {
            event("ready", "");
            if (!owner.step) event("playing", "");
            schedule(owner);
        },
        pause: () => {
            cancelFrame(owner);
            reportPause(owner);
        },
        ended: () => {
            cancelFrame(owner);
            endStep(owner);
            event("ended", "");
        },
        waiting: () => event("waiting", ""),
        error: () => fail(owner, video.error
            ? `Browser video error ${video.error.code}: ${video.error.message}`
            : "Browser video failed"),
    };
    for (const [name, handler] of Object.entries(handlers)) video.addEventListener(name, handler);
    owner.handlers = handlers;
    return owner;
}

function capture(owner, time) {
    const { video, frame } = owner;
    if (!frame || owner.failed || video.seeking || video.readyState < video.HAVE_CURRENT_DATA) return;
    const { videoWidth: width, videoHeight: height } = video;
    if (width === 0 || height === 0) return;
    if (owner.lastFrame === time && owner.lastWidth === width && owner.lastHeight === height) return;
    try {
        frame(time, width, height, snapshot(owner, time, width, height));
        owner.lastFrame = time;
        owner.lastWidth = width;
        owner.lastHeight = height;
        if (owner.step) video_pause(owner, false);
    } catch (error) {
        fail(owner, `Browser video frame: ${error.message}`);
    }
}

function snapshot(owner, time, width, height) {
    if (owner.retainFrame) {
        try {
            // The decoder may recycle its current image after this callback.
            return new VideoFrame(owner.video, { timestamp: Math.round(time * 1e6) });
        } catch {
            owner.retainFrame = false;
        }
    }
    owner.context ??= document.createElement("canvas").getContext("2d", {
        willReadFrequently: true, alpha: false,
    });
    if (!owner.context) throw new Error("Browser video requires a 2D canvas context");
    const { canvas } = owner.context;
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    owner.context.drawImage(owner.video, 0, 0);
    return owner.context.getImageData(0, 0, width, height).data;
}

function schedule(owner) {
    const { video } = owner;
    if (!owner.frame || owner.failed || video.paused || video.ended || owner.request !== null) return;
    if (typeof video.requestVideoFrameCallback === "function") {
        owner.request = video.requestVideoFrameCallback((_, frame) => {
            owner.request = null;
            capture(owner, frame.mediaTime);
            schedule(owner);
        });
    } else {
        owner.request = requestAnimationFrame(() => {
            owner.request = null;
            capture(owner, video.currentTime);
            schedule(owner);
        });
    }
}

function cancelFrame(owner) {
    if (owner.request === null) return;
    if (typeof owner.video.requestVideoFrameCallback === "function") {
        owner.video.cancelVideoFrameCallback(owner.request);
    } else {
        cancelAnimationFrame(owner.request);
    }
    owner.request = null;
}

function reportPause(owner) {
    if (owner.event && owner.video.paused && !owner.video.ended && !owner.stopped) {
        owner.event("paused", "");
    }
}

function endStep(owner) {
    owner.step = false;
    owner.video.muted = owner.gain === 0;
}

function fail(owner, detail) {
    if (owner.failed) return;
    owner.failed = true;
    video_pause(owner, false);
    owner.event?.("error", detail);
}

export function video_play(owner, step) {
    const { video } = owner;
    if (step && video.ended) return;
    const revision = ++owner.revision;
    owner.stopped = false;
    owner.step = step;
    video.muted = step || owner.gain === 0;
    video.play().catch(error => {
        if (!owner.event || revision !== owner.revision) return;
        endStep(owner);
        if (error.name === "NotAllowedError" || error.name === "AbortError") {
            reportPause(owner);
        } else {
            fail(owner, `Browser video playback: ${error.message}`);
        }
    });
    schedule(owner);
}

export function video_pause(owner, stopped) {
    ++owner.revision;
    owner.stopped ||= stopped;
    owner.video.pause();
    cancelFrame(owner);
    endStep(owner);
    if (stopped) owner.video.currentTime = 0;
    reportPause(owner);
}

export function video_seek(owner, position, preview) {
    if (owner.step) video_pause(owner, false);
    owner.stopped = false;
    owner.lastFrame = null;
    if (preview && typeof owner.video.fastSeek === "function") {
        owner.video.fastSeek(position);
    } else {
        owner.video.currentTime = position;
    }
}

export function video_rate(owner, rate) {
    owner.video.playbackRate = rate;
}

export function video_volume(owner, gain) {
    owner.gain = gain;
    owner.video.volume = gain;
    owner.video.muted = owner.step || gain === 0;
}

export function close_video(owner) {
    owner.event = null;
    owner.frame = null;
    cancelFrame(owner);
    const { video } = owner;
    for (const [name, handler] of Object.entries(owner.handlers)) video.removeEventListener(name, handler);
    video.pause();
    video.removeAttribute("src");
    video.load();
    owner.context = null;
}

function waitForVideo(video, events, ready, signal) {
    return new Promise((resolve, reject) => {
        const cleanup = () => {
            for (const event of events) video.removeEventListener(event, check);
            video.removeEventListener("error", check);
            signal.removeEventListener("abort", check);
        };
        function check() {
            if (signal.aborted || video.error) {
                cleanup();
                reject(signal.aborted ? signal.reason : new Error(video.error.message || "Video decoding failed"));
            } else if (ready()) {
                cleanup();
                resolve();
            }
        }
        for (const event of events) video.addEventListener(event, check);
        video.addEventListener("error", check);
        signal.addEventListener("abort", check);
        check();
    });
}

const extractionContexts = new WeakMap();

export async function extract_video_frame(video, seconds, preview, signal) {
    await waitForVideo(video, ["loadedmetadata"], () => video.readyState >= video.HAVE_METADATA, signal);
    if (!video.videoWidth || !video.videoHeight) throw new Error("Source has no video track");
    if (seconds >= video.duration) throw new RangeError("Requested time is past the last video frame");
    if (video.seeking || video.currentTime !== seconds) {
        if (preview && typeof video.fastSeek === "function") video.fastSeek(seconds);
        else video.currentTime = seconds;
    }
    await waitForVideo(video, ["seeked", "loadeddata", "canplay", "timeupdate"],
        () => !video.seeking && video.readyState >= video.HAVE_CURRENT_DATA, signal);
    signal.throwIfAborted();
    const owner = extractionContexts.get(video) ?? { video, retainFrame: false };
    extractionContexts.set(video, owner);
    return snapshot(owner, seconds, video.videoWidth, video.videoHeight);
}
