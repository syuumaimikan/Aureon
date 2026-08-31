import React, { useEffect, useRef, useState } from "react";

import type { ContentLanguage } from "../../i18n";

import {
  fetchSectors,
  normalizeAssetClass,
  searchSymbols,
  type MarketVenue,
  type SectorSummary,
  type SymbolSearchResult,
} from "../../services/trading";

export interface SelectedInstrument {
  symbol: string;
  assetClass: ReturnType<typeof normalizeAssetClass>;
  exchange: string | null;
  displayName: string;
  displayNameJa: string | null;
  venue: MarketVenue;
}

interface SymbolSearchProps {
  current: SelectedInstrument;
  /** Content language for the server, not the UI language. */
  language: ContentLanguage;
  labels: {
    placeholder: string;
    noResults: string;
    searching: string;
    catalog: string;
    live: string;
    allSectors: string;
    noResultsInSector: string;
    reachLive: string;
    reachOffline: string;
  };
  onSelect: (instrument: SelectedInstrument) => void;
}

const VENUE_FILTERS: Array<{ key: MarketVenue | "all"; label: string }> = [
  { key: "all", label: "All" },
  { key: "us", label: "US" },
  { key: "tse", label: "JP" },
  { key: "crypto", label: "Crypto" },
  { key: "forex", label: "FX" },
  { key: "index", label: "Index" },
];

export function toSelected(result: SymbolSearchResult): SelectedInstrument {
  return {
    symbol: result.id.symbol,
    assetClass: normalizeAssetClass(result.id.asset_class),
    exchange: result.id.exchange,
    displayName: result.display_name,
    displayNameJa: result.display_name_ja,
    venue: result.venue,
  };
}

export const SymbolSearch: React.FC<SymbolSearchProps> = ({
  current,
  language,
  labels,
  onSelect,
}) => {
  const [text, setText] = useState("");
  const [venue, setVenue] = useState<MarketVenue | "all">("all");
  const [sector, setSector] = useState<string | "all">("all");
  const [sectors, setSectors] = useState<SectorSummary[]>([]);
  // What the last response said about how far the search reaches. Shown so
  // the bundled catalog does not read as the whole of what exists.
  const [reach, setReach] = useState<{ live: boolean; catalog: number } | null>(
    null,
  );
  // Which row the keyboard is on. Reset whenever the result set changes, so
  // Enter never fires on a row that has scrolled out from under the cursor.
  const [highlighted, setHighlighted] = useState(0);
  const [results, setResults] = useState<SymbolSearchResult[]>([]);
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);
  const requestIdRef = useRef(0);

  // Debounced search. Every keystroke would otherwise hit the live symbol
  // provider, which is both slow and rate-limited.
  useEffect(() => {
    if (!open) {
      return;
    }

    const handle = window.setTimeout(() => {
      const requestId = ++requestIdRef.current;
      setLoading(true);
      searchSymbols(text, {
        venue: venue === "all" ? undefined : venue,
        sector: sector === "all" ? undefined : sector,
        limit: 20,
      })
        .then((response) => {
          // Ignore responses that arrived out of order.
          if (requestId === requestIdRef.current) {
            setResults(response.results);
            setHighlighted(0);
            setReach({
              live: response.live_lookup,
              catalog: response.catalog_size,
            });
          }
        })
        .catch(() => {
          if (requestId === requestIdRef.current) {
            setResults([]);
          }
        })
        .finally(() => {
          if (requestId === requestIdRef.current) {
            setLoading(false);
          }
        });
    }, 220);

    return () => window.clearTimeout(handle);
  }, [text, venue, sector, open]);

  // Loaded once, and only when the panel is first opened -- the list never
  // changes within a session and nobody needs it before they search.
  useEffect(() => {
    if (!open || sectors.length > 0) return;
    fetchSectors().then(setSectors).catch(() => {});
  }, [open, sectors.length]);

  useEffect(() => {
    const handleClickOutside = (event: MouseEvent) => {
      if (
        containerRef.current &&
        !containerRef.current.contains(event.target as Node)
      ) {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, []);

  const label =
    language === "ja" && current.displayNameJa
      ? current.displayNameJa
      : current.displayName;

  const choose = (result: SymbolSearchResult) => {
    onSelect(toSelected(result));
    setOpen(false);
    setText("");
  };

  /**
   * Results grouped by venue, in the order the filter row lists them.
   *
   * A flat list mixes a Tokyo listing, a US one and a crypto pair with only a
   * small exchange tag to tell them apart -- and the exchange is the first
   * thing a reader needs when two markets use the same ticker.
   */
  const grouped = VENUE_FILTERS.filter((filter) => filter.key !== "all")
    .map((filter) => ({
      venue: filter.key as MarketVenue,
      label: filter.label,
      items: results.filter((result) => result.venue === filter.key),
    }))
    .filter((group) => group.items.length > 0);

  // The same order the groups render in, so arrow keys walk the list as it
  // appears rather than as it arrived.
  const flattened = grouped.flatMap((group) => group.items);

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (flattened.length === 0) return;

    if (event.key === "ArrowDown") {
      event.preventDefault();
      setHighlighted((index) => (index + 1) % flattened.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setHighlighted((index) => (index - 1 + flattened.length) % flattened.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const picked = flattened[highlighted];
      if (picked) choose(picked);
    } else if (event.key === "Escape") {
      setOpen(false);
    }
  };

  return (
    <div className="symbol-search" ref={containerRef}>
      <button
        type="button"
        className="symbol-search__trigger"
        // Marked so the `/` shortcut can find and open this without App
        // holding a ref into the component. The panel's input autofocuses, so
        // opening it is all the shortcut has to do.
        data-symbol-search-trigger
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
      >
        <span className="symbol-search__ticker">{current.symbol}</span>
        <span className="symbol-search__name">{label}</span>
        <span className="symbol-search__caret" aria-hidden="true">
          ▾
        </span>
      </button>

      {open && (
        <div className="symbol-search__panel">
          <input
            className="symbol-search__input"
            autoFocus
            value={text}
            placeholder={labels.placeholder}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={onKeyDown}
          />

          <div className="symbol-search__filters">
            {VENUE_FILTERS.map((filter) => (
              <button
                key={filter.key}
                type="button"
                className={`chip ${venue === filter.key ? "chip--active" : ""}`}
                onClick={() => setVenue(filter.key)}
              >
                {filter.label}
              </button>
            ))}
          </div>

          {/* Sectors classify the bundled catalog only, so choosing one
              narrows to catalogued instruments. Said in the hint rather than
              left for the user to infer from a suddenly shorter list. */}
          {sectors.length > 0 && (
            <div className="symbol-search__filters symbol-search__filters--sectors">
              <button
                type="button"
                className={`chip ${sector === "all" ? "chip--active" : ""}`}
                onClick={() => setSector("all")}
              >
                {labels.allSectors}
              </button>
              {sectors.map((entry) => (
                <button
                  key={entry.name}
                  type="button"
                  className={`chip ${sector === entry.name ? "chip--active" : ""}`}
                  onClick={() =>
                    setSector(sector === entry.name ? "all" : entry.name)
                  }
                  title={`${entry.instrument_count}`}
                >
                  {entry.name}
                </button>
              ))}
            </div>
          )}

          <div className="symbol-search__results">
            {loading && <p className="muted">{labels.searching}</p>}
            {!loading && results.length === 0 && (
              <p className="muted">
                {sector === "all" ? labels.noResults : labels.noResultsInSector}
              </p>
            )}
            {grouped.map((group) => (
              <div key={group.venue} className="symbol-search__group">
                <h4 className="symbol-search__group-title">
                  {group.label}
                  <span className="muted small"> {group.items.length}</span>
                </h4>

                {group.items.map((result) => {
                  const name =
                    language === "ja" && result.display_name_ja
                      ? result.display_name_ja
                      : result.display_name;
                  const index = flattened.indexOf(result);
                  return (
                    <button
                      key={`${result.id.symbol}-${result.id.exchange ?? ""}-${result.source}`}
                      type="button"
                      className={`symbol-search__result ${
                        index === highlighted ? "is-highlighted" : ""
                      }`}
                      // Hovering moves the keyboard cursor too, so the mouse
                      // and the arrow keys never disagree about which row
                      // Enter would pick.
                      onMouseEnter={() => setHighlighted(index)}
                      onClick={() => choose(result)}
                    >
                      <span className="symbol-search__result-ticker">
                        {result.id.symbol}
                      </span>
                      <span className="symbol-search__result-body">
                        <span className="symbol-search__result-name">{name}</span>
                        {result.sector && (
                          <span className="symbol-search__result-sector">
                            {result.sector}
                          </span>
                        )}
                      </span>
                      <span className="symbol-search__result-meta">
                        {result.id.exchange ?? result.venue.toUpperCase()}
                        {/* Only live results carry a tag. Labelling the
                            catalogued majority adds a badge to every row and
                            makes the rare one harder to spot. */}
                        {result.source !== "catalog" && (
                          <span className="tag tag--live">{labels.live}</span>
                        )}
                      </span>
                    </button>
                  );
                })}
              </div>
            ))}
          </div>

          {/* The catalog is not the limit of what can be traded, and a search
              that only ever shows catalogued names implies otherwise. */}
          {reach && (
            <p className="symbol-search__reach muted small">
              {reach.live
                ? labels.reachLive.replace("{count}", String(reach.catalog))
                : labels.reachOffline.replace("{count}", String(reach.catalog))}
            </p>
          )}
        </div>
      )}
    </div>
  );
};
