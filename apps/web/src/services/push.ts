/**
 * Turning browser notification permission into a server-side subscription.
 *
 * Three things have to line up, and any one of them missing means no
 * notifications: the browser must support push, the user must grant
 * permission, and the deployment must have a VAPID key. They are reported
 * separately because the fix is different for each, and "notifications aren't
 * working" is otherwise impossible to act on.
 */

import { apiBaseUrl } from "./endpoint";

const TOKEN_KEY = "aureon.session-token";

export type PushState =
  | "unsupported"
  | "not_configured"
  | "denied"
  | "prompt"
  | "subscribed";

export interface PushStatus {
  state: PushState;
  /** How many devices this account has registered. */
  devices: number;
}

/** Whether this browser can do Web Push at all. */
export function isSupported(): boolean {
  return (
    "serviceWorker" in navigator &&
    "PushManager" in window &&
    "Notification" in window
  );
}

async function authed(path: string, init: RequestInit = {}) {
  const base = await apiBaseUrl();
  const token = localStorage.getItem(TOKEN_KEY);
  return fetch(`${base}${path}`, {
    ...init,
    headers: {
      "content-type": "application/json",
      "x-aureon-device": deviceLabel(),
      ...(token ? { authorization: `Bearer ${token}` } : {}),
      ...((init.headers as Record<string, string>) ?? {}),
    },
  });
}

function deviceLabel(): string {
  const agent = navigator.userAgent;
  if (/Android/i.test(agent)) return "Android device";
  if (/iPhone|iPad/i.test(agent)) return "iOS device";
  if (/Windows/i.test(agent)) return "Windows PC";
  if (/Macintosh/i.test(agent)) return "Mac";
  if (/Linux/i.test(agent)) return "Linux PC";
  return "Browser";
}

/** The server's VAPID public key, or `null` when push is not configured. */
export async function serverKey(): Promise<string | null> {
  const base = await apiBaseUrl();
  const response = await fetch(`${base}/api/v1/push/key`);
  if (!response.ok) return null;
  const body = (await response.json()) as { enabled: boolean; public_key: string };
  return body.enabled && body.public_key ? body.public_key : null;
}

/**
 * Base64url to the `Uint8Array` `applicationServerKey` requires.
 *
 * `atob` needs standard base64 with padding; VAPID keys are base64url without
 * it, so both differences have to be undone or the browser rejects the key
 * with a message that does not mention encoding.
 */
function decodeKey(base64url: string): Uint8Array<ArrayBuffer> {
  const padded = base64url
    .replace(/-/g, "+")
    .replace(/_/g, "/")
    .padEnd(base64url.length + ((4 - (base64url.length % 4)) % 4), "=");
  const raw = atob(padded);
  // Backed by a plain ArrayBuffer rather than `Uint8Array.from`, whose result
  // is typed as possibly SharedArrayBuffer-backed and is therefore not a valid
  // `applicationServerKey`.
  const bytes = new Uint8Array(new ArrayBuffer(raw.length));
  for (let index = 0; index < raw.length; index += 1) {
    bytes[index] = raw.charCodeAt(index);
  }
  return bytes;
}

/** Base64url, for sending a subscription key back to the server. */
function encodeKey(buffer: ArrayBuffer | null): string {
  if (!buffer) return "";
  const bytes = new Uint8Array(buffer);
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** Register the service worker. Idempotent — the browser reuses it. */
export async function register(): Promise<ServiceWorkerRegistration | null> {
  if (!isSupported()) return null;
  try {
    return await navigator.serviceWorker.register("/sw.js");
  } catch {
    return null;
  }
}

/** What is currently true, without prompting for anything. */
export async function status(): Promise<PushStatus> {
  if (!isSupported()) return { state: "unsupported", devices: 0 };

  const key = await serverKey();
  if (!key) return { state: "not_configured", devices: 0 };

  if (Notification.permission === "denied") {
    return { state: "denied", devices: 0 };
  }

  let devices = 0;
  try {
    const response = await authed("/api/v1/push/devices");
    if (response.ok) {
      const body = (await response.json()) as { devices: unknown[] };
      devices = body.devices.length;
    }
  } catch {
    devices = 0;
  }

  const registration = await navigator.serviceWorker.getRegistration();
  const existing = await registration?.pushManager.getSubscription();

  // Both halves must agree: a browser subscription the server does not know
  // about receives nothing, and a server row whose browser subscription is
  // gone is a dead endpoint. Only both together count as subscribed.
  return {
    state: existing && devices > 0 ? "subscribed" : "prompt",
    devices,
  };
}

/**
 * Ask for permission and register this device.
 *
 * Only ever called from a click. Browsers ignore a permission request that did
 * not come from a user gesture, and one that appears unprompted is the fastest
 * way to have notifications blocked permanently.
 */
export async function subscribe(): Promise<PushStatus> {
  if (!isSupported()) return { state: "unsupported", devices: 0 };

  const key = await serverKey();
  if (!key) return { state: "not_configured", devices: 0 };

  const permission = await Notification.requestPermission();
  if (permission !== "granted") {
    return { state: permission === "denied" ? "denied" : "prompt", devices: 0 };
  }

  const registration = (await register()) ?? (await navigator.serviceWorker.ready);

  // `userVisibleOnly` is required by every browser that implements push: a
  // subscription that could deliver silently would be a tracking channel.
  const subscription = await registration.pushManager.subscribe({
    userVisibleOnly: true,
    applicationServerKey: decodeKey(key),
  });

  const response = await authed("/api/v1/push/subscribe", {
    method: "POST",
    body: JSON.stringify({
      endpoint: subscription.endpoint,
      p256dh: encodeKey(subscription.getKey("p256dh")),
      auth: encodeKey(subscription.getKey("auth")),
    }),
  });

  if (!response.ok) {
    // The server would never be able to reach this subscription, so leaving it
    // in the browser would show the user as subscribed while nothing arrives.
    await subscription.unsubscribe();
    const body = await response.json().catch(() => null);
    throw new Error(body?.message ?? `subscribe failed with ${response.status}`);
  }

  return { state: "subscribed", devices: 1 };
}

/** Stop notifications on this device. */
export async function unsubscribe(): Promise<PushStatus> {
  if (!isSupported()) return { state: "unsupported", devices: 0 };

  const registration = await navigator.serviceWorker.getRegistration();
  const subscription = await registration?.pushManager.getSubscription();

  if (subscription) {
    // Told to the server first: if the browser end went first and the request
    // then failed, the server would keep pushing to a dead endpoint.
    await authed("/api/v1/push/unsubscribe", {
      method: "POST",
      body: JSON.stringify({ endpoint: subscription.endpoint }),
    }).catch(() => undefined);
    await subscription.unsubscribe();
  }

  return { state: "prompt", devices: 0 };
}

/**
 * Re-register when the push service rotates a subscription behind our back.
 *
 * The service worker cannot do this itself — it has no session token — so it
 * asks the page.
 */
export function watchForResubscribe(onNeeded: () => void): () => void {
  if (!isSupported()) return () => undefined;

  const handler = (event: MessageEvent) => {
    if (event.data?.type === "aureon:resubscribe") onNeeded();
  };
  navigator.serviceWorker.addEventListener("message", handler);
  return () => navigator.serviceWorker.removeEventListener("message", handler);
}
