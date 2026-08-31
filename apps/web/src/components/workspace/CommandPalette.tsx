import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";

import {
  searchSymbols,
  type SymbolSearchResult,
} from "../../services/trading";
import { toSelected, type SelectedInstrument } from "./SymbolSearch";
import type { ContentLanguage } from "../../i18n";

/** One thing the palette can do. */
export interface Command {
  id: string;
  /** What the user reads. */
  label: string;
  /** Grouping header — "Go to", "Chart", "Analysis". */
  group: string;
  /** Extra words this command should match on, beyond its label. */
  keywords?: string;
  /** The shortcut that also triggers it, shown on the right. */
  hint?: string;
  run: () => void;
}

export interface CommandPaletteLabels {
  placeholder: string;
  empty: string;
  symbols: string;
  searching: string;
  hint: string;
}

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  commands: Command[];
  labels: CommandPaletteLabels;
  /**
   * Kept so the palette re-runs its search when the content language
   * changes: the catalog's localized names are what a Japanese user types,
   * and results cached against the previous language would not match them.
   */
  language: ContentLanguage;
  /** Selecting a symbol result switches the workspace to it. */
  onSelectSymbol: (instrument: SelectedInstrument) => void;
}

/** How many symbol matches the palette will show. */
const SYMBOL_LIMIT = 6;

/**
 * Subsequence match, the behaviour every command palette has trained people
 * to expect: "opf" finds "Open portfolio". A substring match would not, and
 * the whole point of typing three letters is not having to type the phrase.
 */
export function fuzzyMatch(haystack: string, needle: string): boolean {
  if (needle === "") return true;
  const target = haystack.toLowerCase();
  const query = needle.toLowerCase();

  let index = 0;
  for (const character of query) {
    // Spaces in the query are separators the user typed for readability, not
    // characters to find.
    if (character === " ") continue;
    index = target.indexOf(character, index);
    if (index === -1) return false;
    index += 1;
  }
  return true;
}

/**
 * Rank matches so the obvious answer is first.
 *
 * A prefix match beats a word-start match beats a scattered subsequence.
 * Without this, "chart" can surface a command that merely contains c, h, a,
 * r and t in order ahead of the one actually called "Chart".
 */
export function matchScore(label: string, needle: string): number {
  if (needle === "") return 3;
  const target = label.toLowerCase();
  const query = needle.toLowerCase().replace(/\s+/g, "");
  if (target.startsWith(query)) return 0;
  if (target.split(/\s+/).some((word) => word.startsWith(query))) return 1;
  if (target.includes(query)) return 2;
  return 3;
}

/**
 * Ctrl+K.
 *
 * Commands and symbols in one list, because "AAPL" and "open portfolio" are
 * the same gesture from the user's side — they typed what they wanted. The
 * symbol search is debounced and the commands are not: filtering an array is
 * free, and a palette that lagged behind the keyboard would be worse than no
 * palette.
 */
export const CommandPalette: React.FC<CommandPaletteProps> = ({
  open,
  onClose,
  commands,
  labels,
  language,
  onSelectSymbol,
}) => {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [symbols, setSymbols] = useState<SymbolSearchResult[]>([]);
  const [searching, setSearching] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  // Bumped per request, so a slow response for an old query cannot overwrite
  // a fast one for what the user is typing now.
  const requestRef = useRef(0);

  // Reset on open rather than on close: leaving the previous query in place
  // means the first keystroke of the next use lands on a stale filter.
  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActive(0);
    setSymbols([]);
    inputRef.current?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const trimmed = query.trim();
    // Two characters is where a symbol search stops matching everything.
    if (trimmed.length < 2) {
      setSymbols([]);
      return;
    }

    const request = requestRef.current + 1;
    requestRef.current = request;
    setSearching(true);

    const timer = window.setTimeout(() => {
      searchSymbols(trimmed, { limit: SYMBOL_LIMIT })
        .then((response) => {
          if (requestRef.current !== request) return;
          setSymbols(response.results);
        })
        .catch(() => {
          // The commands still work offline; losing the symbol half of the
          // list is not worth an error banner over a palette.
          if (requestRef.current === request) setSymbols([]);
        })
        .finally(() => {
          if (requestRef.current === request) setSearching(false);
        });
    }, 180);

    return () => window.clearTimeout(timer);
  }, [open, query, language]);

  const filtered = useMemo(() => {
    const needle = query.trim();
    return commands
      .filter(
        (command) =>
          fuzzyMatch(command.label, needle) ||
          fuzzyMatch(command.keywords ?? "", needle),
      )
      .map((command) => ({ command, score: matchScore(command.label, needle) }))
      .sort((left, right) => left.score - right.score)
      .map((entry) => entry.command);
  }, [commands, query]);

  // One flat list of everything selectable, so the arrow keys move through
  // commands and symbols without the caller tracking which section it is in.
  const rows = useMemo(
    () => [
      ...filtered.map((command) => ({ kind: "command" as const, command })),
      ...symbols.map((result) => ({ kind: "symbol" as const, result })),
    ],
    [filtered, symbols],
  );

  // Clamped rather than reset: as results narrow, the highlight should stay
  // as close as it can to where the user put it.
  useEffect(() => {
    setActive((current) => Math.min(current, Math.max(0, rows.length - 1)));
  }, [rows.length]);

  const choose = useCallback(
    (index: number) => {
      const row = rows[index];
      if (!row) return;
      // Closed before running, so a command that opens a dialog is not
      // immediately covered by the palette it came from.
      onClose();
      if (row.kind === "command") {
        row.command.run();
      } else {
        onSelectSymbol(toSelected(row.result));
      }
    },
    [rows, onClose, onSelectSymbol],
  );

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((current) => (rows.length === 0 ? 0 : (current + 1) % rows.length));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((current) =>
        rows.length === 0 ? 0 : (current - 1 + rows.length) % rows.length,
      );
    } else if (event.key === "Enter") {
      event.preventDefault();
      choose(active);
    } else if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    }
  };

  // Keep the highlighted row in view when the arrows walk past the fold.
  useEffect(() => {
    const list = listRef.current;
    const row = list?.children[active] as HTMLElement | undefined;
    row?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!open) return null;

  let lastGroup: string | null = null;

  return (
    <div
      className="command-palette__backdrop"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="command-palette" role="dialog" aria-modal="true">
        <input
          ref={inputRef}
          className="command-palette__input"
          value={query}
          placeholder={labels.placeholder}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={onKeyDown}
          aria-label={labels.placeholder}
          autoComplete="off"
          spellCheck={false}
        />

        {rows.length === 0 ? (
          <p className="command-palette__empty">
            {searching ? labels.searching : labels.empty}
          </p>
        ) : (
          <ul className="command-palette__list" ref={listRef}>
            {rows.map((row, index) => {
              const isActive = index === active;
              if (row.kind === "command") {
                const header =
                  row.command.group !== lastGroup ? row.command.group : null;
                lastGroup = row.command.group;
                return (
                  <li
                    key={row.command.id}
                    className={`command-palette__row ${isActive ? "is-active" : ""}`}
                    onPointerEnter={() => setActive(index)}
                    onClick={() => choose(index)}
                  >
                    {header && (
                      <span className="command-palette__group">{header}</span>
                    )}
                    <span className="command-palette__label">
                      {row.command.label}
                    </span>
                    {row.command.hint && (
                      <kbd className="command-palette__hint">
                        {row.command.hint}
                      </kbd>
                    )}
                  </li>
                );
              }

              const header = lastGroup !== labels.symbols ? labels.symbols : null;
              lastGroup = labels.symbols;
              return (
                <li
                  key={`symbol-${row.result.id.symbol}-${row.result.id.exchange ?? ""}`}
                  className={`command-palette__row ${isActive ? "is-active" : ""}`}
                  onPointerEnter={() => setActive(index)}
                  onClick={() => choose(index)}
                >
                  {header && <span className="command-palette__group">{header}</span>}
                  <span className="command-palette__label">
                    <strong>{row.result.id.symbol}</strong>{" "}
                    <span className="muted">{row.result.display_name}</span>
                  </span>
                </li>
              );
            })}
          </ul>
        )}

        <p className="command-palette__footer">{labels.hint}</p>
      </div>
    </div>
  );
};
