const mountedVideos = new WeakMap();

export function create_video_layers(canvas) {
    return { canvas, host: null, entries: [], position: null, reposition: null };
}

function isSupported(canvas, style) {
    if (style.backgroundImage !== "none" || style.backgroundColor !== "rgba(0, 0, 0, 0)"
        || style.display === "none" || style.visibility !== "visible"
        || ["Top", "Right", "Bottom", "Left"].some(side =>
            parseFloat(style["border" + side + "Width"]) || parseFloat(style["padding" + side]))) {
        return false;
    }
    const view = canvas.ownerDocument.defaultView;
    for (let node = canvas; node; node = node.parentElement) {
        const css = node === canvas ? style : view.getComputedStyle(node);
        if (css.transform !== "none" || css.perspective !== "none" || css.filter !== "none"
            || (css.backdropFilter && css.backdropFilter !== "none")
            || (css.clipPath && css.clipPath !== "none") || (css.maskImage && css.maskImage !== "none")
            || (css.translate && css.translate !== "none")
            || (css.rotate && css.rotate !== "none") || (css.scale && css.scale !== "none")
            || css.contain !== "none" || css.willChange !== "auto"
            || css.opacity !== "1" || css.mixBlendMode !== "normal"
            || (node !== canvas && node !== canvas.ownerDocument.body
                && node !== canvas.ownerDocument.documentElement
                && (css.overflowX !== "visible" || css.overflowY !== "visible"))) {
            return false;
        }
    }
    return true;
}

export function sync_video_layers(owner, layers) {
    const { canvas } = owner;
    const document = canvas.ownerDocument;
    const view = document.defaultView;
    const parent = canvas.parentNode;
    const style = view?.getComputedStyle(canvas);
    if (!parent || !canvas.isConnected || !style || !isSupported(canvas, style)
        || layers.some(([video]) => {
            const mounted = mountedVideos.get(video);
            return video.ownerDocument !== document || !video.hasAttribute("src")
                || (mounted ? mounted !== owner : video.isConnected);
        })) {
        clear_video_layers(owner);
        return false;
    }
    if (!owner.host) {
        const host = document.createElement("div");
        host.setAttribute("aria-hidden", "true");
        host.style.cssText = "position:fixed;pointer-events:none;overflow:hidden;";
        if (style.position === "static") {
            owner.position = [canvas.style.getPropertyValue("position"),
                canvas.style.getPropertyPriority("position")];
            canvas.style.setProperty("position", "relative", owner.position[1]);
            if (view.getComputedStyle(canvas).position === "static") {
                canvas.style.setProperty("position", ...owner.position);
                owner.position = null;
                return false;
            }
        }
        parent.insertBefore(host, canvas);
        owner.host = host;
        owner.reposition = () => {
            const rect = canvas.getBoundingClientRect();
            Object.assign(host.style, { left: rect.left + "px", top: rect.top + "px",
                width: rect.width + "px", height: rect.height + "px" });
        };
        view.addEventListener("scroll", owner.reposition, true);
        view.addEventListener("resize", owner.reposition);
    }
    const { host } = owner;
    if (host.parentNode !== parent || host.nextSibling !== canvas) parent.insertBefore(host, canvas);
    host.style.zIndex = style.zIndex;
    owner.reposition();

    const unused = new Map(owner.entries.map(entry => [entry.video, entry]));
    owner.entries = layers.map(([video, left, top, width, height, x, y, w, h], index) => {
        let entry = unused.get(video);
        unused.delete(video);
        if (!entry) {
            const clip = document.createElement("div");
            clip.style.cssText = "position:absolute;overflow:hidden;pointer-events:none;";
            video.style.cssText = "position:absolute;object-fit:fill;display:block;pointer-events:none;";
            video.tabIndex = -1;
            clip.append(video);
            mountedVideos.set(video, owner);
            entry = { clip, video };
        }
        const { clip } = entry;
        if (host.children[index] !== clip) host.insertBefore(clip, host.children[index] ?? null);
        Object.assign(clip.style, {left: left + "px", top: top + "px", width: width + "px", height: height + "px"});
        Object.assign(video.style, {left: x + "px", top: y + "px", width: w + "px", height: h + "px"});
        return entry;
    });
    for (const { clip, video } of unused.values()) {
        detach_video(owner, clip, video);
        clip.remove();
    }
    return true;
}

export function clear_video_layers(owner) {
    const { canvas, host, position, reposition } = owner;
    if (!host) return;
    const view = canvas.ownerDocument.defaultView;
    view?.removeEventListener("scroll", reposition, true);
    view?.removeEventListener("resize", reposition);
    for (const { clip, video } of owner.entries) {
        detach_video(owner, clip, video);
    }
    host.remove();
    if (position && canvas.style.position === "relative") {
        canvas.style.setProperty("position", ...position);
    }
    Object.assign(owner, { host: null, entries: [], position: null, reposition: null });
}
function detach_video(owner, clip, video) {
    if (mountedVideos.get(video) === owner) mountedVideos.delete(video);
    if (video.parentNode === clip) video.remove();
}
