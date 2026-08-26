import React, { useState } from "react";

import { AlertsPanel } from "../components/workspace/AlertsPanel";
import { AppearancePanel } from "../components/workspace/AppearancePanel";
import { CryptoChartsPanel } from "../components/crypto/CryptoChartsPanel";
import { CryptoPortfolioPanel } from "../components/crypto/CryptoPortfolioPanel";
import { ExchangePanel } from "../components/account/ExchangePanel";
import { GoalPanel } from "../components/workspace/GoalPanel";
import { EquityHistoryPanel } from "../components/account/EquityHistoryPanel";
import { HoldingsBreakdown } from "../components/account/HoldingsBreakdown";
import { RealHoldingsPanel } from "../components/account/RealHoldingsPanel";
import { ImportPanel } from "../components/crypto/ImportPanel";
import { PluginPanel } from "../components/workspace/PluginPanel";
import { TaxPanel } from "../components/crypto/TaxPanel";
import { TransactionsPanel } from "../components/crypto/TransactionsPanel";
import { WatchlistPanel } from "../components/workspace/WatchlistPanel";
import type { Appearance as AppearanceSettings, Account } from "../services/account";
import type { PaperAccount } from "../services/trading";
import type { Dictionary } from "../i18n";
import type { SupportedLanguage } from "../i18n";

/**
 * Which book My Page is showing.
 *
 * The same separation as the trading scenes, for the same reason: a balance
 * that could be either practice money or real money is worse than no balance
 * at all. The choice is explicit and always visible.
 */
export type Book = "demo" | "live";

type Section = "assets" | "crypto" | "connections" | "lists" | "alerts" | "appearance" | "plugins";

const SECTIONS: Section[] = [
  "assets",
  "crypto",
  "connections",
  "lists",
  "alerts",
  "appearance",
  "plugins",
];

interface Props {
  t: Dictionary;
  locale: string;
  language: SupportedLanguage;
  contentLanguage: "en" | "ja";
  signedIn: boolean;
  account: Account | null;
  /** The demo book. Live holdings are not wired to a broker yet. */
  paperAccount: PaperAccount | null;
  cryptoRevision: number;
  book: Book;
  initialSection?: Section;
  onBookChange: (book: Book) => void;
  onCryptoChanged: () => void;
  onAppearanceDraft: (draft: AppearanceSettings | null) => void;
  onLanguageChange: (language: SupportedLanguage) => void;
  onAccountRefresh: () => void;
  onSelectSymbol: (
    symbol: string,
    assetClass: string,
    exchange: string | null,
  ) => void;
}

export const MyPageScene: React.FC<Props> = ({
  t,
  locale,
  language,
  contentLanguage,
  signedIn,
  account,
  paperAccount,
  cryptoRevision,
  book,
  initialSection,
  onBookChange,
  onCryptoChanged,
  onAppearanceDraft,
  onLanguageChange,
  onAccountRefresh,
  onSelectSymbol,
}) => {
  const [section, setSection] = useState<Section>(initialSection ?? "assets");

  return (
    <div className="mypage">
      <header className="mypage__header">
        <div>
          <h1 className="mypage__title">{t.scenes.mypage}</h1>
          {account && <p className="muted small">{account.email}</p>}
        </div>

        {/* The book switch sits in the header, not inside a section, because
            it changes what every figure below it means. */}
        <div className="book-switch" role="group" aria-label={t.myPage.book}>
          {(["demo", "live"] as Book[]).map((entry) => (
            <button
              key={entry}
              type="button"
              className={`book-switch__item book-switch__item--${entry} ${
                book === entry ? "is-active" : ""
              }`}
              aria-pressed={book === entry}
              onClick={() => onBookChange(entry)}
            >
              {entry === "demo" ? t.scenes.demo : t.scenes.live}
            </button>
          ))}
        </div>
      </header>

      <nav className="mypage__nav">
        {SECTIONS.map((entry) => (
          <button
            key={entry}
            type="button"
            className={`mypage__nav-item ${section === entry ? "is-active" : ""}`}
            onClick={() => setSection(entry)}
          >
            {t.myPage.sections[entry]}
          </button>
        ))}
      </nav>

      <div className="mypage__body">
        {section === "assets" && (
          <>
            {book === "demo" ? (
              <>
                <HoldingsBreakdown
                  account={paperAccount}
                  locale={locale}
                  labels={t.holdings}
                  onSelect={(position) =>
                    onSelectSymbol(
                      position.instrument.symbol,
                      position.instrument.asset_class,
                      position.instrument.exchange ?? null,
                    )
                  }
                />
                <EquityHistoryPanel
                  account={paperAccount}
                  locale={locale}
                  labels={t.equityHistory}
                />
                <GoalPanel
                  language={contentLanguage}
                  labels={t.goals}
                  locale={locale}
                />
              </>
            ) : (
              <RealHoldingsPanel
                signedIn={signedIn}
                locale={locale}
                labels={t.realHoldings}
                onSelectSymbol={onSelectSymbol}
              />
            )}
          </>
        )}

        {section === "crypto" && (
          <>
            <TaxPanel
              signedIn={signedIn}
              language={language}
              locale={locale}
              reloadKey={cryptoRevision}
              labels={t.cryptoTax}
            />
            <CryptoChartsPanel
              signedIn={signedIn}
              locale={locale}
              language={contentLanguage}
              reloadKey={cryptoRevision}
              labels={t.cryptoCharts}
            />
            <CryptoPortfolioPanel
              signedIn={signedIn}
              locale={locale}
              reloadKey={cryptoRevision}
              labels={t.cryptoPortfolio}
            />
            <ImportPanel
              signedIn={signedIn}
              labels={t.cryptoImport}
              onImported={onCryptoChanged}
            />
            <TransactionsPanel
              signedIn={signedIn}
              reloadKey={cryptoRevision}
              labels={t.cryptoTransactions}
              onChanged={onCryptoChanged}
            />
          </>
        )}

        {section === "connections" && (
          <ExchangePanel
            signedIn={signedIn}
            locale={locale}
            labels={t.exchanges}
            onSynced={onCryptoChanged}
          />
        )}

        {section === "lists" && (
          <WatchlistPanel
            account={account}
            signedIn={signedIn}
            labels={t.watchlist}
            onSelectSymbol={onSelectSymbol}
            onRemoveFavorite={() => onAccountRefresh()}
            onRemoveFromWatchlist={() => onAccountRefresh()}
            onSettingsChanged={onAccountRefresh}
          />
        )}

        {section === "alerts" && (
          <AlertsPanel
            signedIn={signedIn}
            language={contentLanguage}
            labels={t.alerts}
            pushLabels={t.push}
            locale={locale}
            onSelectSymbol={onSelectSymbol}
          />
        )}

        {section === "appearance" && (
          <AppearancePanel
            account={account}
            language={language}
            onLanguageChange={onLanguageChange}
            onSaved={onAccountRefresh}
            onDraftChange={onAppearanceDraft}
            labels={t.appearance}
            panelLabels={t.panelNames}
          />
        )}

        {section === "plugins" && (
          <PluginPanel
            signedIn={signedIn}
            labels={t.plugins}
            onChanged={onAccountRefresh}
          />
        )}
      </div>
    </div>
  );
};
