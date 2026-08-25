import React, { useCallback, useEffect, useState } from "react";

import {
  PushStatus,
  status as pushStatus,
  subscribe,
  unsubscribe,
  watchForResubscribe,
} from "../../services/push";

interface PushToggleProps {
  signedIn: boolean;
  labels: Record<string, string>;
}

/**
 * Turning notifications on for this device.
 *
 * The permission prompt only ever follows a click. Browsers ignore a request
 * that did not come from a user gesture, and one that appears unprompted is
 * the fastest way to get notifications blocked permanently — after which there
 * is nothing the app can do to ask again.
 *
 * Each reason for "no notifications" is reported separately, because the fix
 * differs: an unsupported browser, a deployment with no key, a denied
 * permission, and a device that has simply not been registered yet are four
 * different problems.
 */
export const PushToggle: React.FC<PushToggleProps> = ({ signedIn, labels }) => {
  const [state, setState] = useState<PushStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(() => {
    if (!signedIn) {
      setState(null);
      return;
    }
    pushStatus()
      .then(setState)
      .catch(() => setState(null));
  }, [signedIn]);

  useEffect(refresh, [refresh]);

  // A push service can rotate a subscription without the user doing anything;
  // the service worker tells the page, and the page re-registers.
  useEffect(() => {
    if (!signedIn) return;
    return watchForResubscribe(() => {
      subscribe().then(setState).catch(() => undefined);
    });
  }, [signedIn]);

  if (!signedIn || !state) return null;

  const act = async (run: () => Promise<PushStatus>) => {
    setBusy(true);
    setError(null);
    try {
      setState(await run());
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  };

  if (state.state === "unsupported") {
    return <p className="muted small">{labels.unsupported}</p>;
  }

  if (state.state === "not_configured") {
    return <p className="muted small">{labels.notConfigured}</p>;
  }

  if (state.state === "denied") {
    // Nothing the app can do from here: once denied, only the browser's own
    // site settings can undo it, so say that rather than offering a button
    // that would do nothing.
    return <p className="muted small">{labels.denied}</p>;
  }

  return (
    <div className="push-toggle">
      {state.state === "subscribed" ? (
        <>
          <button
            type="button"
            className="chip chip--active"
            onClick={() => act(unsubscribe)}
            disabled={busy}
          >
            {busy ? labels.working : labels.turnOff}
          </button>
          <span className="muted small">
            {labels.activeOn} {state.devices}
          </span>
        </>
      ) : (
        <>
          <button
            type="button"
            className="chip"
            onClick={() => act(subscribe)}
            disabled={busy}
          >
            {busy ? labels.working : labels.turnOn}
          </button>
          <span className="muted small">{labels.hint}</span>
        </>
      )}
      {error && <p className="down small">{error}</p>}
    </div>
  );
};
