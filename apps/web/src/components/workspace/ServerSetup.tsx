import React, { useState } from "react";

import { Logo } from "../Logo";
import { resetApiBaseUrl, storeRemoteEndpoint } from "../../services/endpoint";

interface ServerSetupProps {
  labels: {
    title: string;
    intro: string;
    address: string;
    placeholder: string;
    connect: string;
    connecting: string;
    hint: string;
    unreachable: string;
    wrongService: string;
  };
  onConnected: () => void;
}

/**
 * Server address entry for builds with no backend of their own.
 *
 * The Android app does not embed the server — a phone should not be running a
 * model runtime and a database driver — so it asks where one is. The address is
 * verified before it is stored: an app that accepts an unreachable host and
 * then shows an empty chart is far harder to debug than one that says the host
 * did not answer.
 */
export const ServerSetup: React.FC<ServerSetupProps> = ({
  labels,
  onConnected,
}) => {
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    const candidate = address.trim();
    if (!candidate || busy) {
      return;
    }

    setBusy(true);
    setError(null);

    const normalized = /^https?:\/\//i.test(candidate)
      ? candidate.replace(/\/+$/, "")
      : `http://${candidate.replace(/\/+$/, "")}`;

    try {
      // A short timeout: a typo'd host on a mobile network can otherwise hang
      // for a minute before the fetch gives up.
      const controller = new AbortController();
      const timer = window.setTimeout(() => controller.abort(), 6000);
      const response = await fetch(`${normalized}/api/v1/health`, {
        signal: controller.signal,
      });
      window.clearTimeout(timer);

      if (!response.ok) {
        setError(labels.unreachable);
        return;
      }

      // Confirm it is actually Aureon, not just something that returns 200.
      const body = (await response.json()) as { name?: string };
      if (typeof body.name !== "string" || !body.name.includes("Aureon")) {
        setError(labels.wrongService);
        return;
      }

      storeRemoteEndpoint(normalized);
      resetApiBaseUrl();
      onConnected();
    } catch {
      setError(labels.unreachable);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="server-setup">
      <form className="server-setup__card" onSubmit={submit}>
        <Logo size={52} />
        <h1>{labels.title}</h1>
        <p className="muted">{labels.intro}</p>

        <label className="field">
          <span>{labels.address}</span>
          <input
            value={address}
            onChange={(event) => setAddress(event.target.value)}
            placeholder={labels.placeholder}
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            inputMode="url"
          />
        </label>

        <button
          type="submit"
          className="primary-button primary-button--buy"
          disabled={busy || address.trim() === ""}
        >
          {busy ? labels.connecting : labels.connect}
        </button>

        {error && <p className="feedback feedback--error">{error}</p>}
        <p className="muted small">{labels.hint}</p>
      </form>
    </div>
  );
};
