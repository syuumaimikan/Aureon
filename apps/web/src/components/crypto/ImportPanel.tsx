import React, { useEffect, useState } from "react";

import { ImportResult, importCsv, listFormats } from "../../services/crypto";

interface ImportPanelProps {
  signedIn: boolean;
  labels: Record<string, string>;
  onImported: () => void;
}

/**
 * Reading an exchange export.
 *
 * The file is always read twice: once as a dry run that shows what it contains
 * and — crucially — which time zone it was read in, and again to commit. That
 * middle step is not ceremony. A JST export read as UTC shifts every row nine
 * hours, which moves a year-end trade into the wrong tax return, and it is
 * invisible afterwards.
 */
export const ImportPanel: React.FC<ImportPanelProps> = ({
  signedIn,
  labels,
  onImported,
}) => {
  const [formats, setFormats] = useState<
    Array<{ id: string; label: string; timezone: string }>
  >([]);
  const [chosenFormat, setChosenFormat] = useState("");
  const [accountLabel, setAccountLabel] = useState("");
  const [csv, setCsv] = useState<string | null>(null);
  const [fileName, setFileName] = useState("");
  const [preview, setPreview] = useState<ImportResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    listFormats()
      .then((response) => setFormats(response.formats))
      .catch(() => setFormats([]));
  }, []);

  if (!signedIn) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted small">{labels.signInFirst}</p>
      </section>
    );
  }

  const onFile = async (event: React.ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // Reset so choosing the same file twice still fires a change event.
    event.target.value = "";
    if (!file) return;

    setBusy(true);
    setMessage(null);
    setPreview(null);
    try {
      const text = await file.text();
      setCsv(text);
      setFileName(file.name);
      // Always a dry run first — nothing is stored until the user has seen
      // the venue and the time zone it was read in.
      setPreview(
        await importCsv(text, {
          format: chosenFormat || undefined,
          label: accountLabel || undefined,
          dryRun: true,
        }),
      );
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const commit = async () => {
    if (!csv) return;
    setBusy(true);
    setMessage(null);
    try {
      const result = await importCsv(csv, {
        format: preview?.format_id ?? chosenFormat ?? undefined,
        label: accountLabel || undefined,
        dryRun: false,
      });
      setMessage(`${labels.stored}: ${result.stored}`);
      setPreview(null);
      setCsv(null);
      setFileName("");
      onImported();
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
      </header>
      <p className="muted small">{labels.hint}</p>

      <div className="builder-grid">
        <label>
          {labels.venue}
          <select
            value={chosenFormat}
            onChange={(event) => setChosenFormat(event.target.value)}
          >
            <option value="">{labels.autoDetect}</option>
            {formats.map((format) => (
              <option key={format.id} value={format.id}>
                {format.label} ({format.timezone})
              </option>
            ))}
          </select>
        </label>
        <label>
          {labels.accountLabel}
          <input
            type="text"
            value={accountLabel}
            placeholder={labels.accountLabelHint}
            onChange={(event) => setAccountLabel(event.target.value)}
          />
        </label>
      </div>

      <label className="chip file-chip">
        {labels.chooseFile}
        <input type="file" accept=".csv,text/csv" onChange={onFile} hidden />
      </label>
      {fileName && <span className="muted small"> {fileName}</span>}

      {preview && (
        <div
          className={`verdict verdict--${preview.skipped.length > 0 ? "blocked" : "ok"}`}
        >
          <strong>
            {preview.format_label} · {preview.timezone}
          </strong>
          {/* The time zone is the detail most likely to be wrong and least
              likely to be noticed, so it gets its own sentence. */}
          <p className="muted small">
            {labels.readIn} {preview.timezone}
          </p>
          <p>
            {labels.rowsRead}: {preview.imported}
          </p>

          {preview.unknown_kinds.length > 0 && (
            <>
              <strong>{labels.unknownKinds}</strong>
              <ul className="driver-list">
                {preview.unknown_kinds.map((kind) => (
                  <li key={kind}>{kind}</li>
                ))}
              </ul>
            </>
          )}

          {preview.skipped.length > 0 && (
            <>
              <strong>
                {labels.skipped}: {preview.skipped.length}
              </strong>
              <ul className="driver-list">
                {preview.skipped.slice(0, 8).map((row) => (
                  <li key={`${row.line}-${row.reason}`}>
                    {labels.line} {row.line}: {row.reason}
                  </li>
                ))}
              </ul>
            </>
          )}

          <table className="tx-table">
            <tbody>
              {preview.preview.slice(0, 8).map((transaction) => (
                <tr key={transaction.id}>
                  <td>{transaction.timestamp.slice(0, 16).replace("T", " ")}</td>
                  <td>{labels[`kind_${transaction.kind}`] ?? transaction.kind}</td>
                  <td>{transaction.base_amount}</td>
                  <td>{transaction.base_asset}</td>
                </tr>
              ))}
            </tbody>
          </table>

          <div className="bot-card__meta">
            <button
              type="button"
              className="chip chip--active"
              onClick={commit}
              disabled={busy || preview.imported === 0}
            >
              {busy ? labels.importing : labels.commit}
            </button>
            <button
              type="button"
              className="chip"
              onClick={() => {
                setPreview(null);
                setCsv(null);
                setFileName("");
              }}
              disabled={busy}
            >
              {labels.cancel}
            </button>
          </div>
        </div>
      )}

      {message && <p className="muted small">{message}</p>}
    </section>
  );
};
