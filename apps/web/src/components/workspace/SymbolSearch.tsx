import React, { useEffect, useRef, useState } from "react";

import type { ContentLanguage } from "../../i18n";

import {
  normalizeAssetClass,
  searchSymbols,
  type MarketVenue,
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
        limit: 20,
      })
        .then((response) => {
          // Ignore responses that arrived out of order.
          if (requestId === requestIdRef.current) {
            setResults(response.results);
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
  }, [text, venue, open]);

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

  return (
    <div className="symbol-search" ref={containerRef}>
      <button
        type="button"
        className="symbol-search__trigger"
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

          <div className="symbol-search__results">
            {loading && <p className="muted">{labels.searching}</p>}
            {!loading && results.length === 0 && (
              <p className="muted">{labels.noResults}</p>
            )}
            {results.map((result) => {
              const name =
                language === "ja" && result.display_name_ja
                  ? result.display_name_ja
                  : result.display_name;
              return (
                <button
                  key={`${result.id.symbol}-${result.id.exchange ?? ""}-${result.source}`}
                  type="button"
                  className="symbol-search__result"
                  onClick={() => {
                    onSelect(toSelected(result));
                    setOpen(false);
                    setText("");
                  }}
                >
                  <span className="symbol-search__result-ticker">
                    {result.id.symbol}
                  </span>
                  <span className="symbol-search__result-name">{name}</span>
                  <span className="symbol-search__result-meta">
                    {result.id.exchange ?? result.venue.toUpperCase()}
                    <span
                      className={`tag tag--${result.source === "catalog" ? "catalog" : "live"}`}
                    >
                      {result.source === "catalog" ? labels.catalog : labels.live}
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
};
