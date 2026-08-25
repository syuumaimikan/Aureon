/*
 * Aureon's service worker.
 *
 * Its only job is notifications. There is deliberately no caching here: a
 * cached quote, forecast or balance is a wrong one, and a trading app showing
 * yesterday's price because it was offline is worse than showing nothing. The
 * network is the source of truth for everything Aureon displays.
 */

// Take over immediately rather than waiting for every tab to close. A user who
// just granted notification permission expects the next alert to arrive, not
// the one after their next restart.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("push", (event) => {
  if (!event.data) return;

  let payload;
  try {
    payload = event.data.json();
  } catch {
    // A push with an unreadable body still means *something* happened, and
    // silently dropping it would hide a real alert behind a formatting bug.
    payload = { title: "Aureon", body: event.data.text() };
  }

  event.waitUntil(
    self.registration.showNotification(payload.title || "Aureon", {
      body: payload.body || "",
      icon: "/favicon.svg",
      badge: "/favicon.svg",
      // Notifications sharing a tag replace each other, so a symbol that moves
      // repeatedly leaves one notification rather than ten.
      tag: payload.tag || undefined,
      // With a tag set, `renotify` is what makes a replacement still alert the
      // user rather than updating silently. A price move is worth knowing
      // about each time it happens.
      renotify: Boolean(payload.tag),
      data: { url: payload.url || "/" },
      timestamp: Date.now(),
    }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const target = event.notification.data?.url || "/";

  event.waitUntil(
    (async () => {
      const clients = await self.clients.matchAll({
        type: "window",
        includeUncontrolled: true,
      });

      // Focus an open tab and navigate it, rather than opening a second copy
      // of the workspace beside the one already running.
      for (const client of clients) {
        if ("focus" in client) {
          await client.focus();
          if ("navigate" in client) {
            try {
              await client.navigate(target);
            } catch {
              // Cross-origin or a client that refuses navigation: focusing it
              // is still better than a duplicate window.
            }
          }
          return;
        }
      }

      if (self.clients.openWindow) {
        await self.clients.openWindow(target);
      }
    })(),
  );
});

/*
 * A push service may rotate a subscription without the user doing anything.
 * The old endpoint stops working at that moment, so the page is told to
 * re-register; without this a device goes quiet and nothing reports why.
 */
self.addEventListener("pushsubscriptionchange", (event) => {
  event.waitUntil(
    (async () => {
      const clients = await self.clients.matchAll({ includeUncontrolled: true });
      for (const client of clients) {
        client.postMessage({ type: "aureon:resubscribe" });
      }
    })(),
  );
});
