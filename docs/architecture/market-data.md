# Aureon Market Data Provider Notes

## Current live provider

Aureon now defaults to the Yahoo Finance chart endpoint for historical OHLCV:

- Base endpoint: `https://query1.finance.yahoo.com/v8/finance/chart/{symbol}`
- No API key required
- Provider name: `yahoo-finance`

The backend can still be forced back to mock mode with:

```bash
MARKET_DATA_PROVIDER=mock
```

Optional override:

```bash
MARKET_DATA_BASE_URL=https://query1.finance.yahoo.com
```

## Internal symbol mapping

Aureon keeps broker-agnostic internal symbols and maps them to provider symbols at runtime.

Examples:

- `BTCUSD` -> `BTC-USD`
- `ETHUSD` -> `ETH-USD`
- `AAPL` -> `AAPL`
- `7203` + `TSE` -> `7203.T`
- `EURUSD` -> `EURUSD=X`
- `SPX` -> `^GSPC`
- `XAUUSD` -> `GC=F`

## Live quotes

Aureon now exposes provider-backed live quote snapshots for instruments such as:

- US equities like `AAPL`, `MSFT`, `NVDA`
- Japanese equities like `7203.T`, `6758.T`, `9984.T`

Live quotes are currently derived from Yahoo Finance chart metadata and the
latest 1-minute bar in the `1d / 1m` chart feed.

## Important caveats

### Commodity symbols

`XAUUSD` is currently mapped to `GC=F`.
That means the live series is COMEX gold futures, not spot XAU/USD.

This is acceptable for an MVP proxy, but it should be replaced later with a
provider that exposes spot metals directly.

### Timeframe support

Yahoo supports these intervals directly:

- `1m`
- `5m`
- `15m`
- `1h`
- `1d`
- `1wk`

Aureon's `h4` timeframe is currently synthesized by aggregating four `1h`
candles.

### Retention limits

Yahoo intraday retention is limited compared with daily/weekly bars.
Examples:

- `1m` only covers a short recent window
- `5m` coverage is limited compared with daily bars
- `1d` and `1wk` are much safer for longer history

For long-horizon backtests, prefer persisted bars in PostgreSQL and/or a more
formal market data source.

## Next provider candidates

For production-grade data quality, add dedicated providers behind the same
`MarketDataProvider` trait:

- Binance public market data for crypto
- Polygon / IEX for US equities and ETFs
- Twelve Data / Oanda / FX-specific provider for forex
- Metals/commodities provider with spot support

The current architecture intentionally keeps the provider boundary narrow so
those replacements can be added incrementally.
