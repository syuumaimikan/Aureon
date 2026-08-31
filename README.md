<p align="center">
  <img src="assets/aureon-logo.svg" alt="Aureon" width="280" />
</p>

<p align="center">
  <a href="https://syuumaimikan.github.io/Aureon/">Website</a> ·
  <a href="docs/api/rest.md">API</a> ·
  <a href="ai/README.md">Model workshop</a> ·
  <a href="apps/desktop/README.md">Desktop &amp; Android</a>
</p>

---

A financial intelligence platform: real market data, probabilistic AI
forecasting, an independent risk engine, and a TradingView-style workspace for
trading it — in demo or, when explicitly enabled, live.

Aureon never predicts a single price. Every forecast carries direction
probabilities, an expected return, a confidence score, and a prediction
interval, and every trade must clear a risk gate that can veto the AI.

## Quick start

Aureon ships in four shapes. Pick one.

### A single executable

Download `aureon-<platform>` from
[Releases](https://github.com/syuumaimikan/Aureon/releases), run it, and open
<http://localhost:8080>. One file serves both the API and the web UI.

### The desktop app

Install the `.msi`, `.dmg`, or `.AppImage`. The app embeds the whole server, so
there is nothing else to start.

```bash
npm install --prefix apps/desktop
npm run build --prefix apps/desktop
```

### Android

Install the `.apk`, then point it at a machine running `aureon-api`. See
[apps/desktop/README.md](apps/desktop/README.md).

```bash
npm run android:build --prefix apps/desktop
```

### From source, for development

```bash
cargo run -p aureon-api
```

```bash
npm install --prefix apps/web && npm run dev --prefix apps/web
```

The API listens on `:8080` and the workspace on `:3000`. No database or API key
is needed to start — persistence and auth are opt-in. Market data comes from
Yahoo Finance by default, so the first chart is live within seconds.

## What works today

**Markets.** Japanese equities (TSE), US equities, ETFs, crypto, FX, indices,
and commodities. A curated catalog of ~280 instruments carries localized names
and answers instantly offline; any other listed JP or US ticker resolves on
demand through symbol search.

**Indicators.** SMA, EMA, WMA, MACD, Bollinger Bands, ATR, ADX, CCI,
Stochastic, VWAP, OBV, MFI, Ichimoku and Fibonacci retracements, computed once
in `aureon-core` and shared by the chart, the screener and the rule engine.
Warm-up values are `null`, never zero — an indicator that reported zero before
it had enough history would make "price below its 200-day average" fire on a
fresh listing. A test suite recomputes every series over 80 bars and over the
same 80 followed by 40 more, and requires bar 79 to be byte-identical.

**Screening and scanning.** Filter the universe on any metric, or let the
scanner surface what is statistically unusual — volume spikes, price
anomalies, momentum with trend strength behind it, instruments that have
decoupled from their index. Every signal carries the measurement that
triggered it, and the board says plainly that observations are not
recommendations.

**A research assistant.** Ask about price action, news, risk or the model
outlook in English or Japanese, and get an answer assembled from figures the
platform already computed, with its sources named. Asked whether to buy, it
declines and then shows the probabilities and the risk figures instead — a
property enforced by a test that sweeps every phrase it can produce.

**Real-time.** `/ws/market` streams a whole watchlist over one socket, with
runtime subscribe and unsubscribe. Quotes are served from a shared cache, so a
busy watchlist does not multiply upstream requests.

**AI forecasting.** The chart draws the model's projection as a continuation of
the live candles: a shaded 90% band, a dashed median path, and projected
candles. The band comes from a GARCH(1,1) fit rather than a constant, so it is
genuinely wider in a volatile market than a calm one, and widens with the
square root of time because variances add and standard deviations do not.
Daily equity forecasts skip weekends; crypto stays continuous.

Ensemble weights start from a regime prior and are then adjusted by each
model's own measured record, shrunk toward the prior by sample size so one
lucky run cannot take over. Both the applied weight and the prior are
reported, so a demoted model reads as demoted rather than as a smaller number.

**News and social.** Live Yahoo Finance RSS, Google News (Japanese for TSE
tickers), and Reddit. Headlines are scored with an explicit lexicon rather than
an LLM, so every sentiment number traces back to the words that produced it.
News can only move a forecast within a hard 1.5% cap, and the API reports the
before and after rather than hiding the adjustment.

**Trading.** Demo mode fills against real market prices with simulated money —
correct netting for long and short, fees, slippage, and mark-to-market. Live
mode requires two independent switches _and_ a broker credential; without all
three the server stays in demo and says so.

**Custom models.** `aureon-ml` trains a network on real price history with
[Burn]. See [Training your own model](#training-your-own-model).

**Backtesting.** Net of fees and slippage, with directional accuracy, profit
factor, and drawdown.

**Exchange calendars.** Tokyo's lunch break, New York's daylight saving and
early closes, and Japanese public holidays — computed rather than tabulated,
including the equinoxes, 振替休日, and 国民の休日. Forecast bars never land on a
day or an hour the market was shut.

**Runs anywhere.** A single executable, a desktop app that embeds the server, an
Android app, or the web workspace. Same code, same workspace.

**Bilingual.** English and Japanese throughout, including the AI's explanations.

## Architecture

A modular monolith. Each crate owns one responsibility and can be split into a
service later without rewriting its callers.

```
apps/web            React + TypeScript trading workspace
apps/desktop        Tauri v2 app: desktop and Android
ai/                 Datasets, training recipes, trained models
crates/
  aureon-core       Domain types, exchange calendars, technical indicators
  aureon-market     Provider abstraction, Yahoo adapter, universe, search
  aureon-data       PostgreSQL repositories and migrations
  aureon-news       Headline and social ingestion, sentiment, news signals
  aureon-prediction Heuristic and statistical models, ensemble, forecasting
  aureon-screener   Metrics, screening criteria, anomaly scanning
  aureon-assistant  Question routing and grounded answer composition
  aureon-regime     Market regime detection
  aureon-risk       Volatility, VaR, CVaR, drawdown, position sizing
  aureon-portfolio  Decision assembly and explanations
  aureon-ml         Custom models trained with Burn
  aureon-backtest   Cost-aware historical replay
  aureon-paper-trading  Simulated execution ledger
  aureon-broker     Execution adapters
  aureon-api        Axum HTTP and WebSocket surface, usable as a library
```

Dependencies flow one way; there are no cycles.

### The risk engine can veto the AI

This is deliberate and load-bearing. A bullish prediction with high volatility,
a deep drawdown, or low confidence produces `NO TRADE`, not a smaller position.
Custom models get no exemption: `PortfolioEngine::decide_with_prediction` puts
externally-produced predictions through the same gate as the built-in ones.

## Training your own model

`aureon-ml` fits a network on real candles fetched from the same provider the
API uses, so the model never sees differently-shaped data at inference time.

```bash
cargo run -p aureon-ml --bin aureon-train -- \
  --symbol 7203 --asset-class stock --exchange TSE \
  --timeframe d1 --bars 700 --horizon 5
```

Models are written to `ai/models/<symbol>-<timeframe>/` and picked up by the
API without a restart. Select one in the workspace's model dropdown, or pass
`model=aureon-net` to `/api/v1/predictions/forecast`.

The network has two heads — a mean and a log-variance — trained with Gaussian
negative log-likelihood, so uncertainty is learned rather than bolted on
afterwards.

### On the numbers you will see

Training reports a **skill score**: `1 - MSE / baseline_MSE`, where the baseline
is predicting the training-set mean for every bar. Scores near zero, and
frequently negative, are the honest result for leak-free financial ML. A model
claiming a large positive skill score on daily returns is far more likely to be
leaking than to have found something.

The pipeline is built to make leakage hard:

- Features at bar `t` use only bars `0..=t`. A test mutates future bars and
  requires past feature vectors to be byte-identical.
- Splits are chronological, never shuffled.
- An embargo gap of `horizon` bars separates train from validation, so no
  training target reaches into the validation window.
- The scaler is fitted on the training split alone.

The API reports each model's skill score, and the workspace shows whether it
beat its baseline — so a weak model is labelled weak rather than presented as
equal to the others.

## Trading modes

|            | Demo      | Live                                                       |
| ---------- | --------- | ---------------------------------------------------------- |
| Prices     | Real      | Real                                                       |
| Money      | Simulated | Real                                                       |
| Enabled by | Default   | `ENABLE_LIVE_TRADING=true` **and** `AUREON_BROKER_API_KEY` |

`TRADING_MODE=live` without both switches logs a warning and stays in demo.
The engine refuses live orders itself, so no route can reach a real fill by
accident. Live broker routing is not implemented — the refusal is the current
behaviour, not a placeholder that silently simulates.

## Configuration

Copy `.env.example` to `.env`. Everything is optional; the defaults run a fully
working demo-mode instance against live market data.

| Variable                  | Default     | Purpose                     |
| ------------------------- | ----------- | --------------------------- |
| `PORT`                    | `8080`      | API port                    |
| `MARKET_DATA_PROVIDER`    | `yahoo`     | `yahoo` or `mock`           |
| `ENABLE_DB_PERSISTENCE`   | `false`     | PostgreSQL persistence      |
| `TRADING_MODE`            | `demo`      | `demo` or `live`            |
| `ENABLE_LIVE_TRADING`     | `false`     | Live routing switch one     |
| `AUREON_BROKER_API_KEY`   | —           | Live routing switch two     |
| `NEWS_SOURCE`             | `live`      | `live` or `mock`            |
| `STREAM_INTERVAL_SECONDS` | `5`         | Quote push interval         |
| `AUREON_MODEL_ROOT`       | `ai/models` | Trained model directory     |
| `AUREON_API_KEY`          | —           | Protects mutating endpoints |

## API

Full reference in [`docs/api/rest.md`](docs/api/rest.md). The endpoint the
workspace is built around:

```
GET /api/v1/predictions/forecast
      ?symbol=7203&asset_class=stock&exchange=TSE
      &timeframe=d1&horizon_steps=24&model=ensemble&language=ja
```

One call returns the candles, the live quote, the projection, the risk verdict,
and the news that shaped it — so the chart does not have to stitch six requests
together and reconcile their timestamps.

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
npm run test --prefix apps/web
npm run build --prefix apps/web
```

Building the single executable requires the web bundle first, because the
`embed-ui` feature bakes it in at compile time:

```bash
npm run build --prefix apps/web
cargo build -p aureon-api --release --features embed-ui
```

## Documentation site

<https://syuumaimikan.github.io/Aureon/> is served from `docs/` on the default
branch — set **Settings → Pages → Source** to *Deploy from a branch*, `main`,
`/docs`. The Markdown references under `docs/` stay browsable on GitHub itself.

## Not implemented

Stated plainly so nothing here is mistaken for working:

- **Live broker routing.** The mode exists and is gated; no venue adapter does.
  Refusing the order is the current behaviour, not a placeholder that quietly
  simulates.
- **Intraday session edge cases.** Auctions, circuit breakers, and special
  quotes are not modelled.
- **Signed Android releases.** The APK builds unsigned; publishing one needs
  your own keystore.
- **iOS.** The Tauri project can target it, but no iOS build has been produced
  or tested.
- **Deep-learning forecasters.** The ensemble is heuristic and statistical —
  AR, GARCH, and four rule-based models. `aureon-ml` trains a network, but no
  LSTM, temporal CNN or Transformer is wired into the ensemble.
- **Fundamental screening.** The screener filters on price, volume and
  indicator metrics. P/E, revenue growth and the rest need a fundamentals
  feed that no adapter supplies yet.
- **Portfolio-wide assistant answers.** A question about the whole book is
  answered about the instrument on screen, and says so. It does not read
  recorded holdings.

## Disclaimer

Aureon is research and educational software. Nothing it produces is investment
advice. Markets can lose you money.

[Burn]: https://burn.dev
