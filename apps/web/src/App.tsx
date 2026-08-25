import React, { useCallback, useEffect, useMemo, useState } from "react";

import { TradingChart } from "./components/chart/TradingChart";
import { Logo } from "./components/Logo";
import { AuthPanel } from "./components/account/AuthPanel";
import { AiInsightPanel } from "./components/workspace/AiInsightPanel";
import { AlertsPanel } from "./components/workspace/AlertsPanel";
import { BacktestPanel } from "./components/workspace/BacktestPanel";
import { BotPanel } from "./components/workspace/BotPanel";
import { CryptoPortfolioPanel } from "./components/crypto/CryptoPortfolioPanel";
import { ImportPanel } from "./components/crypto/ImportPanel";
import { TaxPanel } from "./components/crypto/TaxPanel";
import { TransactionsPanel } from "./components/crypto/TransactionsPanel";
import { AppearancePanel } from "./components/workspace/AppearancePanel";
import { BotBuilder } from "./components/workspace/BotBuilder";
import type { Strategy as StrategyDocument } from "./services/strategy";
import { NewsWirePanel } from "./components/workspace/NewsWirePanel";
import { PluginPanel } from "./components/workspace/PluginPanel";
import { GoalPanel } from "./components/workspace/GoalPanel";
import { ModelPicker } from "./components/workspace/ModelPicker";
import { NewsPanel } from "./components/workspace/NewsPanel";
import { OrderTicket } from "./components/workspace/OrderTicket";
import { PortfolioPanel } from "./components/workspace/PortfolioPanel";
import { WatchlistPanel } from "./components/workspace/WatchlistPanel";
import { ServerSetup } from "./components/workspace/ServerSetup";
import {
  SymbolSearch,
  type SelectedInstrument,
} from "./components/workspace/SymbolSearch";
import { useAccount } from "./hooks/useAccount";
import { useAppearance } from "./hooks/useAppearance";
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

/** Mobile tabs. Desktop shows every panel at once. */
type MobileTab =
  | "chart"
  | "ai"
  | "trade"
  | "news"
  | "portfolio"
  | "backtest"
  | "alerts"
  | "goals"
  | "bots"
  | "tax";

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
  // Before an account is signed in, the browser's own preference is a better
  // guess than English. Once there is an account, its stored language wins on
  // every device — that is the point of storing it.
  const [language, setLanguage] = useState<SupportedLanguage>(detectLanguage);
  const [instrument, setInstrument] =
    useState<SelectedInstrument>(DEFAULT_INSTRUMENT);
  const [timeframe, setTimeframe] = useState<Timeframe>("d1");
  const [model, setModel] = useState("ensemble");
  const [horizonSteps, setHorizonSteps] = useState(24);
  const [showForecast, setShowForecast] = useState(true);
  const [showVolume, setShowVolume] = useState(true);
  const [mobileTab, setMobileTab] = useState<MobileTab>("chart");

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

  const instrumentLabel =
    language === "ja" && instrument.displayNameJa
      ? instrument.displayNameJa
      : instrument.displayName;

  const showPanel = (tab: MobileTab) => ({
    "data-mobile-tab": tab,
    "data-mobile-active": mobileTab === tab ? "true" : "false",
  });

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
          <span className={`mode-badge mode-badge--${mode}`}>
            {mode === "demo" ? t.workspace.demoMode : t.workspace.liveMode}
          </span>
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
            onChange={(event) =>
              setLanguage(event.target.value as SupportedLanguage)
            }
            aria-label="Language"
          >
            {LANGUAGES.map((entry) => (
              <option key={entry.code} value={entry.code}>
                {entry.label}
              </option>
            ))}
          </select>

          {user.account ? (
            <button
              type="button"
              className="chip"
              onClick={() => void user.signOut()}
              title={`${t.auth.signedInAs} ${user.account.email}`}
            >
              {t.auth.signOut}
            </button>
          ) : (
            <button
              type="button"
              className="chip"
              onClick={() => setSkippedAuth(false)}
            >
              {t.auth.signIn}
            </button>
          )}
        </div>
      </header>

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

      <main className="workspace__body">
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
          />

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

        <aside className="workspace__side-column">
          {/* Which group of panels to show. The same grouping drives the
              mobile bottom nav, so the two cannot disagree about what a
              tab contains. */}
          <nav className="panel-tabs">
            {(
              [
                ["ai", t.mobileNav.ai],
                ["trade", t.mobileNav.trade],
                ["portfolio", t.mobileNav.portfolio],
                ["alerts", t.alerts.title],
                ["goals", t.goals.title],
                ["bots", t.bots.title],
                ["tax", t.cryptoTax.title],
                ["backtest", t.mobileNav.backtest],
                ["news", t.mobileNav.news],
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

          <div {...sidePanel("portfolio", "portfolio")}>
            <PortfolioPanel
              account={account}
              labels={t.portfolio}
              onSelectSymbol={(symbol, assetClass, exchange) =>
                setInstrument({
                  symbol,
                  assetClass: normalizeAssetClass(assetClass),
                  exchange,
                  displayName: symbol,
                  displayNameJa: null,
                  venue: "us",
                })
              }
            />
          </div>

          <div {...sidePanel("alerts", "alerts")}>
            <AlertsPanel
              signedIn={user.account !== null}
              language={contentLanguage}
              labels={t.alerts}
              pushLabels={t.push}
              locale={locale}
              onSelectSymbol={(symbol, assetClass, exchange) =>
                setInstrument({
                  symbol,
                  assetClass: normalizeAssetClass(assetClass),
                  exchange,
                  displayName: symbol,
                  displayNameJa: null,
                  venue: "us",
                })
              }
            />
          </div>

          <div {...sidePanel("watchlist", "alerts")}>
            <WatchlistPanel
              account={user.account}
              signedIn={user.account !== null}
              labels={t.watchlist}
              onSelectSymbol={(symbol, assetClass, exchange) =>
                setInstrument({
                  symbol,
                  assetClass: normalizeAssetClass(assetClass),
                  exchange,
                  displayName: symbol,
                  displayNameJa: null,
                  venue: "us",
                })
              }
              onRemoveFavorite={(entry) =>
                void user.toggleFavorite(entry)
              }
              onRemoveFromWatchlist={(entry) =>
                void user.toggleWatchlist(entry)
              }
              onSettingsChanged={() => void user.refresh()}
            />
          </div>

          <div {...sidePanel("appearance", "alerts")}>
            <AppearancePanel
              account={user.account}
              language={language}
              onLanguageChange={setLanguage}
              onSaved={() => void user.refresh()}
              onDraftChange={setAppearanceDraft}
              labels={t.appearance}
              panelLabels={t.panelNames}
            />
          </div>

          <div {...sidePanel("goals", "goals")}>
            <GoalPanel language={contentLanguage} labels={t.goals} locale={locale} />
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

          <div {...sidePanel("plugins", "bots")}>
            <PluginPanel
              signedIn={user.account !== null}
              labels={t.plugins}
              onChanged={() => setPluginRevision((value) => value + 1)}
            />
          </div>

          <div {...sidePanel("tax", "tax")}>
            <TaxPanel
              signedIn={user.account !== null}
              language={language}
              locale={locale}
              reloadKey={cryptoRevision}
              labels={t.cryptoTax}
            />
          </div>

          <div {...sidePanel("cryptoHoldings", "tax")}>
            <CryptoPortfolioPanel
              signedIn={user.account !== null}
              locale={locale}
              reloadKey={cryptoRevision}
              labels={t.cryptoPortfolio}
            />
          </div>

          <div {...sidePanel("cryptoImport", "tax")}>
            <ImportPanel
              signedIn={user.account !== null}
              labels={t.cryptoImport}
              onImported={() => setCryptoRevision((value) => value + 1)}
            />
          </div>

          <div {...sidePanel("cryptoTransactions", "tax")}>
            <TransactionsPanel
              signedIn={user.account !== null}
              reloadKey={cryptoRevision}
              labels={t.cryptoTransactions}
              onChanged={() => setCryptoRevision((value) => value + 1)}
            />
          </div>

          <div {...sidePanel("backtest", "backtest")}>
            <BacktestPanel
              instrument={instrument}
              timeframe={timeframe}
              model={model}
              labels={t.backtest}
            />
          </div>

          <div {...sidePanel("wire", "news")}>
            <NewsWirePanel
              signedIn={user.account !== null}
              locale={locale}
              labels={t.wire}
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
            ["ai", t.mobileNav.ai],
            ["trade", t.mobileNav.trade],
            ["portfolio", t.mobileNav.portfolio],
            ["alerts", t.alerts.title],
            ["goals", t.goals.title],
            ["bots", t.bots.title],
            ["tax", t.cryptoTax.title],
            ["backtest", t.mobileNav.backtest],
            ["news", t.mobileNav.news],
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
    </div>
  );
};

export default App;
