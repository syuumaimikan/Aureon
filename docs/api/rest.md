# Aureon REST API MVP

## Health

- `GET /api/v1/health`
- `GET /api/v1/meta`

Health and meta responses include database, selected market-data provider, paper-trading, auth, and auto-sync capability flags.

## Market Data

- `GET /api/v1/market/instruments`
- `POST /api/v1/market/instruments/upsert`
  - example body: `{ "instruments": [{ "symbol": "QQQ", "asset_class": "etf", "exchange": "NASDAQ", "display_name": "Invesco QQQ Trust" }] }`
  - admin protection via `x-api-key`
- `GET /api/v1/market/quote?symbol=AAPL&asset_class=stock&exchange=NASDAQ`
- `GET /api/v1/market/quote?symbol=7203&asset_class=stock&exchange=TSE`
- `GET /api/v1/market/quotes?asset_class=stock&limit=8`
- `GET /api/v1/market/candles?symbol=BTCUSD&asset_class=crypto&timeframe=m5&limit=64`
- `POST /api/v1/market/sync?symbol=BTCUSD&asset_class=crypto&timeframe=m5&limit=128`
- `POST /api/v1/market/sync/bulk`
  - example body: `{ "timeframe": "m5", "limit": 200, "max_instruments": 5 }`
  - DB instrument universe is used first; falls back to the static universe otherwise
  - admin protection via `x-api-key`

- `GET /api/v1/market/indicators?symbol=7203&asset_class=stock&exchange=TSE&timeframe=d1&limit=300&indicators=sma:25,rsi:14,macd:12:26:9`

Live quote endpoints use the configured market-data provider and currently support US and Japanese equities via Yahoo Finance symbol mapping.

### Indicators

`indicators` is a comma-separated list of `name[:param[:param...]]` specs.
Recognised names: `sma`, `ema`, `wma`, `rsi`, `macd`, `bb`, `atr`, `adx`,
`cci`, `stoch`, `willr`, `mfi`, `vwap`, `obv`, `rvol`, `ichimoku`, `fib`.
Bollinger's multiplier is given in tenths, so `bb:20:20` is the conventional
20-period, 2-sigma band.

Each line comes back with one entry per candle, aligned to the `timestamps`
array in the same response. Warm-up entries are `null` rather than omitted or
zeroed — dropping them would shift every remaining point onto the wrong bar,
and zeroing them would draw a moving average diving to the axis for its first
twenty bars. Specs the server does not recognise are echoed in `unknown`
rather than silently dropped.

Ichimoku's forward-displaced spans that fall past the final candle are
returned separately in `future_cloud`, since they have no bar to sit on. Its
lagging line holds a close from `base` bars ahead of where it is plotted and
must not be evaluated as though it were known at that bar.

## Screening

- `GET /api/v1/screener?venue=us&timeframe=d1&filters=rsi:lt:30,relative_volume:gt:2&sort_by=change_20&limit=40`
- `GET /api/v1/scanner?venue=tse&timeframe=d1&limit=40`

`filters` is a comma-separated list of `field:comparison:value`. Comparisons
are `gt`, `gte`, `lt`, `lte` (or `>`, `>=`, `<`, `<=`). The screenable fields
are returned in every response's `fields` array. A malformed spec is a 400
rather than a skipped condition: skipping would silently widen the screen and
return rows that do not satisfy what was asked.

A metric an instrument does not have fails every criterion, including a
less-than. "RSI below 30" cannot be true of something whose RSI is unknown.

The scanner reports statistical observations, not recommendations, and says so
in every response's `disclaimer`. Each signal carries the `measurement` that
triggered it. Correlation breaks are only reported where there was a
relationship to break, and are omitted entirely for a universe spanning
several markets, which has no single benchmark.

Instruments whose data could not be fetched are listed in `unavailable` rather
than dropped — a short result set caused by failures is otherwise
indistinguishable from one caused by a strict filter.

## Analysis

- `POST /api/v1/analysis/signal`
- `GET /api/v1/analysis/preview?symbol=BTCUSD&asset_class=crypto&timeframe=m5&limit=64&horizon_minutes=60`
- `GET /api/v1/analysis/compare?symbol=AAPL&asset_class=stock&exchange=NASDAQ&timeframe=d1&limit=90&horizon_minutes=1440`
- `GET /api/v1/analysis/history?limit=20`

```json
{
  "symbol": "BTCUSD",
  "asset_class": "crypto",
  "timeframe": "m5",
  "limit": 64,
  "horizon_minutes": 60
}
```

Returns regime, ensemble prediction, risk gate, allocation decision, and a multi-model comparison block containing the underlying model outputs, agreement score, and disagreement score.

See also: `docs/architecture/multi-model-inference.md`

Use `GET /analysis/preview` for read-only UI previews. Use `POST /analysis/signal` when the run should be persisted.

When PostgreSQL persistence is enabled, each analysis run is stored in `analysis_runs` and can be retrieved from the history endpoint.

## Backtesting

- `POST /api/v1/backtests/run`
- `GET /api/v1/backtests/preview?symbol=BTCUSD&asset_class=crypto&timeframe=m5&limit=64&horizon_minutes=60&model=ensemble-v1`
- `GET /api/v1/backtests/history?limit=20`
- `GET /api/v1/backtests/leaderboard?asset_class=stock&timeframe=d1&limit=90&max_symbols=6&sort_by=score&model=ensemble-v1`
- `GET /api/v1/backtests/model-compare?symbol=AAPL&asset_class=stock&exchange=NASDAQ&timeframe=d1&limit=90&horizon_minutes=1440`
- `GET /api/v1/backtests/model-leaderboard?asset_class=stock&timeframe=d1&limit=90&max_symbols=4&sort_by=score`

Uses the same decision pipeline as the live analysis path.

Backtest responses now include walk-forward style quality metrics such as directional accuracy, signal coverage, average trade return, and profit factor.

The leaderboard endpoint evaluates a filtered instrument set and ranks symbols by `score` by default, while also exposing total return, max drawdown, directional accuracy, buy-and-hold return, and excess return so you can compare practical usefulness instead of raw hit rate alone.

The model comparison endpoints add walk-forward style comparison across Aureon's current model set (`ensemble-v1`, `baseline-v2`, `momentum-v1`, `mean-reversion-v1`, `regime-aware-v1`) so you can identify which model is leading by symbol and timeframe.

Use `GET /backtests/preview` for read-only UI previews. Use `POST /backtests/run` when the run should be persisted.

When PostgreSQL persistence is enabled, each backtest run is stored in `backtest_runs` and can be retrieved from the history endpoint.

## Paper Trading

- `GET /api/v1/paper-trading/state`
- `GET /api/v1/paper-trading/history?limit=20`
- `POST /api/v1/paper-trading/execute-signal`
- `POST /api/v1/paper-trading/reset`

Paper trading state now includes realized PnL, unrealized PnL, total equity, last mark price, and equity history snapshots.

When PostgreSQL persistence is enabled, paper trading state is saved in the `paper_accounts` table as a JSONB snapshot keyed by `default-paper-account`.

Executed paper-trading decision runs are also stored in `paper_trade_runs`, including the decision and resulting account snapshot, and can be retrieved from the history endpoint.

Mutating paper-trading calls should include `x-api-key` when `AUREON_API_KEY` is configured.

## Symbol Discovery

- `GET /api/v1/market/search?q=toyota&venue=tse&limit=15`
  - Resolves the bundled catalog first, then the live provider, so any listed
    JP or US ticker is reachable. Each result reports its `source`
    (`catalog` or `yahoo-finance`).
- `GET /api/v1/market/catalog?venue=us`
  - The curated universe with localized names and per-venue counts.

## Prediction

- `GET /api/v1/predictions/forecast?symbol=7203&asset_class=stock&exchange=TSE&timeframe=d1&horizon_steps=24&model=ensemble&language=ja`
  - Returns candles, live quote, the projected path, the risk decision, and the
    news signal in one response.
  - `model` accepts any built-in key (`ensemble`, `baseline`, `momentum`,
    `mean_reversion`, `regime_aware`) or `aureon-net` for a trained custom
    model. When no custom model exists for the symbol and timeframe, the
    response falls back to the ensemble and says so in `model_note`.
  - `include_news=false` skips the news pass for a faster, price-only forecast.
- `GET /api/v1/predictions/models?symbol=AAPL&timeframe=d1`
  - Built-in models with bilingual descriptions, plus every trained custom
    model with its out-of-sample skill score and directional accuracy.

## Research assistant

- `POST /api/v1/assistant/ask`

```json
{
  "question": "What are the risk figures?",
  "symbol": "7203",
  "asset_class": "stock",
  "exchange": "TSE",
  "timeframe": "d1",
  "language": "ja"
}
```

The question is routed to an intent (`price_action`, `news`, `risk`,
`forecast`, `portfolio`, `trading_advice`, `unknown`) and answered from
figures the platform already computed. Only the evidence that intent needs is
fetched, so a price question does not put an upstream news request in front of
the answer.

Answers are structured sections, each point stating a figure. Every answer
names its `sources` and carries a `disclaimer`. Questions asking whether to
buy or sell are answered by declining and then supplying the probabilities,
volatility and drawdown the question was reaching for; the assistant never
issues a trading instruction.

`language` accepts `en` or `ja`.

## News and Social

- `GET /api/v1/news?symbol=AAPL&asset_class=stock&language=en&limit=8`
- `GET /api/v1/news/briefing?symbol=7203&asset_class=stock&exchange=TSE&language=ja`
  - Headlines, social chatter, per-asset impact, and the distilled
    `NewsSignal` the prediction layer consumes.

## Trading

Demo mode fills against real market prices. Live mode is refused unless the
deployment enables it.

- `GET /api/v1/trading/mode`
  - Reports which modes the client may actually request, and why live is
    unavailable when it is.
- `GET /api/v1/trading/account?refresh=true`
- `POST /api/v1/trading/orders`
  - body: `{ "symbol": "AAPL", "asset_class": "stock", "exchange": "NASDAQ", "side": "buy", "notional": 1000 }`
  - Use `quantity` for unit sizing or `notional` for cash sizing. The fill is
    priced from a freshly fetched live quote, never from a client-supplied
    price.
- `POST /api/v1/trading/positions/close`
  - body: `{ "symbol": "AAPL", "asset_class": "stock", "exchange": "NASDAQ" }`

## Dashboard

- `GET /api/v1/dashboard/outlook`

## Realtime

- `WS /ws/market?symbols=AAPL:stock:NASDAQ,7203:stock:TSE,BTCUSD:crypto`
  - Entries are `SYMBOL:asset_class[:exchange]`, up to 30 per socket.
  - Client messages: `{"action":"subscribe","symbols":[...]}`,
    `{"action":"unsubscribe","symbols":["AAPL"]}`, `{"action":"ping"}`.
  - Server messages are tagged: `subscribed`, `quotes`, `pong`, `error`.
