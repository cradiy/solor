let active = null;

export function open_session(command) {
    const session = globalThis.navigator?.mediaSession;
    if (!session || typeof globalThis.MediaMetadata !== "function") {
        throw new Error("Browser Media Session API is unavailable");
    }
    if (active) {
        throw new Error("A Solor media session is already active in this document");
    }
    active = { session, command, actions: new Set(), metadata: null, coverUrl: null };
    return active;
}

export function set_metadata(owner, title, artist, album, cover, mime) {
    const objectUrl = cover instanceof Uint8Array
        ? URL.createObjectURL(new Blob([cover], { type: mime }))
        : null;
    const src = objectUrl ?? cover;
    const artwork = src ? [{ src, type: mime }] : [];
    try {
        const metadata = new MediaMetadata({ title, artist, album, artwork });
        owner.session.metadata = metadata;
        owner.metadata = metadata;
    } catch (error) {
        if (objectUrl) URL.revokeObjectURL(objectUrl);
        throw error;
    }
    if (owner.coverUrl) URL.revokeObjectURL(owner.coverUrl);
    owner.coverUrl = objectUrl;
}

export function clear_metadata(owner) {
    if (owner.session.metadata === owner.metadata) owner.session.metadata = null;
    owner.metadata = null;
    if (owner.coverUrl) URL.revokeObjectURL(owner.coverUrl);
    owner.coverUrl = null;
}

export function set_actions(owner, actions) {
    if (!owner.session.setActionHandler) return;
    for (const action of owner.actions) {
        if (!actions.includes(action)) {
            owner.session.setActionHandler(action, null);
            owner.actions.delete(action);
        }
    }
    for (const action of actions) {
        if (owner.actions.has(action)) continue;
        try {
            owner.session.setActionHandler(action, details => {
                owner.command?.(action, details?.seekTime ?? details?.seekOffset);
            });
            owner.actions.add(action);
        } catch (error) {
            if (error.name !== "NotSupportedError") throw error;
        }
    }
}

export function set_playback_state(owner, state) {
    owner.session.playbackState = state;
}

export function set_position(owner, duration, position, playbackRate) {
    if (!owner.session.setPositionState) return;
    if (duration == null) owner.session.setPositionState();
    else owner.session.setPositionState({ duration, position, playbackRate });
}

export function close_session(owner) {
    if (active !== owner) return;
    active = null;
    owner.command = null;
    try {
        clear_metadata(owner);
        set_actions(owner, []);
        set_playback_state(owner, "none");
        set_position(owner);
    } catch (error) {
        console.warn("Could not release browser media session", error);
    }
}
