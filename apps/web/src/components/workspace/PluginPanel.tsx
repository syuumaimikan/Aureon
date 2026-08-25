import React, { useCallback, useEffect, useMemo, useState } from "react";

import {
  InstalledPlugin,
  PluginCapabilities,
  PluginReview,
  exportPlugin,
  installPlugin,
  listPlugins,
  reviewPlugin,
  uninstallPlugin,
} from "../../services/account";

interface PluginPanelProps {
  signedIn: boolean;
  labels: {
    title: string;
    hint: string;
    signInFirst: string;
    installed: string;
    none: string;
    import: string;
    importHint: string;
    chooseFile: string;
    review: string;
    reviewing: string;
    install: string;
    installing: string;
    cancel: string;
    uninstall: string;
    uninstalled: string;
    canDo: string;
    trades: string;
    buys: string;
    sells: string;
    maxPosition: string;
    riskGate: string;
    marketHours: string;
    noStopLoss: string;
    on: string;
    off: string;
    warnings: string;
    problems: string;
    arrivesOff: string;
    bots: string;
    by: string;
    exportTitle: string;
    exportHint: string;
    exportName: string;
    exportId: string;
    exportAction: string;
    exporting: string;
    copied: string;
    copy: string;
    download: string;
  };
  /** Called after an install or uninstall so the bot list can reload. */
  onChanged?: () => void;
}

/** A capability summary, rendered as plain statements rather than a badge. */
const CapabilityList: React.FC<{
  capabilities: PluginCapabilities;
  labels: PluginPanelProps["labels"];
}> = ({ capabilities, labels }) => (
  <ul className="capability-list">
    <li>
      {labels.trades}: {capabilities.symbols.join(", ") || "—"}
    </li>
    <li>
      {capabilities.can_buy ? labels.buys : ""}
      {capabilities.can_buy && capabilities.can_sell ? " · " : ""}
      {capabilities.can_sell ? labels.sells : ""}
    </li>
    <li>
      {labels.maxPosition}{" "}
      {(capabilities.max_position_fraction * 100).toFixed(0)}%
    </li>
    <li className={capabilities.respects_risk_engine ? "up" : "down"}>
      {labels.riskGate}{" "}
      {capabilities.respects_risk_engine ? labels.on : labels.off}
    </li>
    <li className={capabilities.only_when_market_open ? "" : "down"}>
      {labels.marketHours}{" "}
      {capabilities.only_when_market_open ? labels.on : labels.off}
    </li>
    {capabilities.without_stop_loss.length > 0 && (
      <li className="down">
        {labels.noStopLoss}: {capabilities.without_stop_loss.join(", ")}
      </li>
    )}
  </ul>
);

/**
 * Installing and sharing rule bundles.
 *
 * A plugin carries trading rules, not code, so nothing here can execute
 * anything the strategy engine does not already do. It can still place orders,
 * which is why a bundle is reviewed and its capabilities shown *before* the
 * install button appears — and why every installed bot arrives switched off.
 */
export const PluginPanel: React.FC<PluginPanelProps> = ({
  signedIn,
  labels,
  onChanged,
}) => {
  const [installed, setInstalled] = useState<InstalledPlugin[]>([]);
  const [pending, setPending] = useState<unknown | null>(null);
  const [review, setReview] = useState<PluginReview | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [exportName, setExportName] = useState("");
  const [exportId, setExportId] = useState("");
  const [exported, setExported] = useState<string | null>(null);

  const reload = useCallback(() => {
    if (!signedIn) {
      setInstalled([]);
      return;
    }
    listPlugins()
      .then((response) => setInstalled(response.installed))
      .catch(() => setInstalled([]));
  }, [signedIn]);

  useEffect(reload, [reload]);

  const onFile = async (event: React.ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // Reset so choosing the same file twice still fires a change event.
    event.target.value = "";
    if (!file) return;

    setMessage(null);
    setBusy(true);
    try {
      const manifest = JSON.parse(await file.text());
      setPending(manifest);
      setReview(await reviewPlugin(manifest));
    } catch (error) {
      setPending(null);
      setReview(null);
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const confirmInstall = async () => {
    if (!pending) return;
    setBusy(true);
    setMessage(null);
    try {
      const result = await installPlugin(pending);
      setMessage(
        `${result.plugin.name} · ${result.strategies.length} ${labels.bots}`,
      );
      setPending(null);
      setReview(null);
      reload();
      onChanged?.();
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (plugin: InstalledPlugin) => {
    setBusy(true);
    try {
      const result = await uninstallPlugin(plugin.id);
      setMessage(`${labels.uninstalled}: ${result.strategies_removed}`);
      reload();
      onChanged?.();
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  // Built once per export rather than on every render, and revoked when it is
  // replaced: an object URL created inline in JSX leaks a blob per keystroke.
  const downloadUrl = useMemo(() => {
    if (!exported) return null;
    return URL.createObjectURL(
      new Blob([exported], { type: "application/json" }),
    );
  }, [exported]);

  useEffect(() => {
    return () => {
      if (downloadUrl) URL.revokeObjectURL(downloadUrl);
    };
  }, [downloadUrl]);

  const runExport = async () => {
    setBusy(true);
    setMessage(null);
    setExported(null);
    try {
      const result = await exportPlugin({
        id: exportId.trim(),
        name: exportName.trim(),
      });
      setExported(result.json);
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel plugin-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
      </header>
      <p className="muted small">{labels.hint}</p>

      {!signedIn && <p className="muted small">{labels.signInFirst}</p>}

      {signedIn && (
        <>
          <h4>{labels.installed}</h4>
          {installed.length === 0 ? (
            <p className="muted small">{labels.none}</p>
          ) : (
            installed.map((plugin) => (
              <div key={plugin.id} className="bot-card">
                <div className="bot-card__head">
                  <strong>{plugin.name}</strong>
                  <span className="tag tag--catalog">v{plugin.version}</span>
                </div>
                <p className="muted small">
                  {plugin.author ? `${labels.by} ${plugin.author}` : ""}
                  {plugin.description ? ` · ${plugin.description}` : ""}
                </p>
                <p className="muted small">
                  {labels.bots}: {plugin.strategy_ids.length}
                </p>
                <CapabilityList
                  capabilities={plugin.capabilities}
                  labels={labels}
                />
                <button
                  type="button"
                  className="chip"
                  onClick={() => remove(plugin)}
                  disabled={busy}
                >
                  {labels.uninstall}
                </button>
              </div>
            ))
          )}

          <h4>{labels.import}</h4>
          <p className="muted small">{labels.importHint}</p>
          <label className="chip file-chip">
            {labels.chooseFile}
            <input
              type="file"
              accept="application/json,.json"
              onChange={onFile}
              hidden
            />
          </label>

          {review && (
            <div
              className={`verdict verdict--${review.valid ? "ok" : "blocked"}`}
            >
              <strong>{labels.canDo}</strong>
              <CapabilityList
                capabilities={review.capabilities}
                labels={labels}
              />

              {review.issues.length > 0 && (
                <>
                  <strong>{labels.problems}</strong>
                  <ul className="driver-list">
                    {review.issues.map((issue) => (
                      <li key={`${issue.field}-${issue.message}`}>
                        {issue.field}: {issue.message}
                      </li>
                    ))}
                  </ul>
                </>
              )}

              {review.warnings.length > 0 && (
                <>
                  <strong>{labels.warnings}</strong>
                  <ul className="driver-list">
                    {review.warnings.map((warning) => (
                      <li key={warning}>{warning}</li>
                    ))}
                  </ul>
                </>
              )}

              <p className="muted small">{labels.arrivesOff}</p>

              <div className="bot-card__meta">
                <button
                  type="button"
                  className="chip"
                  onClick={confirmInstall}
                  disabled={busy || !review.valid}
                >
                  {busy ? labels.installing : labels.install}
                </button>
                <button
                  type="button"
                  className="chip"
                  onClick={() => {
                    setPending(null);
                    setReview(null);
                  }}
                  disabled={busy}
                >
                  {labels.cancel}
                </button>
              </div>
            </div>
          )}

          <h4>{labels.exportTitle}</h4>
          <p className="muted small">{labels.exportHint}</p>
          <div className="bot-card__meta">
            <input
              type="text"
              value={exportId}
              placeholder={labels.exportId}
              onChange={(event) => setExportId(event.target.value)}
            />
            <input
              type="text"
              value={exportName}
              placeholder={labels.exportName}
              onChange={(event) => setExportName(event.target.value)}
            />
            <button
              type="button"
              className="chip"
              onClick={runExport}
              disabled={busy || !exportId.trim() || !exportName.trim()}
            >
              {busy ? labels.exporting : labels.exportAction}
            </button>
          </div>

          {exported && (
            <div className="verdict verdict--ok">
              <div className="bot-card__meta">
                <button
                  type="button"
                  className="chip"
                  onClick={() => {
                    navigator.clipboard?.writeText(exported);
                    setMessage(labels.copied);
                  }}
                >
                  {labels.copy}
                </button>
                {downloadUrl && (
                  <a
                    className="chip"
                    download={`${exportId.trim() || "aureon-plugin"}.json`}
                    href={downloadUrl}
                  >
                    {labels.download}
                  </a>
                )}
              </div>
              <pre className="plugin-json">{exported}</pre>
            </div>
          )}
        </>
      )}

      {message && <p className="muted small">{message}</p>}
    </section>
  );
};
