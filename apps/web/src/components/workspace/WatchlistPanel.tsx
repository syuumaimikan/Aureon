import React, { useState } from "react";

import {
  Account,
  AccountSettings,
  InstrumentRef,
  updateSettings,
} from "../../services/account";

interface WatchlistPanelProps {
  account: Account | null;
  signedIn: boolean;
  labels: {
    title: string;
    signedOut: string;
    favorites: string;
    watchlist: string;
    noFavorites: string;
    noWatchlist: string;
    limit: string;
    limitHint: string;
    apply: string;
    applying: string;
    dropped: string;
    watchlistHint: string;
  };
  onSelectSymbol: (
    symbol: string,
    assetClass: string,
    exchange: string | null,
  ) => void;
  onRemoveFavorite: (instrument: InstrumentRef) => void;
  onRemoveFromWatchlist: (instrument: InstrumentRef) => void;
  onSettingsChanged: () => void;
}

/**
 * Starred instruments and the AI watchlist.
 *
 * The two lists are separate because they cost different amounts: a favourite
 * is a bookmark, while a watchlist entry is a recurring forecast and news
 * fetch. The limit control is here rather than buried in settings so the cost
 * is visible where the list is edited.
 */
export const WatchlistPanel: React.FC<WatchlistPanelProps> = ({
  account,
  signedIn,
  labels,
  onSelectSymbol,
  onRemoveFavorite,
  onRemoveFromWatchlist,
  onSettingsChanged,
}) => {
  const [limit, setLimit] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [dropped, setDropped] = useState<InstrumentRef[]>([]);
  const [maxLimit, setMaxLimit] = useState(50);

  if (!signedIn || !account) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted small">{labels.signedOut}</p>
      </section>
    );
  }

  const currentLimit = limit ?? account.settings.ai_watchlist_limit;

  const applyLimit = async () => {
    setBusy(true);
    setDropped([]);
    try {
      const next: AccountSettings = {
        ...account.settings,
        ai_watchlist_limit: currentLimit,
      };
      const response = await updateSettings(next);
      setDropped(response.dropped_from_watchlist);
      setMaxLimit(response.max_ai_watchlist_limit);
      onSettingsChanged();
    } catch {
      // The server rejects a limit past its ceiling; leaving the input as the
      // user typed it lets them correct it.
    } finally {
      setBusy(false);
    }
  };

  const row = (
    instrument: InstrumentRef,
    onRemove: (instrument: InstrumentRef) => void,
  ) => (
    <li
      key={`${instrument.symbol}-${instrument.exchange ?? ""}`}
      className="list-row"
    >
      <button
        type="button"
        className="link-button"
        onClick={() =>
          onSelectSymbol(
            instrument.symbol,
            instrument.asset_class,
            instrument.exchange ?? null,
          )
        }
      >
        {instrument.symbol}
      </button>
      <span className="muted small">
        {instrument.exchange ?? instrument.asset_class}
      </span>
      <button
        type="button"
        className="icon-button"
        onClick={() => onRemove(instrument)}
        aria-label="remove"
      >
        ×
      </button>
    </li>
  );

  return (
    <section className="panel watchlist-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
      </header>

      <h4>{labels.favorites}</h4>
      {account.favorites.length === 0 ? (
        <p className="muted small">{labels.noFavorites}</p>
      ) : (
        <ul className="plain-list">
          {account.favorites.map((entry) => row(entry, onRemoveFavorite))}
        </ul>
      )}

      <h4>
        {labels.watchlist} ({account.ai_watchlist.length}/
        {account.settings.ai_watchlist_limit})
      </h4>
      <p className="muted small">{labels.watchlistHint}</p>
      {account.ai_watchlist.length === 0 ? (
        <p className="muted small">{labels.noWatchlist}</p>
      ) : (
        <ul className="plain-list">
          {account.ai_watchlist.map((entry) =>
            row(entry, onRemoveFromWatchlist),
          )}
        </ul>
      )}

      <label className="field field--inline">
        <span>{labels.limit}</span>
        <input
          type="number"
          min={1}
          max={maxLimit}
          value={currentLimit}
          onChange={(event) => setLimit(Number(event.target.value))}
          style={{ width: 72 }}
        />
        <button
          type="button"
          className="chip"
          onClick={applyLimit}
          disabled={busy || currentLimit === account.settings.ai_watchlist_limit}
        >
          {busy ? labels.applying : labels.apply}
        </button>
      </label>
      <p className="muted small">{labels.limitHint.replace("{max}", String(maxLimit))}</p>

      {dropped.length > 0 && (
        <p className="feedback feedback--warn small">
          {labels.dropped}: {dropped.map((entry) => entry.symbol).join(", ")}
        </p>
      )}
    </section>
  );
};
