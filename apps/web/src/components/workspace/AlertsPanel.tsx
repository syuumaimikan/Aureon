import React, { useCallback, useEffect, useState } from "react";

import type { ContentLanguage } from "../../i18n";
import { PushToggle } from "./PushToggle";

import {
  Alert,
  listAlerts,
  markAlertRead,
  markAllAlertsRead,
  scanAlerts,
} from "../../services/account";

interface AlertsPanelProps {
  signedIn: boolean;
  /** Content language for the server, not the UI language. */
  language: ContentLanguage;
  pushLabels: Record<string, string>;
  labels: {
    title: string;
    empty: string;
    signedOut: string;
    scan: string;
    scanning: string;
    markAllRead: string;
    unread: string;
    scanned: string;
    nothingRaised: string;
  };
  locale: string;
  onSelectSymbol: (
    symbol: string,
    assetClass: string,
    exchange: string | null,
  ) => void;
}

function relativeTime(timestamp: string, locale: string): string {
  const minutes = Math.round(
    (new Date(timestamp).getTime() - Date.now()) / 60000,
  );
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  if (Math.abs(minutes) < 60) return formatter.format(minutes, "minute");
  if (Math.abs(minutes) < 60 * 24) {
    return formatter.format(Math.round(minutes / 60), "hour");
  }
  return formatter.format(Math.round(minutes / (60 * 24)), "day");
}

/** Direction, so the colour and arrow agree with the number. */
function isUp(alert: Alert): boolean {
  return alert.kind === "price_surge" || alert.kind === "forecast_bullish";
}

/**
 * The notification inbox.
 *
 * Polls on a slow interval rather than pushing: the alert sweep itself is the
 * expensive part, and a browser tab checking every half minute is far cheaper
 * than a socket kept open per device. A manual scan is offered for when
 * someone wants an answer now.
 */
export const AlertsPanel: React.FC<AlertsPanelProps> = ({
  signedIn,
  language,
  labels,
  pushLabels,
  locale,
  onSelectSymbol,
}) => {
  const [alerts, setAlerts] = useState<Alert[]>([]);
  const [unread, setUnread] = useState(0);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!signedIn) return;
    try {
      const response = await listAlerts();
      setAlerts(response.alerts);
      setUnread(response.unread_count);
    } catch {
      // A failed poll is not worth interrupting the user for; the next one
      // will either succeed or the auth layer will sign them out.
    }
  }, [signedIn]);

  useEffect(() => {
    void load();
    if (!signedIn) return;

    const handle = window.setInterval(() => {
      if (!document.hidden) void load();
    }, 30_000);
    return () => window.clearInterval(handle);
  }, [load, signedIn]);

  const runScan = async () => {
    setBusy(true);
    setNote(null);
    try {
      const result = await scanAlerts();
      setNote(
        result.raised > 0
          ? `${labels.scanned} ${result.scanned} · +${result.raised}`
          : `${labels.scanned} ${result.scanned} · ${labels.nothingRaised}`,
      );
      await load();
    } catch {
      setNote(null);
    } finally {
      setBusy(false);
    }
  };

  const readAll = async () => {
    await markAllAlertsRead();
    await load();
  };

  const open = async (alert: Alert) => {
    if (!alert.read) {
      await markAlertRead(alert.id);
      setAlerts((current) =>
        current.map((entry) =>
          entry.id === alert.id ? { ...entry, read: true } : entry,
        ),
      );
      setUnread((count) => Math.max(0, count - 1));
    }
    onSelectSymbol(
      alert.instrument.symbol,
      alert.instrument.asset_class,
      alert.instrument.exchange ?? null,
    );
  };

  if (!signedIn) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted small">{labels.signedOut}</p>
      </section>
    );
  }

  return (
    <section className="panel alerts-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        {unread > 0 && (
          <span className="badge badge--unread">
            {unread} {labels.unread}
          </span>
        )}
      </header>

      <div className="alerts-panel__actions">
        <button
          type="button"
          className="chip"
          onClick={runScan}
          disabled={busy}
        >
          {busy ? labels.scanning : labels.scan}
        </button>
        {unread > 0 && (
          <button type="button" className="chip" onClick={readAll}>
            {labels.markAllRead}
          </button>
        )}
      </div>

      <PushToggle signedIn={signedIn} labels={pushLabels} />

      {note && <p className="muted small">{note}</p>}

      {alerts.length === 0 ? (
        <p className="muted small">{labels.empty}</p>
      ) : (
        <ul className="alert-list">
          {alerts.map((alert) => (
            <li key={alert.id}>
              <button
                type="button"
                className={`alert-item alert-item--${alert.severity} ${
                  alert.read ? "" : "alert-item--unread"
                }`}
                onClick={() => open(alert)}
              >
                <span className="alert-item__head">
                  <span className={isUp(alert) ? "up" : "down"}>
                    {isUp(alert) ? "▲" : "▼"}
                  </span>
                  <span className="alert-item__title">
                    {language === "ja" ? alert.title_ja : alert.title_en}
                  </span>
                </span>
                <span className="alert-item__body">
                  {language === "ja" ? alert.body_ja : alert.body_en}
                </span>
                <span className="alert-item__meta">
                  {alert.instrument.symbol} ·{" "}
                  {relativeTime(alert.triggered_at, locale)}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
};
