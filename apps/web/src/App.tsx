import React, { useCallback, useEffect, useMemo, useState } from "react";

import { TradingChart } from "./components/chart/TradingChart";
import { Logo } from "./components/Logo";
import { AuthPanel } from "./components/account/AuthPanel";
import { AccountMenu } from "./components/workspace/AccountMenu";
import { SceneNav, type Scene } from "./components/workspace/SceneNav";
import { MyPageScene, type Book } from "./scenes/MyPageScene";
import { DemoSetup } from "./components/workspace/DemoSetup";
import { DemoStatusBar } from "./components/workspace/DemoStatusBar";
import {
  fetchDemoSession,
  type DemoSessionResponse,
} from "./services/demo";
import { AiInsightPanel } from "./components/workspace/AiInsightPanel";
import { ArenaPanel } from "./components/workspace/ArenaPanel";
import { BacktestPanel } from "./components/workspace/BacktestPanel";
import { BotPanel } from "./components/workspace/BotPanel";
import { BotBuilder } from "./components/workspace/BotBuilder";
import type { Strategy as StrategyDocument } from "./services/strategy";
import { NewsWirePanel } from "./components/workspace/NewsWirePanel";
import { ModelPicker } from "./components/workspace/ModelPicker";
import { NewsPanel } from "./components/workspace/NewsPanel";
import { OrderTicket } from "./components/workspace/OrderTicket";
import { AssistantPanel } from "./components/workspace/AssistantPanel";
import { CommandPalette, type Command } from "./components/workspace/CommandPalette";
import { useShortcuts } from "./hooks/useShortcuts";
import { ScreenerPanel } from "./components/workspace/ScreenerPanel";
import { ServerSetup } from "./components/workspace/ServerSetup";
import {
  SymbolSearch,
  type SelectedInstrument,
} from "./components/workspace/SymbolSearch";
import { IndicatorPicker } from "./components/chart/IndicatorPicker";
import { useIndicators } from "./hooks/useIndicators";
import { INDICATOR_CATALOG } from "./services/indicators";
import { useAccount } from "./hooks/useAccount";
import { useAppearance } from "./hooks/useAppearance";
import { useSidebarWidth } from "./hooks/useSidebarWidth";
import type { Appearance as AppearanceSettings } from "./services/account";
import { useLiveQuotes } from "./hooks/useLiveQuotes";
import { needsServerAddress } from "./services/endpoint";
import {
  LANGUAGES,
  contentLanguageFor,
  detectLanguage,
  getDictionary,
  isSupported,
  localeFor,
  storeLanguage,
  type SupportedLanguage,
} from "./i18n";
import {
  ApiError,
  fetchAccount,
  fetchForecast,
  fetchModels,
  fetchNewsBriefing,
  fetchTradingMode,
  normalizeAssetClass,
  type ForecastResponse,
  type ModelsResponse,
  type NewsBriefing,
  type PaperAccount,
  type Timeframe,
  type TradingMode,
  type TradingModeInfo,
} from "./services/trading";

const TIMEFRAMES: Timeframe[] = ["m5", "m15", "h1", "h4", "d1", "w1"];

/**
 * Groups of panels in the sidebar, and the tabs of the mobile bottom nav.
 *
 * Deliberately short. Everything that is not something you do *while looking
 * at a chart* — tax, lists, notifications, appearance — lives on My Page
 * instead, so this list stays scannable at a glance.
 */
type MobileTab = "chart" | "ai" | "trade" | "bots" | "backtest" | "news";

const DEFAULT_INSTRUMENT: SelectedInstrument = {
  symbol: "AAPL",
  assetClass: "stock",
  exchange: "NASDAQ",
  displayName: "Apple",
  displayNameJa: "アップル",
  venue: "us",
};

/** Watchlist shown in the ticker strip and subscribed on the live socket. */
const WATCHLIST: SelectedInstrument[] = [
  DEFAULT_INSTRUMENT,
  {
    symbol: "NVDA",
    assetClass: "stock",
    exchange: "NASDAQ",
    displayName: "NVIDIA",
    displayNameJa: "エヌビディア",
    venue: "us",
  },
  {
    symbol: "7203",
    assetClass: "stock",
    exchange: "TSE",
    displayName: "Toyota Motor",
    displayNameJa: "トヨタ自動車",
    venue: "tse",
  },
  {
    symbol: "6758",
    assetClass: "stock",
    exchange: "TSE",
    displayName: "Sony Group",
    displayNameJa: "ソニーグループ",
    venue: "tse",
  },
  {
    symbol: "BTCUSD",
    assetClass: "crypto",
    exchange: null,
    displayName: "Bitcoin",
    displayNameJa: "ビットコイン",
    venue: "crypto",
  },
  {
    symbol: "ETHUSD",
    assetClass: "crypto",
    exchange: null,
    displayName: "Ethereum",
    displayNameJa: "イーサリアム",
    venue: "crypto",
  },
];

export const App: React.FC = () => {
  // Three sources, in order: the device's own remembered choice, then the
  // browser's list, then English. Once an account is signed in its stored
  // language wins on every device -- that is the point of storing it there.
  const [language, setLanguage] = useState<SupportedLanguage>(detectLanguage);
  const [instrument, setInstrument] =
    useState<SelectedInstrument>(DEFAULT_INSTRUMENT);
  const [timeframe, setTimeframe] = useState<Timeframe>("d1");
  const [model, setModel] = useState("ensemble");
  const [horizonSteps, setHorizonSteps] = useState(24);
  const [showForecast, setShowForecast] = useState(true);
  const [showVolume, setShowVolume] = useState(true);
  const [mobileTab, setMobileTab] = useState<MobileTab>("chart");

  // Which top-level screen is showing. Demo and live are separate scenes
  // rather than a toggle, so a balance is never ambiguous about whether it is
  // practice money -- see `SceneNav` for why that matters.
  const [scene, setScene] = useState<Scene>("demo");
  // Which book My Page is showing. Remembered across visits to the page.
  const [book, setBook] = useState<Book>("demo");
  // Set when My Page is opened from the "Settings" item rather than the
  // "My Page" one, so the two menu entries land somewhere different.
  const [myPageSection, setMyPageSection] = useState<"assets" | "appearance">(
    "assets",
  );
  // The demo run. `null` while it is still being fetched; a loaded response
  // whose `session` is null is the state that shows the setup screen, and is
  // a normal state rather than an error.
  const [demo, setDemo] = useState<DemoSessionResponse | null>(null);

  const [forecast, setForecast] = useState<ForecastResponse | null>(null);
  const [briefing, setBriefing] = useState<NewsBriefing | null>(null);
  const [account, setAccount] = useState<PaperAccount | null>(null);
  const [models, setModels] = useState<ModelsResponse | null>(null);
  const [modeInfo, setModeInfo] = useState<TradingModeInfo | null>(null);
  const [mode, setMode] = useState<TradingMode>("demo");

  // `null` while we are still working out whether this build needs one.
  const [awaitingServer, setAwaitingServer] = useState<boolean | null>(null);
  // Someone who declined the sign-in screen still gets the whole product;
  // only the per-account features stay out of reach.
  const [skippedAuth, setSkippedAuth] = useState(false);
  const [loadingChart, setLoadingChart] = useState(true);
  const [loadingNews, setLoadingNews] = useState(true);
  const [chartError, setChartError] = useState<string | null>(null);

  const user = useAccount();
  // Bumped when a plugin is installed or removed, so the bot list
  // below it reloads instead of showing a stale set.
  const [pluginRevision, setPluginRevision] = useState(0);
  // Bumped whenever the crypto history changes, so every derived figure —
  // portfolio, year totals, the transaction list — reloads together rather
  // than one panel showing a stale number beside a fresh one.
  const [cryptoRevision, setCryptoRevision] = useState(0);
  // `null` inside the tuple means "a new bot"; the outer null means the
  // builder is closed, so the two states stay distinguishable.
  const [builder, setBuilder] = useState<{ strategy: StrategyDocument | null } | null>(
    null,
  );
  const sidebar = useSidebarWidth();
  const t = getDictionary(language);
  const locale = localeFor(language);
  // What the server should compose explanations, alerts and news queries in.
  // Narrower than the interface language on purpose: those are generated per
  // request rather than translated once, and the server writes them in
  // English or Japanese.
  const contentLanguage = contentLanguageFor(language);

  // Theme, density, accent and direction colours, written as CSS custom
  // properties on the document root. The unsaved draft wins while the
  // appearance panel is open, so a choice is visible before it is committed.
  const [appearanceDraft, setAppearanceDraft] = useState<AppearanceSettings | null>(
    null,
  );
  useAppearance(appearanceDraft ?? user.account?.settings.appearance);

  const watchSubscriptions = useMemo(
    () =>
      WATCHLIST.map((item) => ({
        symbol: item.symbol,
        assetClass: item.assetClass,
        exchange: item.exchange,
      })),
    [],
  );
  const { quotes, connected } = useLiveQuotes(watchSubscriptions);

  // Adopt the account's saved language once, on sign-in. Changing the picker
  // afterwards must not be undone on the next render.
  const adoptedLanguage = React.useRef(false);
  useEffect(() => {
    if (!adoptedLanguage.current && user.account) {
      adoptedLanguage.current = true;
      // A language this build cannot render would leave a blank interface, so
      // an unknown one falls back rather than being adopted.
      const stored = user.account.settings.language;
      if (isSupported(stored)) setLanguage(stored);
    }
  }, [user.account]);

  /** The instrument on screen, in the shape the account API expects. */
  const currentRef = useMemo(
    () => ({
      symbol: instrument.symbol,
      asset_class: instrument.assetClass,
      exchange: instrument.exchange,
    }),
    [instrument],
  );

  // Overlays and oscillator panes. Fetched separately from the forecast: an
  // indicator changes when a bar closes, not when a tick arrives, so it does
  // not belong on the quote stream's refresh cycle.
  const indicators = useIndicators({
    symbol: instrument.symbol,
    assetClass: instrument.assetClass,
    exchange: instrument.exchange,
    timeframe,
    limit: 300,
  });

  useEffect(() => {
    let cancelled = false;
    needsServerAddress()
      .then((needed) => {
        if (!cancelled) {
          setAwaitingServer(needed);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setAwaitingServer(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const loadChart = useCallback(async () => {
    setLoadingChart(true);
    setChartError(null);
    try {
      const response = await fetchForecast({
        symbol: instrument.symbol,
        assetClass: instrument.assetClass,
        exchange: instrument.exchange,
        timeframe,
        limit: 300,
        horizonSteps,
        model,
        language: contentLanguage,
        includeNews: true,
      });
      setForecast(response);
    } catch (caught) {
      setForecast(null);
      setChartError(
        caught instanceof ApiError ? caught.message : String(caught),
      );
    } finally {
      setLoadingChart(false);
    }
  }, [instrument, timeframe, horizonSteps, model, contentLanguage]);

  const loadNews = useCallback(async () => {
    setLoadingNews(true);
    try {
      setBriefing(
        await fetchNewsBriefing({
          symbol: instrument.symbol,
          assetClass: instrument.assetClass,
          exchange: instrument.exchange,
          language: contentLanguage,
          limit: 12,
        }),
      );
    } catch {
      setBriefing(null);
    } finally {
      setLoadingNews(false);
    }
  }, [instrument, contentLanguage]);

  useEffect(() => {
    if (awaitingServer === false) {
      void loadChart();
    }
  }, [loadChart, awaitingServer]);

  useEffect(() => {
    if (awaitingServer === false) {
      void loadNews();
    }
  }, [loadNews, awaitingServer]);

  useEffect(() => {
    fetchModels(instrument.symbol, timeframe).then(setModels).catch(() => {});
  }, [instrument.symbol, timeframe]);

  // Reloaded whenever the account changes, because the run belongs to the
  // account rather than to the browser.
  useEffect(() => {
    if (!user.account) {
      setDemo(null);
      return;
    }
    let cancelled = false;
    fetchDemoSession()
      .then((response) => {
        if (!cancelled) setDemo(response);
      })
      .catch(() => {
        if (!cancelled) setDemo(null);
      });
    return () => {
      cancelled = true;
    };
  }, [user.account]);

  useEffect(() => {
    fetchTradingMode()
      .then((info) => {
        setModeInfo(info);
        setMode(info.mode);
      })
      .catch(() => {});
    fetchAccount().then(setAccount).catch(() => {});
  }, []);

  // Refresh the account periodically so unrealized P&L tracks the live tape
  // even when the user is not trading.
  useEffect(() => {
    const handle = window.setInterval(() => {
      if (!document.hidden) {
        fetchAccount().then(setAccount).catch(() => {});
      }
    }, 20_000);
    return () => window.clearInterval(handle);
  }, []);

  const livePrice = quotes[instrument.symbol.toUpperCase()]?.price ?? null;
  const chartLastClose = forecast?.candles.length
    ? Number(forecast.candles[forecast.candles.length - 1].close)
    : null;
  // Prefer the streamed price; fall back to the chart's last close so the
  // order ticket still works before the first tick arrives.
  const referencePrice = livePrice ?? chartLastClose;

  const previousClose =
    forecast && forecast.candles.length > 1
      ? Number(forecast.candles[forecast.candles.length - 2].close)
      : null;
  const changePct =
    referencePrice && previousClose && previousClose !== 0
      ? ((referencePrice - previousClose) / previousClose) * 100
      : null;

  // Fills on the instrument currently shown, in the shape the chart marks.
  // Filtered here rather than in the chart so the chart stays a renderer.
  const chartTrades = useMemo(
    () =>
      (account?.orders ?? [])
        .filter(
          (order) =>
            order.instrument.symbol.toUpperCase() ===
            instrument.symbol.toUpperCase(),
        )
        .map((order) => ({
          time: Math.floor(Date.parse(order.created_at) / 1000),
          side: order.side,
          price: order.price,
          quantity: order.quantity,
          // Zero means "this fill realised nothing", which is true of every
          // opening trade -- so it is reported as absent rather than as 0,
          // which would read as a break-even close.
          realizedPnl: order.realized_pnl === 0 ? null : order.realized_pnl,
        })),
    [account?.orders, instrument.symbol],
  );

  const instrumentLabel =
    language === "ja" && instrument.displayNameJa
      ? instrument.displayNameJa
      : instrument.displayName;

  /** Jump the workspace to a symbol, from wherever it was named. */
  const selectSymbol = useCallback(
    (symbol: string, assetClass: string, exchange: string | null) => {
      setInstrument({
        symbol,
        assetClass: normalizeAssetClass(assetClass),
        exchange,
        displayName: symbol,
        displayNameJa: null,
        venue: "us",
      });
      // Naming a symbol means wanting to look at it, so this also leaves
      // whichever screen the name was clicked on.
      setScene((current) =>
        current === "demo" || current === "live" ? current : "demo",
      );
    },
    [],
  );

  const showPanel = (tab: MobileTab) => ({
    "data-mobile-tab": tab,
    "data-mobile-active": mobileTab === tab ? "true" : "false",
  });

  const [paletteOpen, setPaletteOpen] = useState(false);

  /** Jump straight to an instrument the palette resolved. */
  const selectInstrument = useCallback((next: SelectedInstrument) => {
    setInstrument(next);
    setScene((current) =>
      current === "demo" || current === "live" ? current : "demo",
    );
  }, []);

  /**
   * Everything the palette can do.
   *
   * Deliberately built from the same setters the buttons call rather than
   * from a parallel dispatch layer. A palette that reached the state a
   * different way would drift from the buttons, and the bug would be one
   * command behaving unlike its own toolbar equivalent.
   */
  const commands = useMemo<Command[]>(() => {
    const goTo = t.commandPalette.groups.goTo;
    const chartGroup = t.commandPalette.groups.chart;
    const analysis = t.commandPalette.groups.analysis;

    const scenes: Command[] = (
      [
        ["demo", t.scenes.demo],
        ["live", t.scenes.live],
        ["news", t.scenes.news],
        ["community", t.scenes.community],
        ["mypage", t.scenes.mypage],
      ] as const
    ).map(([id, label]) => ({
      id: `scene-${id}`,
      label,
      group: goTo,
      run: () => setScene(id as Scene),
    }));

    const tabs: Command[] = (
      [
        ["chart", t.mobileNav.chart, "c"],
        ["ai", t.mobileNav.ai, undefined],
        ["trade", t.mobileNav.trade, "t"],
        ["bots", t.panelNames.bots, "b"],
        ["backtest", t.mobileNav.backtest, undefined],
        ["news", t.mobileNav.news, "n"],
      ] as const
    ).map(([id, label, hint]) => ({
      id: `tab-${id}`,
      label,
      group: goTo,
      hint,
      run: () => {
        setMobileTab(id as MobileTab);
        setScene((current) =>
          current === "demo" || current === "live" ? current : "demo",
        );
      },
    }));

    const timeframes: Command[] = TIMEFRAMES.map((option) => ({
      id: `timeframe-${option}`,
      label: `${t.commandPalette.timeframe} ${option.toUpperCase()}`,
      group: chartGroup,
      keywords: option,
      run: () => setTimeframe(option),
    }));

    return [
      ...scenes,
      ...tabs,
      ...timeframes,
      {
        id: "toggle-forecast",
        label: t.commandPalette.toggleForecast,
        group: chartGroup,
        keywords: "ai prediction",
        run: () => setShowForecast((value) => !value),
      },
      {
        id: "toggle-volume",
        label: t.commandPalette.toggleVolume,
        group: chartGroup,
        run: () => setShowVolume((value) => !value),
      },
      {
        id: "clear-indicators",
        label: t.commandPalette.clearIndicators,
        group: chartGroup,
        keywords: "sma ema rsi macd",
        run: () => indicators.clear(),
      },
      ...INDICATOR_CATALOG.map((entry) => ({
        id: `indicator-${entry.spec}`,
        label: `${t.commandPalette.toggleIndicator} ${
          (t.indicators.catalog as Record<string, string>)[entry.labelKey] ??
          entry.fallback
        }`,
        group: chartGroup,
        keywords: entry.spec,
        run: () => indicators.toggle(entry.spec),
      })),
      {
        id: "open-assistant",
        label: t.assistant.title,
        group: analysis,
        keywords: "ask question chat research",
        run: () => {
          setMobileTab("ai");
          setScene((current) =>
            current === "demo" || current === "live" ? current : "demo",
          );
        },
      },
      {
        id: "open-screener",
        label: t.screener.title,
        group: analysis,
        keywords: "screen scan filter",
        run: () => {
          setMobileTab("ai");
          setScene((current) =>
            current === "demo" || current === "live" ? current : "demo",
          );
        },
      },
    ];
  }, [t, indicators]);

  // `/` focuses the search box the header already renders; the palette owns
  // the rest. The handlers object is memoised because the hook re-binds its
  // listener whenever it changes, and a fresh object per render would rebind
  // on every keystroke elsewhere in the app.
  const shortcutHandlers = useMemo(
    () => ({
      onPalette: () => setPaletteOpen((open) => !open),
      onSearch: () => {
        // The search input only exists while the panel is open, and the panel
        // autofocuses it. So the shortcut opens the panel rather than
        // reaching for a field that is not in the document yet — and does
        // nothing if it is already open, since clicking would close it.
        const trigger = document.querySelector<HTMLButtonElement>(
          "[data-symbol-search-trigger]",
        );
        if (trigger?.getAttribute("aria-expanded") === "false") {
          trigger.click();
        }
      },
      onChart: () => setMobileTab("chart"),
      onPortfolio: () => setScene("mypage"),
      onNews: () => setMobileTab("news"),
      onTrade: () => setMobileTab("trade"),
      onBots: () => setMobileTab("bots"),
      onHelp: () => setPaletteOpen(true),
    }),
    [],
  );

  useShortcuts(shortcutHandlers);

  /**
   * Attributes for one side-column panel.
   *
   * `panel` is the stable id the appearance settings order and hide by;
   * `tab` is which mobile tab it belongs to. They are different things —
   * several panels share the Alerts tab — so both are needed.
   *
   * Hidden panels are marked `hidden` rather than unmounted: the component
   * keeps running, which is the whole reason hiding one is safe. Order comes
   * from CSS `order` on a flex column, so reordering costs no re-render.
   */
  /*
   * Which group the sidebar shows.
   *
   * `chart` is a real choice on a phone, where the chart is one tab among
   * several. On a desktop the chart is always on screen, so `chart` would
   * mean an empty sidebar — it falls through to the first group instead.
   */
  const sidebarTab: MobileTab = mobileTab === "chart" ? "ai" : mobileTab;

  const sidePanel = (panel: string, tab: MobileTab) => {
    const layout = appearanceDraft ?? user.account?.settings.appearance;
    const index = layout?.panel_order.indexOf(panel) ?? -1;
    return {
      "data-mobile-tab": tab,
      "data-mobile-active": sidebarTab === tab ? "true" : "false",
      "data-panel": panel,
      hidden: layout?.hidden_panels.includes(panel) ?? false,
      style: index >= 0 ? { order: index } : undefined,
    };
  };

  if (awaitingServer === null) {
    return <div className="workspace workspace--booting" />;
  }

  if (awaitingServer) {
    return (
      <ServerSetup
        labels={t.serverSetup}
        onConnected={() => setAwaitingServer(false)}
      />
    );
  }

  if (user.loading) {
    return <div className="workspace workspace--booting" />;
  }

  if (!user.account && !skippedAuth) {
    return (
      <AuthPanel
        labels={t.auth}
        error={user.error}
        onSignIn={user.signIn}
        onSignUp={user.signUp}
        onSkip={() => setSkippedAuth(true)}
      />
    );
  }

  return (
    <div className="workspace">
      <header className="workspace__topbar">
        <div className="workspace__brand">
          <Logo size={26} />
          <span className="workspace__brand-name">{t.brand}</span>
        </div>

        <SceneNav scene={scene} labels={t.scenes} onChange={setScene} />

        <CommandPalette
          open={paletteOpen}
          onClose={() => setPaletteOpen(false)}
          commands={commands}
          labels={t.commandPalette}
          language={contentLanguage}
          onSelectSymbol={selectInstrument}
        />

        <SymbolSearch
          current={instrument}
          language={contentLanguage}
          labels={t.symbolSearch}
          onSelect={setInstrument}
        />

        <div className="workspace__price">
          <span className="workspace__price-value mono">
            {referencePrice !== null
              ? referencePrice.toLocaleString(locale, {
                  minimumFractionDigits: 2,
                  maximumFractionDigits: 2,
                })
              : "—"}
          </span>
          {changePct !== null && (
            <span className={changePct >= 0 ? "up" : "down"}>
              {changePct >= 0 ? "+" : ""}
              {changePct.toFixed(2)}%
            </span>
          )}
          <span
            className={`stream-dot ${connected ? "stream-dot--live" : ""}`}
            title={connected ? t.workspace.streamLive : t.workspace.streamDown}
          />
        </div>

        <div className="workspace__topbar-right">
          {user.account && (
            <>
              <button
                type="button"
                className={`star-button ${user.isFavorite(currentRef) ? "star-button--on" : ""}`}
                onClick={() => void user.toggleFavorite(currentRef)}
                title={
                  user.isFavorite(currentRef) ? t.star.remove : t.star.add
                }
              >
                ★
              </button>
              <button
                type="button"
                className={`star-button ${user.isWatched(currentRef) ? "star-button--on" : ""}`}
                onClick={() => void user.toggleWatchlist(currentRef)}
                title={
                  user.isWatched(currentRef) ? t.star.unwatch : t.star.watch
                }
              >
                AI
              </button>
            </>
          )}

          <select
            className="language-select"
            value={language}
            onChange={(event) => {
              const chosen = event.target.value as SupportedLanguage;
              setLanguage(chosen);
              // Remembered on the device as well as applied now, so the
              // choice survives a reload and a signed-out visit. The account
              // copy is written by the appearance panel, which is where a
              // signed-in user changes it for every device.
              storeLanguage(chosen);
            }}
            aria-label="Language"
          >
            {LANGUAGES.map((entry) => (
              <option key={entry.code} value={entry.code}>
                {entry.label}
              </option>
            ))}
          </select>

          <AccountMenu
            email={user.account?.email ?? null}
            labels={{ ...t.accountMenu, signedInAs: t.auth.signedInAs }}
            onMyPage={() => {
              setMyPageSection("assets");
              setScene("mypage");
            }}
            onSettings={() => {
              setMyPageSection("appearance");
              setScene("mypage");
            }}
            onSignOut={() => void user.signOut()}
            onSignIn={() => setSkippedAuth(false)}
          />
        </div>
      </header>

      {/* Demo and live show the same chart and the same tools. They are
          separate scenes so that everything *below* the chart -- the
          balance, the positions, the order ticket -- can never be
          mistaken for the other book's. */}
      {/* Entering the demo scene without a target shows the setup screen
          instead of the workspace. Everything on the demo screen is measured
          against the target, so there is nothing meaningful to show until
          there is one. */}
      {scene === "demo" && user.account && demo && !demo.session ? (
        <DemoSetup
          startingEquity={demo.current_equity}
          baseCurrency={demo.base_currency}
          locale={locale}
          signedIn={user.account !== null}
          labels={t.demoSetup}
          onStarted={setDemo}
        />
      ) : scene === "demo" || scene === "live" ? (
        <>
        {scene === "demo" && demo?.session && demo.progress && (
          <DemoStatusBar
            session={demo.session}
            progress={demo.progress}
            baseCurrency={demo.base_currency}
            locale={locale}
            labels={t.demoStatus}
            currentInstrument={{
              symbol: instrument.symbol,
              asset_class: instrument.assetClass,
              exchange: instrument.exchange,
            }}
            onChanged={setDemo}
          />
        )}
        <div className="ticker-strip">
          {WATCHLIST.map((item) => {
            const quote = quotes[item.symbol.toUpperCase()];
            const active = item.symbol === instrument.symbol;
            return (
              <button
                key={item.symbol}
                type="button"
                className={`ticker ${active ? "ticker--active" : ""}`}
                onClick={() => setInstrument(item)}
              >
                <span className="ticker__symbol">{item.symbol}</span>
                <span className="ticker__price mono">
                  {quote ? quote.price.toFixed(2) : "—"}
                </span>
              </button>
            );
          })}
        </div>

        <main
          className="workspace__body"
          style={{ "--side-width": `${sidebar.width}px` } as React.CSSProperties}
        >
          <section className="workspace__chart-column" {...showPanel("chart")}>
            <div className="chart-toolbar">
              <div className="chart-toolbar__group">
                {TIMEFRAMES.map((option) => (
                  <button
                    key={option}
                    type="button"
                    className={`chip ${timeframe === option ? "chip--active" : ""}`}
                    onClick={() => setTimeframe(option)}
                  >
                    {option.toUpperCase()}
                  </button>
                ))}
              </div>

              <ModelPicker
                models={models}
                selected={model}
                symbol={instrument.symbol}
                timeframe={timeframe}
                language={contentLanguage}
                labels={t.modelPicker}
                onSelect={setModel}
              />

              <label className="field field--inline">
                <span>{t.workspace.horizon}</span>
                <select
                  value={horizonSteps}
                  onChange={(event) =>
                    setHorizonSteps(Number(event.target.value))
                  }
                >
                  {[6, 12, 24, 48, 96].map((value) => (
                    <option key={value} value={value}>
                      {value}
                    </option>
                  ))}
                </select>
              </label>

              <IndicatorPicker
                selected={indicators.selected}
                onToggle={indicators.toggle}
                onClear={indicators.clear}
                oscillatorsFull={indicators.oscillatorsFull}
                labels={t.indicators}
              />

              <div className="chart-toolbar__group">
                <button
                  type="button"
                  className={`chip ${showForecast ? "chip--active" : ""}`}
                  onClick={() => setShowForecast((value) => !value)}
                >
                  {t.workspace.aiForecast}
                </button>
                <button
                  type="button"
                  className={`chip ${showVolume ? "chip--active" : ""}`}
                  onClick={() => setShowVolume((value) => !value)}
                >
                  {t.workspace.volume}
                </button>
              </div>
            </div>

            <div className="chart-title">
              <strong>{instrument.symbol}</strong>
              <span className="muted">{instrumentLabel}</span>
              {forecast && (
                <span className="muted small">
                  {t.workspace.source}: {forecast.source} ·{" "}
                  {forecast.candles.length} {t.workspace.bars}
                </span>
              )}
            </div>

            {chartError && (
              <p className="feedback feedback--error">{chartError}</p>
            )}
            {loadingChart && !forecast && (
              <p className="muted">{t.workspace.loadingChart}</p>
            )}

            <TradingChart
              candles={forecast?.candles ?? []}
              forecast={forecast?.forecast ?? null}
              showForecast={showForecast}
              showVolume={showVolume}
              locale={locale}
              height={480}
              symbol={instrument.symbol}
              timeframe={timeframe}
              drawingLabels={t.drawingTools}
              chartStyle={
                (appearanceDraft ?? user.account?.settings.appearance)
                  ?.chart_style ?? "candles"
              }
              trades={chartTrades}
              markPrice={referencePrice}
              indicators={indicators.data}
            />

            {indicators.error && (
              <p className="feedback feedback--warn">
                {t.indicators.failed}: {indicators.error}
              </p>
            )}

            {showForecast && forecast && (
              <div className="chart-legend">
                <span className="chart-legend__item chart-legend__item--real">
                  {t.workspace.legendReal}
                </span>
                <span className="chart-legend__item chart-legend__item--median">
                  {t.workspace.legendMedian}
                </span>
                <span className="chart-legend__item chart-legend__item--band-inner">
                  {t.workspace.legendBandInner}
                </span>
                <span className="chart-legend__item chart-legend__item--band">
                  {t.workspace.legendBand}
                </span>
                <span className="chart-legend__item chart-legend__item--scenarios">
                  {t.workspace.legendScenarios}
                </span>
              </div>
            )}
          </section>

          {/* The handle sits between the columns and drives the grid's second
              track. It is a separator rather than a button, and takes arrow
              keys, so resizing is not mouse-only. */}
          <div
            className={`sidebar-resizer ${sidebar.dragging ? "is-dragging" : ""}`}
            role="separator"
            aria-orientation="vertical"
            aria-label={t.sidebar.resize}
            aria-valuenow={sidebar.width}
            tabIndex={0}
            onPointerDown={sidebar.onPointerDown}
            onKeyDown={sidebar.onKeyDown}
            onDoubleClick={sidebar.reset}
            title={t.sidebar.resize}
          />

          <aside className="workspace__side-column">
            {/* Which group of panels to show. The same grouping drives the
                mobile bottom nav, so the two cannot disagree about what a
                tab contains. */}
            <nav className="panel-tabs">
              {(
                [
                  ["ai", t.sidebarNav.ai],
                  ["trade", t.sidebarNav.trade],
                  ["bots", t.sidebarNav.bots],
                  ["backtest", t.sidebarNav.backtest],
                  ["news", t.sidebarNav.news],
                ] as Array<[MobileTab, string]>
              ).map(([tab, label]) => (
                <button
                  key={tab}
                  type="button"
                  className={`panel-tabs__item ${sidebarTab === tab ? "is-active" : ""}`}
                  onClick={() => setMobileTab(tab)}
                  aria-pressed={sidebarTab === tab}
                >
                  {label}
                </button>
              ))}
            </nav>

            <div {...sidePanel("ai", "ai")}>
              <AiInsightPanel
                forecast={forecast}
                language={contentLanguage}
                labels={t.aiInsight}
                distributionLabels={t.returnDistribution}
                attributionLabels={t.attribution}
              />
            </div>

            <div {...sidePanel("trade", "trade")}>
              <OrderTicket
                instrument={instrument}
                lastPrice={referencePrice}
                account={account}
                modeInfo={modeInfo}
                mode={mode}
                labels={t.orderTicket}
                onAccountChange={setAccount}
              />
            </div>

            <div {...sidePanel("bots", "bots")}>
              {builder && (
                <BotBuilder
                  signedIn={user.account !== null}
                  initialSymbol={{
                    symbol: instrument.symbol,
                    asset_class: instrument.assetClass,
                    exchange: instrument.exchange ?? null,
                  }}
                  editing={builder.strategy}
                  labels={t.builder}
                  conditionLabels={t.conditions}
                  onSaved={() => setPluginRevision((value) => value + 1)}
                  onClose={() => setBuilder(null)}
                />
              )}
              <BotPanel
                labels={t.bots}
                signedIn={user.account !== null}
                reloadKey={pluginRevision}
                onEdit={(strategy) => setBuilder({ strategy })}
              />
            </div>

            <div {...sidePanel("assistant", "ai")}>
              <AssistantPanel
                labels={t.assistant}
                symbol={instrument.symbol}
                assetClass={instrument.assetClass}
                exchange={instrument.exchange}
                timeframe={timeframe}
                language={contentLanguage}
              />
            </div>

            <div {...sidePanel("screener", "ai")}>
              <ScreenerPanel
                labels={t.screener}
                locale={locale}
                timeframe={timeframe}
                onSelectSymbol={selectSymbol}
              />
            </div>

            <div {...sidePanel("backtest", "backtest")}>
              <BacktestPanel
                instrument={instrument}
                timeframe={timeframe}
                model={model}
                labels={t.backtest}
              />
              <ArenaPanel
                instrument={instrument}
                timeframe={timeframe}
                locale={locale}
                labels={t.arena}
              />
            </div>

            <div {...sidePanel("wire", "news")}>
              <NewsWirePanel
                signedIn={user.account !== null}
                locale={locale}
                labels={t.wire}
                readerLabels={t.articleReader}
                reloadKey={user.account?.favorites.length ?? 0}
              />
            </div>

            <div {...sidePanel("news", "news")}>
              <NewsPanel
                briefing={briefing}
                loading={loadingNews}
                labels={t.news}
                locale={locale}
              />
            </div>
          </aside>
        </main>

        <nav className="mobile-nav">
          {(
            [
              ["chart", t.mobileNav.chart],
              ["ai", t.sidebarNav.ai],
              ["trade", t.sidebarNav.trade],
              ["bots", t.sidebarNav.bots],
              ["backtest", t.sidebarNav.backtest],
              ["news", t.sidebarNav.news],
            ] as Array<[MobileTab, string]>
          ).map(([tab, label]) => (
            <button
              key={tab}
              type="button"
              className={`mobile-nav__item ${mobileTab === tab ? "is-active" : ""}`}
              onClick={() => setMobileTab(tab)}
            >
              {label}
            </button>
          ))}
        </nav>
        </>
      ) : scene === "mypage" ? (
        <MyPageScene
          t={t}
          locale={locale}
          language={language}
          contentLanguage={contentLanguage}
          signedIn={user.account !== null}
          account={user.account}
          paperAccount={account}
          cryptoRevision={cryptoRevision}
          book={book}
          initialSection={myPageSection}
          onBookChange={setBook}
          onCryptoChanged={() => setCryptoRevision((value) => value + 1)}
          onAppearanceDraft={setAppearanceDraft}
          onLanguageChange={setLanguage}
          onAccountRefresh={() => void user.refresh()}
          onSelectSymbol={selectSymbol}
        />
      ) : scene === "news" ? (
        <section className="scene-page">
          <NewsWirePanel
            signedIn={user.account !== null}
            locale={locale}
            labels={t.wire}
            readerLabels={t.articleReader}
            reloadKey={user.account?.favorites.length ?? 0}
          />
        </section>
      ) : (
        <section className="scene-page">
          <div className="panel">
            <h2 className="panel__title">{t.community.title}</h2>
            <p className="muted">{t.community.notBuilt}</p>
          </div>
        </section>
      )}
    </div>
  );
};

export default App;
