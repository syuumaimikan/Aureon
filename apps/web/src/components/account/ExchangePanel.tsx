import React, { useCallback, useEffect, useState } from "react";

import {
  connectExchange,
  disconnectExchange,
  listConnections,
  listVenues,
  syncExchange,
  type Connection,
  type SyncResult,
  type Venue,
} from "../../services/exchange";

export interface ExchangePanelLabels {
  title: string;
  intro: string;
  readOnlyWarning: string;
  signInRequired: string;
  exchange: string;
  label: string;
  labelHint: string;
  apiKey: string;
  apiSecret: string;
  passphrase: string;
  connect: string;
  connecting: string;
  connected: string;
  none: string;
  sync: string;
  syncing: string;
  disconnect: string;
  confirmDisconnect: string;
  lastSynced: string;
  never: string;
  permissions: string;
  getKey: string;
  syncedSummary: string;
  skippedTitle: string;
  transactionsKept: string;
}

interface Props {
  signedIn: boolean;
  locale: string;
  labels: ExchangePanelLabels;
  /** Bumped so the crypto figures reload once a sync adds rows. */
  onSynced: () => void;
}

/**
 * Connect an exchange with a read-only API key.
 *
 * The form asks for a key and never shows one again: what comes back is a
 * masked preview. That is a property of the API rather than of this
 * component — there is no field in the response that could carry a secret.
 */
export const ExchangePanel: React.FC<Props> = ({
  signedIn,
  locale,
  labels,
  onSynced,
}) => {
  const [venues, setVenues] = useState<Venue[]>([]);
  const [connections, setConnections] = useState<Connection[]>([]);
  const [exchange, setExchange] = useState("");
  const [label, setLabel] = useState("");
  const [key, setKey] = useState("");
  const [secret, setSecret] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [busy, setBusy] = useState(false);
  const [syncing, setSyncing] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<SyncResult | null>(null);

  const reload = useCallback(async () => {
    if (!signedIn) return;
    try {
      setConnections(await listConnections());
    } catch (caught) {
      setError(String(caught instanceof Error ? caught.message : caught));
    }
  }, [signedIn]);

  useEffect(() => {
    listVenues()
      .then((list) => {
        setVenues(list);
        setExchange((current) => current || (list[0]?.id ?? ""));
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const selected = venues.find((venue) => venue.id === exchange) ?? null;

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await connectExchange({
        exchange,
        label: label.trim() || undefined,
        key: key.trim(),
        secret: secret.trim(),
        passphrase: passphrase.trim() || undefined,
      });
      // Cleared immediately on success: there is no reason for a secret to sit
      // in a form field after it has been stored.
      setKey("");
      setSecret("");
      setPassphrase("");
      setLabel("");
      await reload();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  const runSync = async (connection: Connection) => {
    const id = `${connection.exchange}/${connection.label}`;
    setSyncing(id);
    setError(null);
    setResult(null);
    try {
      const outcome = await syncExchange(connection.exchange, connection.label);
      setResult(outcome);
      if (outcome.added > 0) onSynced();
      await reload();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setSyncing(null);
    }
  };

  const remove = async (connection: Connection) => {
    if (!window.confirm(labels.confirmDisconnect)) return;
    setError(null);
    try {
      await disconnectExchange(connection.exchange, connection.label);
      await reload();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    }
  };

  if (!signedIn) {
    return (
      <section className="panel">
        <h2 className="panel__title">{labels.title}</h2>
        <p className="muted">{labels.signInRequired}</p>
      </section>
    );
  }

  return (
    <section className="panel">
      <h2 className="panel__title">{labels.title}</h2>
      <p className="muted small">{labels.intro}</p>
      <p className="feedback feedback--warn">{labels.readOnlyWarning}</p>

      <form className="form" onSubmit={submit}>
        <label className="field">
          <span>{labels.exchange}</span>
          <select
            value={exchange}
            onChange={(event) => setExchange(event.target.value)}
          >
            {venues.map((venue) => (
              <option key={venue.id} value={venue.id}>
                {venue.label}
              </option>
            ))}
          </select>
        </label>

        {selected && (
          <a
            className="muted small"
            href={selected.key_help_url}
            target="_blank"
            rel="noreferrer noopener"
          >
            {labels.getKey}
          </a>
        )}

        <label className="field">
          <span>{labels.label}</span>
          <input
            value={label}
            placeholder={selected?.label ?? ""}
            onChange={(event) => setLabel(event.target.value)}
          />
          <span className="muted small">{labels.labelHint}</span>
        </label>

        <label className="field">
          <span>{labels.apiKey}</span>
          <input
            value={key}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setKey(event.target.value)}
            required
          />
        </label>

        <label className="field">
          <span>{labels.apiSecret}</span>
          {/* A password field, so it is not left on screen in a screenshot or
              a screen share -- both of which happen with trading software. */}
          <input
            type="password"
            value={secret}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setSecret(event.target.value)}
            required
          />
        </label>

        {selected?.needs_passphrase && (
          <label className="field">
            <span>{labels.passphrase}</span>
            <input
              type="password"
              value={passphrase}
              autoComplete="off"
              onChange={(event) => setPassphrase(event.target.value)}
            />
          </label>
        )}

        <button type="submit" className="button" disabled={busy || !exchange}>
          {busy ? labels.connecting : labels.connect}
        </button>
      </form>

      {error && <p className="feedback feedback--error">{error}</p>}

      {result && (
        <div className="feedback">
          <p>
            {labels.syncedSummary
              .replace("{fetched}", String(result.fetched))
              .replace("{added}", String(result.added))}
          </p>
          {result.skipped.length > 0 && (
            <>
              <p className="small">{labels.skippedTitle}</p>
              <ul className="small muted">
                {result.skipped.map((entry, index) => (
                  <li key={index}>{entry}</li>
                ))}
              </ul>
            </>
          )}
        </div>
      )}

      <h3 className="panel__subtitle">{labels.connected}</h3>
      {connections.length === 0 ? (
        <p className="muted">{labels.none}</p>
      ) : (
        <ul className="connection-list">
          {connections.map((connection) => {
            const id = `${connection.exchange}/${connection.label}`;
            return (
              <li key={id} className="connection">
                <div className="connection__head">
                  <strong>{connection.label}</strong>
                  <span className="mono muted small">
                    {connection.key_preview}
                  </span>
                </div>
                <p className="muted small">
                  {labels.lastSynced}:{" "}
                  {connection.last_synced_at
                    ? new Date(connection.last_synced_at).toLocaleString(locale)
                    : labels.never}
                  {connection.permissions &&
                    ` · ${labels.permissions}: ${connection.permissions}`}
                </p>
                <div className="connection__actions">
                  <button
                    type="button"
                    className="chip"
                    disabled={syncing !== null}
                    onClick={() => void runSync(connection)}
                  >
                    {syncing === id ? labels.syncing : labels.sync}
                  </button>
                  <button
                    type="button"
                    className="chip chip--danger"
                    onClick={() => void remove(connection)}
                  >
                    {labels.disconnect}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      <p className="muted small">{labels.transactionsKept}</p>
    </section>
  );
};
