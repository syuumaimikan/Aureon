import React, { useState, useEffect } from "react";
import { AnalysisSummaryCard } from "./components/AnalysisSummaryCard";
import { BacktestLeaderboardCard } from "./components/BacktestLeaderboardCard";
import { BacktestModelComparisonCard } from "./components/BacktestModelComparisonCard";
import { BacktestModelLeaderboardCard } from "./components/BacktestModelLeaderboardCard";
import { BacktestSummaryCard } from "./components/BacktestSummaryCard";
import { Header } from "./components/Header";
import { InstrumentCatalogCard } from "./components/InstrumentCatalogCard";
import { MobileWatchlistCard } from "./components/MobileWatchlistCard";
import { MarketPreviewCard } from "./components/MarketPreviewCard";
import { ModelComparisonCard } from "./components/ModelComparisonCard";
import { Navigation } from "./components/Navigation";
import { PaperTradingCard } from "./components/PaperTradingCard";
import { PredictionWorkbenchCard } from "./components/PredictionWorkbenchCard";
import { RealtimeQuotesCard } from "./components/RealtimeQuotesCard";
import { RunHistoryCard } from "./components/RunHistoryCard";
import { StatusCard } from "./components/StatusCard";
import { SyncHistoryCard } from "./components/SyncHistoryCard";
import { getDictionary, SupportedLanguage } from "./i18n";
import {
  AnalysisHistoryResponse,
  AnalysisSignalResponse,
  ApiMeta,
  BacktestHistoryResponse,
  BacktestLeaderboardResponse,
  BacktestModelComparisonResponse,
  BacktestModelLeaderboardResponse,
  BacktestRunResponse,
  CandleSnapshot,
  fetchAnalysisHistory,
  fetchAnalysisPreview,
  fetchBacktestHistory,
  fetchBacktestLeaderboard,
  fetchBacktestModelComparison,
  fetchBacktestModelLeaderboard,
  fetchBacktestPreview,
  fetchHealth,
  fetchInstrumentCatalog,
  fetchLiveStockBoard,
  fetchMeta,
  fetchPaperTradeHistory,
  fetchPaperTradingState,
  fetchSampleCandles,
  fetchSyncHistory,
  HealthStatus,
  InstrumentCatalog,
  LiveQuoteBoardResponse,
  PaperTradeHistoryResponse,
  PaperTradingState,
  SyncHistoryResponse,
} from "./services/api";

export const App: React.FC = () => {
  const [lang, setLang] = useState<SupportedLanguage>("en");
  const [activeTab, setActiveTab] = useState<string>("dashboard");
  const [health, setHealth] = useState<HealthStatus | null>(null);
  const [meta, setMeta] = useState<ApiMeta | null>(null);
  const [marketSnapshot, setMarketSnapshot] = useState<CandleSnapshot | null>(
    null,
  );
  const [instrumentCatalog, setInstrumentCatalog] =
    useState<InstrumentCatalog | null>(null);
  const [analysisSummary, setAnalysisSummary] =
    useState<AnalysisSignalResponse | null>(null);
  const [backtestSummary, setBacktestSummary] =
    useState<BacktestRunResponse | null>(null);
  const [backtestLeaderboard, setBacktestLeaderboard] =
    useState<BacktestLeaderboardResponse | null>(null);
  const [backtestModelComparison, setBacktestModelComparison] =
    useState<BacktestModelComparisonResponse | null>(null);
  const [backtestModelLeaderboard, setBacktestModelLeaderboard] =
    useState<BacktestModelLeaderboardResponse | null>(null);
  const [paperTradingState, setPaperTradingState] =
    useState<PaperTradingState | null>(null);
  const [syncHistory, setSyncHistory] = useState<SyncHistoryResponse | null>(
    null,
  );
  const [analysisHistory, setAnalysisHistory] =
    useState<AnalysisHistoryResponse | null>(null);
  const [backtestHistory, setBacktestHistory] =
    useState<BacktestHistoryResponse | null>(null);
  const [paperTradeHistory, setPaperTradeHistory] =
    useState<PaperTradeHistoryResponse | null>(null);
  const [liveStockBoard, setLiveStockBoard] =
    useState<LiveQuoteBoardResponse | null>(null);
  const [error, setError] = useState<string | null>(null);

  const t = getDictionary(lang);

  const refreshBackendStatus = async () => {
    const results = await Promise.allSettled([
      fetchHealth(),
      fetchMeta(),
      fetchSampleCandles(),
      fetchInstrumentCatalog(),
      fetchAnalysisPreview(),
      fetchBacktestPreview(),
      fetchPaperTradingState(),
      fetchSyncHistory(),
      fetchAnalysisHistory(),
      fetchBacktestHistory(),
      fetchBacktestLeaderboard(),
      fetchBacktestModelComparison(),
      fetchBacktestModelLeaderboard(),
      fetchPaperTradeHistory(),
      fetchLiveStockBoard(),
    ]);

    const [
      healthResult,
      metaResult,
      candleResult,
      catalogResult,
      analysisResult,
      backtestResult,
      paperTradingResult,
      syncHistoryResult,
      analysisHistoryResult,
      backtestHistoryResult,
      backtestLeaderboardResult,
      backtestModelComparisonResult,
      backtestModelLeaderboardResult,
      paperTradeHistoryResult,
      liveStockBoardResult,
    ] = results;

    setHealth(healthResult.status === "fulfilled" ? healthResult.value : null);
    setMeta(metaResult.status === "fulfilled" ? metaResult.value : null);
    setMarketSnapshot(
      candleResult.status === "fulfilled" ? candleResult.value : null,
    );
    setInstrumentCatalog(
      catalogResult.status === "fulfilled" ? catalogResult.value : null,
    );
    setAnalysisSummary(
      analysisResult.status === "fulfilled" ? analysisResult.value : null,
    );
    setBacktestSummary(
      backtestResult.status === "fulfilled" ? backtestResult.value : null,
    );
    setPaperTradingState(
      paperTradingResult.status === "fulfilled"
        ? paperTradingResult.value
        : null,
    );
    setSyncHistory(
      syncHistoryResult.status === "fulfilled" ? syncHistoryResult.value : null,
    );
    setAnalysisHistory(
      analysisHistoryResult.status === "fulfilled"
        ? analysisHistoryResult.value
        : null,
    );
    setBacktestHistory(
      backtestHistoryResult.status === "fulfilled"
        ? backtestHistoryResult.value
        : null,
    );
    setBacktestLeaderboard(
      backtestLeaderboardResult.status === "fulfilled"
        ? backtestLeaderboardResult.value
        : null,
    );
    setBacktestModelComparison(
      backtestModelComparisonResult.status === "fulfilled"
        ? backtestModelComparisonResult.value
        : null,
    );
    setBacktestModelLeaderboard(
      backtestModelLeaderboardResult.status === "fulfilled"
        ? backtestModelLeaderboardResult.value
        : null,
    );
    setPaperTradeHistory(
      paperTradeHistoryResult.status === "fulfilled"
        ? paperTradeHistoryResult.value
        : null,
    );
    setLiveStockBoard(
      liveStockBoardResult.status === "fulfilled"
        ? liveStockBoardResult.value
        : null,
    );

    const errors: string[] = [];
    const resultEntries: Array<{
      label: string;
      result: PromiseSettledResult<unknown>;
    }> = [
      { label: "health", result: healthResult },
      { label: "meta", result: metaResult },
      { label: "market preview", result: candleResult },
      { label: "instrument catalog", result: catalogResult },
      { label: "analysis summary", result: analysisResult },
      { label: "backtest summary", result: backtestResult },
      { label: "paper trading", result: paperTradingResult },
      { label: "sync history", result: syncHistoryResult },
      { label: "analysis history", result: analysisHistoryResult },
      { label: "backtest history", result: backtestHistoryResult },
      { label: "backtest leaderboard", result: backtestLeaderboardResult },
      {
        label: "backtest model comparison",
        result: backtestModelComparisonResult,
      },
      {
        label: "backtest model leaderboard",
        result: backtestModelLeaderboardResult,
      },
      { label: "paper trade history", result: paperTradeHistoryResult },
      { label: "live stock board", result: liveStockBoardResult },
    ];

    resultEntries.forEach(({ label, result }) => {
      if (result.status === "rejected") {
        errors.push(
          `${label}: ${result.reason instanceof Error ? result.reason.message : "Unknown error"}`,
        );
      }
    });

    setError(errors.length > 0 ? errors.join(" | ") : null);
  };

  useEffect(() => {
    const refreshIfVisible = () => {
      if (!document.hidden) {
        void refreshBackendStatus();
      }
    };

    void refreshBackendStatus();
    const interval = setInterval(refreshIfVisible, 15000);
    document.addEventListener("visibilitychange", refreshIfVisible);

    return () => {
      clearInterval(interval);
      document.removeEventListener("visibilitychange", refreshIfVisible);
    };
  }, []);

  return (
    <div
      className="app-shell"
      style={{ minHeight: "100vh", display: "flex", flexDirection: "column" }}
    >
      <Header
        language={lang}
        onLanguageChange={setLang}
        brand={t.brand}
        tagline={t.tagline}
      />
      <Navigation
        navItems={t.nav}
        activeTab={activeTab}
        onTabSelect={setActiveTab}
      />
      <main className="app-main" style={{ padding: "2rem", flex: 1 }}>
        <h2
          style={{ fontSize: "1.25rem", fontWeight: 600, marginBottom: "1rem" }}
        >
          {t.nav[activeTab as keyof typeof t.nav] || activeTab}
        </h2>
        <div
          className="dashboard-grid"
          style={{
            display: "grid",
            gridTemplateColumns: "repeat(auto-fit, minmax(320px, 450px))",
            gap: "1rem",
          }}
        >
          {(activeTab === "dashboard" || activeTab === "settings") && (
            <StatusCard
              status={health}
              meta={meta}
              error={error}
              labels={{
                backend: t.status.backend,
                connected: t.status.connected,
                disconnected: t.status.disconnected,
                enabled: t.status.enabled,
                disabled: t.status.disabled,
                uptime: t.status.uptime,
                version: t.status.version,
                environment: t.status.environment,
                languages: t.status.languages,
                assetClasses: t.status.assetClasses,
                database: t.status.database,
                marketData: t.status.marketData,
                auth: t.status.auth,
                paper: t.status.paper,
                autoSync: t.status.autoSync,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "markets") && (
            <MarketPreviewCard
              snapshot={marketSnapshot}
              error={error}
              labels={{
                title: t.marketPreview.title,
                source: t.marketPreview.source,
                symbol: t.marketPreview.symbol,
                timeframe: t.marketPreview.timeframe,
                candles: t.marketPreview.candles,
                latestClose: t.marketPreview.latestClose,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "markets") && (
            <RealtimeQuotesCard
              quotes={liveStockBoard?.items ?? []}
              error={error}
              labels={{
                title: t.realtimeQuotes.title,
                empty: t.realtimeQuotes.empty,
                price: t.realtimeQuotes.price,
                bid: t.realtimeQuotes.bid,
                ask: t.realtimeQuotes.ask,
                time: t.realtimeQuotes.time,
              }}
            />
          )}

          {activeTab === "aiAnalysis" && (
            <PredictionWorkbenchCard
              labels={{
                title: t.predictionWorkbench.title,
                symbol: t.predictionWorkbench.symbol,
                assetClass: t.predictionWorkbench.assetClass,
                exchange: t.predictionWorkbench.exchange,
                timeframe: t.predictionWorkbench.timeframe,
                horizon: t.predictionWorkbench.horizon,
                run: t.predictionWorkbench.run,
                running: t.predictionWorkbench.running,
                source: t.predictionWorkbench.source,
                price: t.predictionWorkbench.price,
                signal: t.predictionWorkbench.signal,
                confidence: t.predictionWorkbench.confidence,
                action: t.predictionWorkbench.action,
                risk: t.predictionWorkbench.risk,
                presets: t.predictionWorkbench.presets,
                save: t.predictionWorkbench.save,
                saved: t.predictionWorkbench.saved,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "aiAnalysis") && (
            <MobileWatchlistCard
              labels={{
                title: t.mobileWatchlist.title,
                empty: t.mobileWatchlist.empty,
                signal: t.mobileWatchlist.signal,
                confidence: t.mobileWatchlist.confidence,
                action: t.mobileWatchlist.action,
                price: t.mobileWatchlist.price,
                refresh: t.mobileWatchlist.refresh,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "aiAnalysis") && (
            <AnalysisSummaryCard
              summary={analysisSummary}
              error={error}
              labels={{
                title: t.analysisSummary.title,
                source: t.analysisSummary.source,
                regime: t.analysisSummary.regime,
                signal: t.analysisSummary.signal,
                confidence: t.analysisSummary.confidence,
                risk: t.analysisSummary.risk,
                action: t.analysisSummary.action,
                tradeable: t.analysisSummary.tradeable,
                yes: t.common.yes,
                no: t.common.no,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "aiAnalysis") && (
            <ModelComparisonCard
              comparison={analysisSummary?.comparison ?? null}
              error={error}
              labels={{
                title: t.modelComparison.title,
                primary: t.modelComparison.primary,
                consensus: t.modelComparison.consensus,
                agreement: t.modelComparison.agreement,
                disagreement: t.modelComparison.disagreement,
                expectedReturn: t.modelComparison.expectedReturn,
                signal: t.modelComparison.signal,
                confidence: t.modelComparison.confidence,
                models: t.modelComparison.models,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "backtesting") && (
            <BacktestSummaryCard
              summary={backtestSummary}
              error={error}
              labels={{
                title: t.backtestSummary.title,
                source: t.backtestSummary.source,
                model: t.backtestSummary.model,
                decisions: t.backtestSummary.decisions,
                trades: t.backtestSummary.trades,
                totalReturn: t.backtestSummary.totalReturn,
                winRate: t.backtestSummary.winRate,
                maxDrawdown: t.backtestSummary.maxDrawdown,
                directionalAccuracy: t.backtestSummary.directionalAccuracy,
                signalCoverage: t.backtestSummary.signalCoverage,
                averageTradeReturn: t.backtestSummary.averageTradeReturn,
                profitFactor: t.backtestSummary.profitFactor,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "backtesting") && (
            <BacktestLeaderboardCard
              leaderboard={backtestLeaderboard}
              error={error}
              labels={{
                title: t.backtestLeaderboard.title,
                empty: t.backtestLeaderboard.empty,
                symbol: t.backtestLeaderboard.source,
                model: t.backtestLeaderboard.model,
                score: t.backtestLeaderboard.score,
                totalReturn: t.backtestLeaderboard.totalReturn,
                directionalAccuracy: t.backtestLeaderboard.directionalAccuracy,
                maxDrawdown: t.backtestLeaderboard.maxDrawdown,
                benchmarkReturn: t.backtestLeaderboard.benchmarkReturn,
                excessReturn: t.backtestLeaderboard.excessReturn,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "backtesting") && (
            <BacktestModelComparisonCard
              comparison={backtestModelComparison}
              error={error}
              labels={{
                title: t.backtestModelComparison.title,
                winner: t.backtestModelComparison.winner,
                score: t.backtestModelComparison.score,
                totalReturn: t.backtestModelComparison.totalReturn,
                directionalAccuracy:
                  t.backtestModelComparison.directionalAccuracy,
                profitFactor: t.backtestModelComparison.profitFactor,
                excessReturn: t.backtestModelComparison.excessReturn,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "backtesting") && (
            <BacktestModelLeaderboardCard
              leaderboard={backtestModelLeaderboard}
              error={error}
              labels={{
                title: t.backtestModelLeaderboard.title,
                empty: t.backtestModelLeaderboard.empty,
                model: t.backtestModelLeaderboard.model,
                score: t.backtestModelLeaderboard.score,
                totalReturn: t.backtestModelLeaderboard.totalReturn,
                excessReturn: t.backtestModelLeaderboard.excessReturn,
              }}
            />
          )}

          {(activeTab === "markets" || activeTab === "settings") && (
            <InstrumentCatalogCard
              catalog={instrumentCatalog}
              error={error}
              labels={{
                title: t.instrumentCatalog.title,
                total: t.instrumentCatalog.total,
                empty: t.instrumentCatalog.empty,
              }}
            />
          )}

          {(activeTab === "dashboard" || activeTab === "portfolio") && (
            <PaperTradingCard
              state={paperTradingState}
              error={error}
              labels={{
                title: t.paperTrading.title,
                cash: t.paperTrading.cash,
                equity: t.paperTrading.equity,
                realizedPnl: t.paperTrading.realizedPnl,
                unrealizedPnl: t.paperTrading.unrealizedPnl,
                markPrice: t.paperTrading.markPrice,
                positions: t.paperTrading.positions,
                orders: t.paperTrading.orders,
              }}
            />
          )}

          {(activeTab === "markets" || activeTab === "settings") && (
            <SyncHistoryCard
              history={syncHistory}
              error={error}
              labels={{
                title: t.syncHistory.title,
                empty: t.syncHistory.empty,
              }}
            />
          )}

          {activeTab === "aiAnalysis" && (
            <RunHistoryCard
              title={t.analysisHistory.title}
              empty={t.analysisHistory.empty}
              error={error}
              runs={analysisHistory?.runs ?? []}
              metricLabel={t.analysisSummary.signal}
              metricFormatter={(run) => run.decision.prediction.signal}
            />
          )}

          {activeTab === "backtesting" && (
            <RunHistoryCard
              title={t.backtestHistory.title}
              empty={t.backtestHistory.empty}
              error={error}
              runs={backtestHistory?.runs ?? []}
              metricLabel={t.backtestSummary.totalReturn}
              metricFormatter={(run) =>
                `${(run.result.total_return * 100).toFixed(2)}%`
              }
            />
          )}

          {activeTab === "portfolio" && (
            <RunHistoryCard
              title={t.paperTradeHistory.title}
              empty={t.paperTradeHistory.empty}
              error={error}
              runs={paperTradeHistory?.runs ?? []}
              metricLabel={t.analysisSummary.action}
              metricFormatter={(run) =>
                run.decision.allocation.suggested_action
              }
            />
          )}
        </div>
      </main>
    </div>
  );
};

export default App;
