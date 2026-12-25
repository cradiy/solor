export async function connect_notifications(app, name, icon, script) {
    if (!globalThis.isSecureContext || !globalThis.Notification) {
        throw new Error("Notifications require browser support and a secure context");
    }
    const center = { app, name, icon, pages: new Map(), registration: null, listener: null };
    if (script == null) return center;
    if (!navigator.serviceWorker) throw new Error("Service workers are unavailable");
    if (!script.trim()) throw new Error("Empty notification worker URL");
    const registration = await navigator.serviceWorker.register(script);
    const worker = registration.installing || registration.waiting || registration.active;
    if (!worker) throw new Error("No notification worker");
    if (worker.state !== "activated") {
        await new Promise((resolve, reject) => {
            const changed = () => {
                if (worker.state === "activated") resolve();
                else if (worker.state === "redundant") reject(new Error("Notification worker failed"));
                else if (worker.state === "installed" && registration.active) resolve();
                else return;
                worker.removeEventListener("statechange", changed);
            };
            worker.addEventListener("statechange", changed);
            changed();
        });
    }
    center.registration = registration;
    return center;
}

// The worker writes the click before focusing a tab or opening a new one.
async function drain(center) {
    const cache = await caches.open("solor-notifications:" + JSON.stringify([center.registration.scope, center.app]));
    for (const key of await cache.keys()) {
        const response = await cache.match(key);
        if (!response) continue;
        const { url, id, action } = await response.json();
        if (url !== location.href) continue;
        if (!center.callback) return;
        if (!await cache.delete(key)) continue;
        if (!center.callback || url !== location.href) {
            await cache.put(key, new Response(JSON.stringify({ url, id, action })));
            return;
        }
        center.callback("activated", id, action);
    }
}

export function listen_notifications(center, callback) {
    center.callback = callback;
    if (!center.registration) return 0;
    const read = () => drain(center).catch(error => console.error("Notification response", error));
    center.listener = event => {
        if (event.source !== center.registration.active || event.data?.solorNotifications !== center.app) return;
        if (event.data.closed) center.callback?.("closed", event.data.closed, "dismissed");
        else read();
    };
    navigator.serviceWorker.addEventListener("message", center.listener);
    read();
    return Notification.maxActions || 0;
}

export function notification_permission() {
    return Notification.permission;
}

export function ask_notifications() {
    return Notification.permission === "default" ? Notification.requestPermission() : Promise.resolve(Notification.permission);
}

function detach(notification) {
    notification.onclick = notification.onclose = notification.onerror = null;
}

export async function post_notification(center, id, title, body, icon, buttons, silent) {
    if (Notification.permission !== "granted") throw new Error("Notification permission required");
    const tag = JSON.stringify([center.app, id]);
    const options = {
        body, tag, silent,
        icon: icon || center.icon
            || document.querySelector('link[rel~="icon" i][href]')?.href
            || document.querySelector('link[rel~="apple-touch-icon" i][href]')?.href
            || new URL("/favicon.ico", location.href).href,
    };
    const prefix = center.name + " · ";
    if (title !== center.name && !title.startsWith(prefix)) title = prefix + title;
    if (center.registration) {
        options.data = { solorNotifications: center.app, id, url: location.href };
        options.actions = [];
        for (let i = 0; i < buttons.length; i += 2) {
            options.actions.push({ action: buttons[i], title: buttons[i + 1] });
        }
        await center.registration.showNotification(title, options);
        return;
    }
    const item = new Notification(title, options);
    const previous = center.pages.get(id);
    if (previous) {
        detach(previous);
        previous.close();
    }
    center.pages.set(id, item);
    item.onclick = () => {
        window.focus();
        center.callback?.("activated", id, "");
    };
    const finish = (kind, message) => {
        if (center.pages.get(id) !== item) return;
        center.pages.delete(id);
        detach(item);
        center.callback?.(kind, id, message);
    };
    item.onclose = () => finish("closed", "");
    item.onerror = () => finish("failed", "Browser rejected notification");
}

export async function withdraw_notification(center, id) {
    if (center.registration) {
        const tag = JSON.stringify([center.app, id]);
        for (const item of await center.registration.getNotifications({ tag })) item.close();
    } else {
        const item = center.pages.get(id);
        if (!item) return;
        center.pages.delete(id);
        detach(item);
        item.close();
    }
}

export function disconnect_notifications(center) {
    center.callback = null;
    if (center.listener) navigator.serviceWorker.removeEventListener("message", center.listener);
    for (const item of center.pages.values()) detach(item);
    center.pages.clear();
}
