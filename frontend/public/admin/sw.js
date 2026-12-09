// Lakeview Stay admin service worker: shows push notifications and opens the right page.
// Scope: /admin (allowed by the Service-Worker-Allowed header). It does not cache pages (the admin always needs live data).

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("push", (event) => {
  let data = {};
  try {
    data = event.data ? event.data.json() : {};
  } catch {
    data = { title: "Lakeview Stay", body: event.data ? event.data.text() : "" };
  }
  const url = typeof data.url === "string" && data.url.startsWith("/admin") ? data.url : "/admin";
  event.waitUntil(
    self.registration.showNotification(data.title || "Lakeview Stay", {
      body: data.body || "",
      tag: data.tag ? `${data.tag}:${url}` : undefined,
      renotify: Boolean(data.tag),
      icon: "/admin/icon-192.png",
      badge: "/admin/badge-96.png",
      data: { url },
    }).then(() => self.clients.matchAll({ type: "window", includeUncontrolled: true }))
      .then((list) => list.forEach((c) => c.postMessage({ type: "push", url }))),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const url = (event.notification.data && event.notification.data.url) || "/admin";
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((list) => {
      for (const c of list) {
        if (new URL(c.url).pathname.startsWith("/admin") && "focus" in c) {
          // navigate() only works on windows this worker controls; otherwise open a new one
          return c.focus().then(() => c.navigate(url)).catch(() => self.clients.openWindow(url));
        }
      }
      return self.clients.openWindow(url);
    }),
  );
});
