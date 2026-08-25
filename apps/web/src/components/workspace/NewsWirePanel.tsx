import React, { useEffect, useState } from "react";

import { NewsWireResponse, fetchNewsWire } from "../../services/news";
import { ArticleReader, type ArticleReaderLabels } from "./ArticleReader";
import type { NewsItem } from "../../services/trading";

const EVENTS = [
  "earnings",
  "macro",
  "regulation",
  "geopolitics",
  "product",
  "flow",
] as const;

const SENTIMENTS = ["positive", "neutral", "negative"] as const;

interface NewsWirePanelProps {
  signedIn: boolean;
  locale: string;
  /** Refetch when this changes — e.g. after favourites are edited. */
  reloadKey?: number;
  labels: Record<string, string>;
  readerLabels: ArticleReaderLabels;
}

function relativeTime(timestamp: string, locale: string): string {
  const minutes = Math.round((new Date(timestamp).getTime() - Date.now()) / 60000);
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  if (Math.abs(minutes) < 60) return formatter.format(minutes, "minute");
  if (Math.abs(minutes) < 60 * 24)
    return formatter.format(Math.round(minutes / 60), "hour");
  return formatter.format(Math.round(minutes / (60 * 24)), "day");
}

/** The region an item came from, recovered from its tagged source. */
function regionOf(item: NewsItem): string | null {
  const parts = item.source.split("·");
  return parts.length > 1 ? parts[parts.length - 1] : null;
}

/**
 * The market wire: business news across regions, filtered.
 *
 * Separate from the per-symbol briefing because it answers a different
 * question — "what is happening" rather than "what is being said about this
 * instrument" — and because what makes a wire usable is being able to narrow
 * it. Region is the filter that matters most: Japanese market coverage barely
 * exists in English, so a reader watching TSE tickers needs the Japanese
 * edition rather than a translation of the American one.
 *
 * Filtering happens on the server, so the same filter behaves identically
 * here, on mobile, and against the offline fallback.
 */
export const NewsWirePanel: React.FC<NewsWirePanelProps> = ({
  signedIn,
  locale,
  readerLabels,
  reloadKey,
  labels,
}) => {
  // The article being read, or `null` for the list. An early return rather
  // than an overlay: the panel is already narrow, and a modal over it would
  // leave the list scrolling behind the text.
  const [reading, setReading] = useState<{
    url: string;
    source: string;
    headline: string;
  } | null>(null);
  const [wire, setWire] = useState<NewsWireResponse | null>(null);
  const [loading, setLoading] = useState(true);
  // `null` means "no choice yet" — the server picks, using the user's
  // favourites. Keeping that distinct from "chose nothing" is what lets the
  // default come from the server without an effect that re-triggers itself.
  const [chosenRegions, setChosenRegions] = useState<string[] | null>(null);
  const [events, setEvents] = useState<string[]>([]);
  const [sentiments, setSentiments] = useState<string[]>([]);
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [query, setQuery] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");

  // Typing in the search box should not fire a request per keystroke.
  useEffect(() => {
    const timer = window.setTimeout(() => setDebouncedQuery(query), 400);
    return () => window.clearTimeout(timer);
  }, [query]);

  const regionKey = chosenRegions?.join(",") ?? "";
  const eventKey = events.join(",");
  const sentimentKey = sentiments.join(",");

  useEffect(() => {
    let cancelled = false;
    setLoading(true);

    fetchNewsWire({
      regions: regionKey ? regionKey.split(",") : [],
      events: eventKey ? eventKey.split(",") : [],
      sentiments: sentimentKey ? sentimentKey.split(",") : [],
      favorites: favoritesOnly,
      query: debouncedQuery,
      limit: 40,
    })
      .then((response) => {
        // A slower earlier request must not overwrite a newer one.
        if (!cancelled) setWire(response);
      })
      .catch(() => {
        if (!cancelled) setWire(null);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [regionKey, eventKey, sentimentKey, favoritesOnly, debouncedQuery, reloadKey]);

  // Which regions are highlighted: the user's choice, or whatever the server
  // defaulted to and reported back.
  const activeRegions = chosenRegions ?? wire?.regions ?? [];

  const toggleRegion = (id: string) =>
    setChosenRegions(
      activeRegions.includes(id)
        ? activeRegions.filter((value) => value !== id)
        : [...activeRegions, id],
    );

  const toggle = (list: string[], value: string, set: (next: string[]) => void) =>
    set(list.includes(value) ? list.filter((x) => x !== value) : [...list, value]);

  const hidden =
    wire != null && wire.total_before_filter > wire.count
      ? wire.total_before_filter - wire.count
      : 0;

  if (reading) {
    return (
      <section className="panel">
        <ArticleReader
          url={reading.url}
          source={reading.source}
          headline={reading.headline}
          locale={locale}
          labels={readerLabels}
          onClose={() => setReading(null)}
        />
      </section>
    );
  }


  return (
    <section className="panel news-wire">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        {wire && !wire.live && (
          <span className="tag tag--catalog">{labels.offline}</span>
        )}
      </header>

      {/* --------------------------------------------------------- regions */}
      <div className="filter-row">
        {(wire?.available_regions ?? []).map((region) => (
          <button
            key={region.id}
            type="button"
            className={`chip chip--small ${activeRegions.includes(region.id) ? "chip--active" : ""}`}
            onClick={() => toggleRegion(region.id)}
            title={`${region.label} · ${region.language}`}
          >
            {labels[`region_${region.id}`] ?? region.label}
          </button>
        ))}
      </div>

      {/* ---------------------------------------------------------- topics */}
      <div className="filter-row">
        {EVENTS.map((event) => (
          <button
            key={event}
            type="button"
            className={`chip chip--small ${events.includes(event) ? "chip--active" : ""}`}
            onClick={() => toggle(events, event, setEvents)}
          >
            {labels[`event_${event}`] ?? event}
          </button>
        ))}
      </div>

      <div className="filter-row">
        {SENTIMENTS.map((sentiment) => (
          <button
            key={sentiment}
            type="button"
            className={`chip chip--small ${sentiments.includes(sentiment) ? "chip--active" : ""}`}
            onClick={() => toggle(sentiments, sentiment, setSentiments)}
          >
            {labels[`sentiment_${sentiment}`] ?? sentiment}
          </button>
        ))}
        {signedIn && (
          <button
            type="button"
            className={`chip chip--small ${favoritesOnly ? "chip--active" : ""}`}
            onClick={() => setFavoritesOnly((value) => !value)}
          >
            ★ {labels.favoritesOnly}
          </button>
        )}
      </div>

      <input
        type="search"
        className="news-search"
        value={query}
        placeholder={labels.searchPlaceholder}
        onChange={(event) => setQuery(event.target.value)}
      />

      {/* ----------------------------------------------------------- items */}
      {loading && !wire && <p className="muted small">{labels.loading}</p>}

      {wire && wire.items.length === 0 && (
        <p className="muted small">
          {hidden > 0 ? `${labels.allFiltered} (${hidden})` : labels.empty}
        </p>
      )}

      <ul className="wire-list">
        {wire?.items.map((item) => (
          <li key={item.id} className="wire-item">
            <div className="wire-item__meta">
              <span className={`dot dot--${item.sentiment}`} aria-hidden="true" />
              {regionOf(item) && (
                <span className="tag tag--catalog">
                  {labels[`region_${regionOf(item)}`] ?? regionOf(item)}
                </span>
              )}
              <span className="muted small">
                {relativeTime(item.published_at, locale)}
              </span>
              {item.event !== "unknown" && (
                <span className="muted small">
                  {labels[`event_${item.event}`] ?? item.event}
                </span>
              )}
            </div>
            {item.url ? (
              // Opens in place rather than sending the reader away. The
              // reader itself carries the source and a link to the original,
              // so nothing is hidden by keeping them here.
              <button
                type="button"
                className="wire-item__headline wire-item__headline--button"
                onClick={() =>
                  setReading({
                    url: item.url as string,
                    source: item.source,
                    headline: item.headline,
                  })
                }
              >
                {item.headline}
              </button>
            ) : (
              <span className="wire-item__headline">{item.headline}</span>
            )}
          </li>
        ))}
      </ul>

      {wire && hidden > 0 && wire.items.length > 0 && (
        <p className="muted small">
          {labels.hiddenByFilter}: {hidden}
        </p>
      )}
    </section>
  );
};
