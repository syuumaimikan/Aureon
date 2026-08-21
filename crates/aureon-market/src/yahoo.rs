use aureon_core::{AssetClass, Candle, InstrumentId, Quote, Timeframe};
use chrono::{DateTime, TimeZone, Utc};
use reqwest::{Client, Url};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::collections::BTreeMap;

use crate::{
    error::{MarketDataError, Result},
    provider::{MarketDataProvider, ProviderFuture},
    request::HistoricalBarsRequest,
};

const DEFAULT_BASE_URL: &str = "https://query1.finance.yahoo.com";
const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Aureon/0.1";

#[derive(Debug, Clone)]
pub struct YahooFinanceMarketDataProvider {
    client: Client,
    base_url: String,
}

impl Default for YahooFinanceMarketDataProvider {
    fn default() -> Self {
        Self::new(None)
    }
}

impl YahooFinanceMarketDataProvider {
    pub fn new(base_url: Option<String>) -> Self {
        let client = Client::builder()
            .user_agent(DEFAULT_USER_AGENT)
            .build()
            .expect("yahoo finance client should build");

        Self {
            client,
            base_url: base_url.unwrap_or_else(|| DEFAULT_BASE_URL.to_string()),
        }
    }

    fn yahoo_symbol(instrument: &InstrumentId) -> String {
        let symbol = instrument.symbol.trim().to_uppercase();
        match instrument.asset_class {
            AssetClass::Crypto => {
                if symbol.contains('-') {
                    symbol
                } else if let Some(base) = symbol.strip_suffix("USD") {
                    format!("{base}-USD")
                } else {
                    symbol
                }
            }
            AssetClass::Forex => {
                if symbol.ends_with("=X") {
                    symbol
                } else if symbol.len() == 6 {
                    format!("{symbol}=X")
                } else {
                    symbol
                }
            }
            AssetClass::Index => match symbol.as_str() {
                "SPX" | "GSPC" | "S&P500" => "^GSPC".to_string(),
                "IXIC" | "NASDAQ" => "^IXIC".to_string(),
                "DJI" | "DJIA" => "^DJI".to_string(),
                _ if symbol.starts_with('^') => symbol,
                _ => symbol,
            },
            AssetClass::Commodity => match symbol.as_str() {
                "XAUUSD" => "GC=F".to_string(),
                "XAGUSD" => "SI=F".to_string(),
                "WTI" | "USOIL" => "CL=F".to_string(),
                _ => symbol,
            },
            AssetClass::Stock | AssetClass::Etf => {
                if let Some(exchange) = instrument.exchange.as_deref() {
                    match exchange.trim().to_ascii_uppercase().as_str() {
                        "TSE" | "JPX" | "TYO" => {
                            if symbol.ends_with(".T") {
                                symbol
                            } else {
                                format!("{symbol}.T")
                            }
                        }
                        _ => symbol,
                    }
                } else {
                    symbol
                }
            }
        }
    }

    fn yahoo_interval(timeframe: Timeframe) -> &'static str {
        match timeframe {
            Timeframe::M1 => "1m",
            Timeframe::M5 => "5m",
            Timeframe::M15 => "15m",
            Timeframe::H1 | Timeframe::H4 => "1h",
            Timeframe::D1 => "1d",
            Timeframe::W1 => "1wk",
        }
    }

    fn aggregate_factor(timeframe: Timeframe) -> Option<i64> {
        match timeframe {
            Timeframe::H4 => Some(4),
            _ => None,
        }
    }

    fn candle_from_parts(
        timestamp: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> Result<Candle> {
        let timestamp = Utc
            .timestamp_opt(timestamp, 0)
            .single()
            .ok_or_else(|| MarketDataError::Provider("invalid yahoo timestamp".to_string()))?;

        Ok(Candle {
            timestamp,
            open: decimal_from_f64(open)?,
            high: decimal_from_f64(high)?,
            low: decimal_from_f64(low)?,
            close: decimal_from_f64(close)?,
            volume: decimal_from_f64(volume)?,
        })
    }

    fn build_url(&self, symbol: &str, request: &HistoricalBarsRequest) -> Result<Url> {
        let mut url = Url::parse(self.base_url.trim_end_matches('/'))
            .map_err(|error| MarketDataError::Provider(error.to_string()))?;
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| MarketDataError::Provider("invalid yahoo base URL".to_string()))?;
            segments.push("v8");
            segments.push("finance");
            segments.push("chart");
            segments.push(symbol);
        }

        url.query_pairs_mut()
            .append_pair("period1", &request.start.timestamp().to_string())
            .append_pair("period2", &request.end.timestamp().to_string())
            .append_pair("interval", Self::yahoo_interval(request.timeframe))
            .append_pair("includePrePost", "false")
            .append_pair("events", "history");

        Ok(url)
    }

    fn build_live_quote_url(&self, symbol: &str) -> Result<Url> {
        let mut url = Url::parse(self.base_url.trim_end_matches('/'))
            .map_err(|error| MarketDataError::Provider(error.to_string()))?;
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| MarketDataError::Provider("invalid yahoo base URL".to_string()))?;
            segments.push("v8");
            segments.push("finance");
            segments.push("chart");
            segments.push(symbol);
        }

        url.query_pairs_mut()
            .append_pair("interval", "1m")
            .append_pair("range", "1d")
            .append_pair("includePrePost", "true")
            .append_pair("events", "history");
        Ok(url)
    }
}

impl MarketDataProvider for YahooFinanceMarketDataProvider {
    fn provider_name(&self) -> &'static str {
        "yahoo-finance"
    }

    fn supports_asset_class(&self, _asset_class: AssetClass) -> bool {
        true
    }

    fn fetch_historical_bars<'a>(
        &'a self,
        request: HistoricalBarsRequest,
    ) -> ProviderFuture<'a, Result<Vec<Candle>>> {
        Box::pin(async move {
            request.validate()?;

            let yahoo_symbol = Self::yahoo_symbol(&request.instrument);
            let url = self.build_url(&yahoo_symbol, &request)?;
            let response = self
                .client
                .get(url.clone())
                .send()
                .await
                .map_err(|error| MarketDataError::Provider(error.to_string()))?;
            let status = response.status();
            let body = response
                .json::<YahooChartResponse>()
                .await
                .map_err(|error| MarketDataError::Provider(error.to_string()))?;

            if !status.is_success() {
                let description = body
                    .chart
                    .error
                    .as_ref()
                    .map(|error| format!("{}: {}", error.code, error.description))
                    .unwrap_or_else(|| format!("HTTP {status}"));
                return Err(MarketDataError::Provider(description));
            }

            if let Some(error) = body.chart.error {
                return Err(MarketDataError::Provider(format!(
                    "{}: {}",
                    error.code, error.description
                )));
            }

            let result = body
                .chart
                .result
                .and_then(|mut items| items.pop())
                .ok_or_else(|| {
                    MarketDataError::Provider(format!(
                        "no chart result returned for {}",
                        request.instrument.symbol
                    ))
                })?;

            let quote =
                result.indicators.quote.into_iter().next().ok_or_else(|| {
                    MarketDataError::Provider("missing yahoo quote data".to_string())
                })?;

            let mut candles = Vec::new();
            for (index, timestamp) in result.timestamp.iter().copied().enumerate() {
                let Some(open) = quote.open.get(index).and_then(|value| *value) else {
                    continue;
                };
                let Some(high) = quote.high.get(index).and_then(|value| *value) else {
                    continue;
                };
                let Some(low) = quote.low.get(index).and_then(|value| *value) else {
                    continue;
                };
                let Some(close) = quote.close.get(index).and_then(|value| *value) else {
                    continue;
                };
                let volume = quote
                    .volume
                    .get(index)
                    .and_then(|value| *value)
                    .unwrap_or(0.0);

                candles.push(Self::candle_from_parts(
                    timestamp, open, high, low, close, volume,
                )?);
            }

            candles.retain(|candle| {
                candle.timestamp >= request.start && candle.timestamp <= request.end
            });
            candles.sort_by_key(|candle| candle.timestamp);

            if let Some(factor) = Self::aggregate_factor(request.timeframe) {
                candles = aggregate_candles(candles, factor)?;
            }

            if let Some(limit) = request.limit {
                if candles.len() > limit {
                    candles = candles[candles.len() - limit..].to_vec();
                }
            }

            if candles.is_empty() {
                return Err(MarketDataError::Provider(format!(
                    "no usable candles returned for {} ({})",
                    request.instrument.symbol, yahoo_symbol
                )));
            }

            Ok(candles)
        })
    }

    fn fetch_quote<'a>(&'a self, instrument: InstrumentId) -> ProviderFuture<'a, Result<Quote>> {
        Box::pin(async move {
            let yahoo_symbol = Self::yahoo_symbol(&instrument);
            let url = self.build_live_quote_url(&yahoo_symbol)?;
            let response = self
                .client
                .get(url)
                .send()
                .await
                .map_err(|error| MarketDataError::Provider(error.to_string()))?;
            let status = response.status();
            let body = response
                .json::<YahooChartResponse>()
                .await
                .map_err(|error| MarketDataError::Provider(error.to_string()))?;

            if !status.is_success() {
                let description = body
                    .chart
                    .error
                    .as_ref()
                    .map(|error| format!("{}: {}", error.code, error.description))
                    .unwrap_or_else(|| format!("HTTP {status}"));
                return Err(MarketDataError::Provider(description));
            }

            if let Some(error) = body.chart.error {
                return Err(MarketDataError::Provider(format!(
                    "{}: {}",
                    error.code, error.description
                )));
            }

            let result = body
                .chart
                .result
                .and_then(|mut items| items.pop())
                .ok_or_else(|| {
                    MarketDataError::Provider(format!(
                        "no live quote returned for {} ({})",
                        instrument.symbol, yahoo_symbol
                    ))
                })?;

            let quote =
                result.indicators.quote.into_iter().next().ok_or_else(|| {
                    MarketDataError::Provider("missing yahoo quote data".to_string())
                })?;

            let mut latest_close = None;
            let mut latest_timestamp = None;
            for (index, timestamp) in result.timestamp.iter().copied().enumerate() {
                if let Some(close) = quote.close.get(index).and_then(|value| *value) {
                    latest_close = Some(close);
                    latest_timestamp = Some(timestamp);
                }
            }

            let last_price = result
                .meta
                .regular_market_price
                .or(latest_close)
                .ok_or_else(|| {
                    MarketDataError::Provider("missing last price in live quote".to_string())
                })?;
            let timestamp = latest_timestamp
                .or(Some(result.meta.regular_market_time))
                .and_then(|value| Utc.timestamp_opt(value, 0).single())
                .unwrap_or_else(Utc::now);
            let bid = result.meta.bid.unwrap_or(last_price);
            let ask = result.meta.ask.unwrap_or(last_price);

            Ok(Quote {
                timestamp,
                bid: decimal_from_f64(bid)?,
                ask: decimal_from_f64(ask)?,
                last_price: decimal_from_f64(last_price)?,
                volume_24h: result
                    .meta
                    .regular_market_volume
                    .map(decimal_from_f64)
                    .transpose()?,
            })
        })
    }
}

fn aggregate_candles(candles: Vec<Candle>, factor: i64) -> Result<Vec<Candle>> {
    if factor <= 1 || candles.is_empty() {
        return Ok(candles);
    }

    let bucket_seconds = 3600 * factor;
    let mut buckets: BTreeMap<i64, Vec<Candle>> = BTreeMap::new();
    for candle in candles {
        let bucket = candle.timestamp.timestamp() / bucket_seconds * bucket_seconds;
        buckets.entry(bucket).or_default().push(candle);
    }

    let mut aggregated = Vec::new();
    for (bucket, group) in buckets {
        if group.len() < factor as usize {
            continue;
        }

        let open = group
            .first()
            .map(|candle| candle.open)
            .ok_or_else(|| MarketDataError::Provider("empty aggregation group".to_string()))?;
        let close = group
            .last()
            .map(|candle| candle.close)
            .ok_or_else(|| MarketDataError::Provider("empty aggregation group".to_string()))?;
        let high = group
            .iter()
            .map(|candle| candle.high)
            .max()
            .ok_or_else(|| MarketDataError::Provider("empty aggregation group".to_string()))?;
        let low = group
            .iter()
            .map(|candle| candle.low)
            .min()
            .ok_or_else(|| MarketDataError::Provider("empty aggregation group".to_string()))?;
        let volume = group
            .iter()
            .fold(Decimal::ZERO, |acc, candle| acc + candle.volume);

        aggregated.push(Candle {
            timestamp: datetime_from_unix(bucket)?,
            open,
            high,
            low,
            close,
            volume,
        });
    }

    Ok(aggregated)
}

fn datetime_from_unix(timestamp: i64) -> Result<DateTime<Utc>> {
    Utc.timestamp_opt(timestamp, 0)
        .single()
        .ok_or_else(|| MarketDataError::Provider("invalid aggregation timestamp".to_string()))
}

fn decimal_from_f64(value: f64) -> Result<Decimal> {
    Decimal::from_str_exact(&format!("{value:.10}"))
        .map_err(|error| MarketDataError::Provider(error.to_string()))
}

#[derive(Debug, Deserialize)]
struct YahooChartResponse {
    chart: YahooChart,
}

#[derive(Debug, Deserialize)]
struct YahooChart {
    result: Option<Vec<YahooChartResult>>,
    error: Option<YahooChartError>,
}

#[derive(Debug, Deserialize)]
struct YahooChartError {
    code: String,
    description: String,
}

#[derive(Debug, Deserialize)]
struct YahooChartResult {
    meta: YahooChartMeta,
    #[serde(default)]
    timestamp: Vec<i64>,
    indicators: YahooIndicators,
}

#[derive(Debug, Deserialize)]
struct YahooChartMeta {
    #[serde(rename = "regularMarketTime")]
    regular_market_time: i64,
    #[serde(rename = "regularMarketPrice")]
    regular_market_price: Option<f64>,
    bid: Option<f64>,
    ask: Option<f64>,
    #[serde(rename = "regularMarketVolume")]
    regular_market_volume: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct YahooIndicators {
    #[serde(default)]
    quote: Vec<YahooQuote>,
}

#[derive(Debug, Deserialize)]
struct YahooQuote {
    #[serde(default)]
    open: Vec<Option<f64>>,
    #[serde(default)]
    high: Vec<Option<f64>>,
    #[serde(default)]
    low: Vec<Option<f64>>,
    #[serde(default)]
    close: Vec<Option<f64>>,
    #[serde(default)]
    volume: Vec<Option<f64>>,
}

#[cfg(test)]
mod tests {
    use super::{aggregate_candles, YahooFinanceMarketDataProvider};
    use aureon_core::{AssetClass, Candle, InstrumentId};
    use chrono::{Duration, TimeZone, Utc};
    use rust_decimal::Decimal;

    #[test]
    fn maps_default_symbols_to_yahoo_symbols() {
        assert_eq!(
            YahooFinanceMarketDataProvider::yahoo_symbol(&InstrumentId::new(
                "BTCUSD",
                AssetClass::Crypto,
            )),
            "BTC-USD"
        );
        assert_eq!(
            YahooFinanceMarketDataProvider::yahoo_symbol(&InstrumentId::new(
                "EURUSD",
                AssetClass::Forex,
            )),
            "EURUSD=X"
        );
        assert_eq!(
            YahooFinanceMarketDataProvider::yahoo_symbol(&InstrumentId::new(
                "SPX",
                AssetClass::Index,
            )),
            "^GSPC"
        );
        assert_eq!(
            YahooFinanceMarketDataProvider::yahoo_symbol(
                &InstrumentId::new("7203", AssetClass::Stock).with_exchange("TSE"),
            ),
            "7203.T"
        );
        assert_eq!(
            YahooFinanceMarketDataProvider::yahoo_symbol(&InstrumentId::new(
                "XAUUSD",
                AssetClass::Commodity,
            )),
            "GC=F"
        );
    }

    #[test]
    fn aggregates_hourly_candles_into_h4() {
        let start = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .expect("fixed timestamp should be valid");
        let candles = (0..8)
            .map(|index| Candle {
                timestamp: start + Duration::hours(index),
                open: Decimal::new(100 + index, 0),
                high: Decimal::new(101 + index, 0),
                low: Decimal::new(99 + index, 0),
                close: Decimal::new(100 + index, 0),
                volume: Decimal::new(10, 0),
            })
            .collect::<Vec<_>>();

        let aggregated = aggregate_candles(candles, 4).expect("aggregation should succeed");

        assert_eq!(aggregated.len(), 2);
        assert_eq!(aggregated[0].open, Decimal::new(100, 0));
        assert_eq!(aggregated[0].close, Decimal::new(103, 0));
        assert_eq!(aggregated[0].volume, Decimal::new(40, 0));
    }
}
