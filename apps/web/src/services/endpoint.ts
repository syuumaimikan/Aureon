/**
 * Where the API lives.
 *
 * The same bundle runs in four places, and each finds the backend differently:
 *
 * | Shipping shape | Backend |
 * |---|---|
 * | Desktop / Android app | Embedded server on an ephemeral port, asked for over the Tauri bridge |
 * | Single executable | Same origin — the binary serves both UI and API |
 * | `npm run dev` | `http://localhost:8080`, a separately-run server |
 * | Custom deploy | Whatever `VITE_API_BASE_URL` says |
 *
 * Resolution is async and memoised: the Tauri bridge is a promise, and every
 * caller wants the same answer.
 */

/** Tauri v2 injects this before any app code runs. */
interface TauriWindow {
  __TAURI_INTERNALS__?: {
    invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
  };
}

export function isNativeApp(): boolean {
  return (
    typeof window !== "undefined" &&
    (window as unknown as TauriWindow).__TAURI_INTERNALS__ !== undefined
  );
}

/** Key the Android build uses to remember a user-entered server address. */
const REMOTE_ENDPOINT_KEY = "aureon.remote-endpoint";

/** A server address the user typed in, if any. */
export function storedRemoteEndpoint(): string | null {
  try {
    return window.localStorage.getItem(REMOTE_ENDPOINT_KEY);
  } catch {
    // Private browsing and some WebViews throw on localStorage access.
    return null;
  }
}

export function storeRemoteEndpoint(url: string | null): void {
  try {
    if (url === null || url.trim() === "") {
      window.localStorage.removeItem(REMOTE_ENDPOINT_KEY);
    } else {
      window.localStorage.setItem(REMOTE_ENDPOINT_KEY, normalize(url));
    }
  } catch {
    // Nothing to do — the caller falls back to the default endpoint.
  }
}

function normalize(url: string): string {
  const trimmed = url.trim().replace(/\/+$/, "");
  if (!trimmed) {
    return trimmed;
  }
  // A bare host is far easier to type on a phone than a full URL.
  return /^https?:\/\//i.test(trimmed) ? trimmed : `http://${trimmed}`;
}

async function resolve(): Promise<string> {
  // 1. An explicit build-time override always wins.
  const configured = import.meta.env.VITE_API_BASE_URL;
  if (configured) {
    return normalize(configured);
  }

  // 2. Inside the desktop or Android app, the server picked its own port.
  if (isNativeApp()) {
    const stored = storedRemoteEndpoint();
    if (stored) {
      return stored;
    }
    try {
      const internals = (window as unknown as TauriWindow).__TAURI_INTERNALS__;
      const url = await internals?.invoke("api_base_url");
      if (typeof url === "string" && url.length > 0) {
        return normalize(url);
      }
    } catch {
      // Fall through: a mobile build with no embedded server lands here, and
      // the settings screen lets the user point at their own instance.
    }
  }

  // 3. A dev server on :3000 is not the API; the API runs separately.
  if (import.meta.env.DEV) {
    return "http://localhost:8080";
  }

  // 4. A production bundle is served by the API binary itself.
  return window.location.origin;
}

/**
 * Whether this build must ask the user where the server is.
 *
 * True only inside a native app that has no backend of its own and no address
 * stored yet — the Android case. Desktop embeds its server, and the browser
 * builds always have a sensible default.
 */
export async function needsServerAddress(): Promise<boolean> {
  if (!isNativeApp() || import.meta.env.VITE_API_BASE_URL) {
    return false;
  }
  if (storedRemoteEndpoint()) {
    return false;
  }

  try {
    const internals = (window as unknown as TauriWindow).__TAURI_INTERNALS__;
    const embedded = await internals?.invoke("has_embedded_server");
    if (embedded === true) {
      return false;
    }
    // No embedded server: usable only once the user supplies an address.
    const url = await internals?.invoke("api_base_url");
    return typeof url !== "string" || url.length === 0;
  } catch {
    return true;
  }
}

let pending: Promise<string> | null = null;

/** The API base URL, resolved once and reused. */
export function apiBaseUrl(): Promise<string> {
  if (!pending) {
    pending = resolve();
  }
  return pending;
}

/** Forget the cached answer, after the user changes the server address. */
export function resetApiBaseUrl(): void {
  pending = null;
}

/** Build a websocket URL against the resolved endpoint. */
export async function websocketUrl(path: string, search: string): Promise<string> {
  const base = await apiBaseUrl();
  const wsBase = base.replace(/^http/i, "ws");
  return `${wsBase}${path}${search ? `?${search}` : ""}`;
}
