// Register this script directly or import it from the application's service worker.
self.addEventListener("notificationclick", event => {
    const data = event.notification.data;
    if (!data?.solorNotifications) return;
    event.notification.close();
    event.waitUntil((async () => {
        const url = new URL(data.url);
        if (url.origin !== self.location.origin) return;
        const app = data.solorNotifications;
        const cache = await caches.open("solor-notifications:" + JSON.stringify([self.registration.scope, app]));
        // A replacement can reuse the notification ID while a previous click is pending.
        const key = new URL("response-" + crypto.randomUUID(), self.registration.scope);
        const response = { url: url.href, id: data.id, action: event.action || "" };
        await cache.put(key, new Response(JSON.stringify(response)));
        const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
        const client = windows.find(tab => tab.url === url.href);
        if (client) {
            client.postMessage({ solorNotifications: app });
            await client.focus();
        } else {
            await self.clients.openWindow(url.href);
        }
    })());
});

self.addEventListener("notificationclose", event => {
    const data = event.notification.data;
    if (!data?.solorNotifications) return;
    event.waitUntil((async () => {
        const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
        for (const client of windows) {
            if (client.url === data.url) {
                client.postMessage({ solorNotifications: data.solorNotifications, closed: data.id });
            }
        }
    })());
});
