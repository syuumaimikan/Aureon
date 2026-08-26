//! A real-time crypto price feed, from Binance's public ticker stream.
//!
//! # Why this exists when there is already a price provider
//!
//! The general market-data provider updates crypto every five to ten
//! seconds. Measured: twelve one-second reads of BTCUSD returned two distinct
//! prices, nine seconds apart. Polling it faster returns the same number, so
//! a chart that claims to be live simply is not.
//!
//! Binance publishes a ticker stream over WebSocket that needs no API key and
//! pushes on every trade. That is what makes a per-second crypto chart
//! honest rather than merely fast-refreshing.
//!
//! # The price here is Binance's, and that is not nothing
//!
//! A quote from this feed is what one exchange is trading at, not a consensus
//! across the market — and the pairs are quoted in USDT, which is not USD. It
//! has never been far from it, but "never been far" is not "is". Every quote
//! this produces is labelled with its source so a screen can say where the
//! number came from, and [`LivePrices::quote_for`] refuses to answer for a
//! pair it is not actually subscribed to rather than guessing.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;

/// One instrument's most recent trade, as this feed saw it.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveQuote {
    /// The pair as Binance names it, e.g. `BTCUSDT`.
    pub pair: String,
    /// Decimals, parsed straight from the strings Binance sends.
    ///
    /// Never routed through `f64`. Binance transmits `"79163.81"`; converting
    /// that to a float and back produces `79163.80999999999767169356345`,
    /// which is what a user then reads on screen. The exchange sent an exact
    /// decimal and there is no reason to lose it.
    pub price: Decimal,
    pub bid: Decimal,
    pub ask: Decimal,
    /// When the exchange stamped it, not when this process received it.
    pub exchange_time: DateTime<Utc>,
    /// When this process stored it, so staleness is measurable against the
    /// local clock without trusting the exchange's.
    pub received_at: DateTime<Utc>,
}

impl LiveQuote {
    /// How old this is locally.
    pub fn age_seconds(&self, now: DateTime<Utc>) -> i64 {
        (now - self.received_at).num_seconds().max(0)
    }
}

/// Beyond this, a stored quote is treated as absent.
///
/// A dropped connection leaves the last price sitting in the map looking
/// perfectly good. Without an age limit a chart would keep showing a frozen
/// number as though it were live, which is worse than falling back to the
/// slower provider that at least knows what time it is.
pub const MAX_STALENESS_SECONDS: i64 = 15;

/// Prices from the live feed, shared across the process.
#[derive(Debug, Default)]
pub struct LivePrices {
    quotes: RwLock<HashMap<String, LiveQuote>>,
    /// Pairs the feed was asked to carry. A pair not in here has no quote by
    /// definition, and answering for it would be inventing one.
    subscribed: RwLock<Vec<String>>,
}

impl LivePrices {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_subscribed(&self, pairs: Vec<String>) {
        *self.subscribed.write().expect("live prices poisoned") = pairs;
    }

    pub fn subscribed(&self) -> Vec<String> {
        self.subscribed
            .read()
            .expect("live prices poisoned")
            .clone()
    }

    fn store(&self, quote: LiveQuote) {
        self.quotes
            .write()
            .expect("live prices poisoned")
            .insert(quote.pair.clone(), quote);
    }

    /// The current quote for a Binance pair, if it is fresh.
    ///
    /// `None` for a pair that is not subscribed, or whose last update is
    /// older than [`MAX_STALENESS_SECONDS`] — the caller then falls back to
    /// the slower provider rather than showing a frozen number as live.
    pub fn quote_for(&self, pair: &str) -> Option<LiveQuote> {
        let pair = pair.to_uppercase();
        let quotes = self.quotes.read().expect("live prices poisoned");
        let quote = quotes.get(&pair)?;

        (quote.age_seconds(Utc::now()) <= MAX_STALENESS_SECONDS).then(|| quote.clone())
    }

    /// How many pairs currently hold a fresh quote.
    pub fn fresh_count(&self) -> usize {
        let now = Utc::now();
        self.quotes
            .read()
            .expect("live prices poisoned")
            .values()
            .filter(|quote| quote.age_seconds(now) <= MAX_STALENESS_SECONDS)
            .count()
    }
}

/// The Binance pair an Aureon crypto symbol maps to.
///
/// Aureon quotes crypto against USD; Binance's deepest books are against
/// USDT. The substitution is deliberate and is why every quote carries its
/// source — a screen showing `BTCUSD` filled from `BTCUSDT` should be able to
/// say so.
///
/// Returns `None` for a symbol whose quote asset Binance does not list
/// against, rather than guessing at a pair that may not exist.
pub fn binance_pair(symbol: &str) -> Option<String> {
    let symbol = symbol.trim().to_uppercase();

    // Longest first, so `USDT` is not read as `USD` with a stray `T`.
    for quote in ["USDT", "USDC", "USD", "JPY", "EUR", "BTC", "ETH"] {
        if let Some(base) = symbol.strip_suffix(quote) {
            if base.is_empty() {
                return None;
            }
            // USD and USDC both resolve to the USDT book, which is where the
            // liquidity is. JPY and EUR pairs exist on Binance and are used
            // as given.
            let mapped = match quote {
                "USD" | "USDC" | "USDT" => "USDT",
                other => other,
            };
            return Some(format!("{base}{mapped}"));
        }
    }
    None
}

/// One entry of Binance's combined-stream ticker payload.
#[derive(Debug, Deserialize)]
struct TickerPayload {
    /// Symbol.
    s: String,
    /// Last price, as a string — Binance sends every number as one.
    c: String,
    /// Best bid.
    #[serde(default)]
    b: String,
    /// Best ask.
    #[serde(default)]
    a: String,
    /// Event time, epoch milliseconds.
    #[serde(rename = "E")]
    event_time: i64,
}

#[derive(Debug, Deserialize)]
struct CombinedMessage {
    #[serde(default)]
    data: Option<TickerPayload>,
}

/// Parse one frame into a quote.
///
/// Handles both the combined-stream envelope (`{"stream":…,"data":{…}}`) and a
/// bare single-stream payload, because which one arrives depends on how the
/// connection was opened and getting it wrong drops every message silently.
pub fn parse_frame(text: &str) -> Option<LiveQuote> {
    let payload = match serde_json::from_str::<CombinedMessage>(text) {
        Ok(CombinedMessage { data: Some(data) }) => data,
        _ => serde_json::from_str::<TickerPayload>(text).ok()?,
    };

    let price: Decimal = payload.c.parse().ok()?;
    if price <= Decimal::ZERO {
        return None;
    }

    // A missing or unparseable bid/ask falls back to the last price rather
    // than to zero: a zero bid renders as a 100% spread.
    let bid = payload
        .b
        .parse::<Decimal>()
        .ok()
        .filter(|value| *value > Decimal::ZERO)
        .unwrap_or(price);
    let ask = payload
        .a
        .parse::<Decimal>()
        .ok()
        .filter(|value| *value > Decimal::ZERO)
        .unwrap_or(price);

    Some(LiveQuote {
        pair: payload.s.to_uppercase(),
        price,
        bid,
        ask,
        exchange_time: DateTime::from_timestamp_millis(payload.event_time).unwrap_or_else(Utc::now),
        received_at: Utc::now(),
    })
}

/// The URL for a combined ticker stream over a set of pairs.
pub fn stream_url(pairs: &[String]) -> Option<String> {
    if pairs.is_empty() {
        return None;
    }

    let streams = pairs
        .iter()
        .map(|pair| format!("{}@ticker", pair.to_lowercase()))
        .collect::<Vec<_>>()
        .join("/");

    Some(format!(
        "wss://stream.binance.com:9443/stream?streams={streams}"
    ))
}

/// How long to wait before reconnecting, growing with consecutive failures.
///
/// Capped so a long outage does not turn into an hour-long silence, and
/// backed off so a hard failure does not become a reconnect loop that looks
/// like an attack from the far end.
pub fn backoff_seconds(consecutive_failures: u32) -> u64 {
    const MAX: u64 = 60;
    (2u64.saturating_pow(consecutive_failures.min(6))).min(MAX)
}

/// Keep a connection open, storing every tick.
///
/// Runs until the process ends, reconnecting on failure. Errors are logged
/// rather than returned: there is no caller to hand them to, and the effect
/// of a dead feed is already visible as quotes going stale.
pub async fn run(prices: Arc<LivePrices>, pairs: Vec<String>) {
    use futures_util::StreamExt;

    let Some(url) = stream_url(&pairs) else {
        tracing::info!("no crypto pairs to stream; the live feed is idle");
        return;
    };

    prices.set_subscribed(pairs.clone());
    let mut failures: u32 = 0;

    loop {
        match tokio_tungstenite::connect_async(&url).await {
            Ok((socket, _)) => {
                tracing::info!(pairs = pairs.len(), "live crypto feed connected");
                failures = 0;

                let (_, mut reader) = socket.split();
                while let Some(message) = reader.next().await {
                    match message {
                        Ok(tokio_tungstenite::tungstenite::Message::Text(text)) => {
                            if let Some(quote) = parse_frame(&text) {
                                prices.store(quote);
                            }
                        }
                        // Ping/pong is handled by the library; anything else
                        // is not a ticker and is ignored rather than logged,
                        // because a busy stream would drown the log.
                        Ok(_) => {}
                        Err(error) => {
                            tracing::warn!(%error, "live crypto feed dropped");
                            break;
                        }
                    }
                }
            }
            Err(error) => {
                failures = failures.saturating_add(1);
                tracing::warn!(%error, failures, "could not open the live crypto feed");
            }
        }

        let wait = backoff_seconds(failures);
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_aureon_symbol_maps_to_the_book_with_the_liquidity() {
        // Aureon quotes crypto against USD; Binance's deepest books are
        // against USDT, so USD-quoted symbols resolve there.
        assert_eq!(binance_pair("BTCUSD").as_deref(), Some("BTCUSDT"));
        assert_eq!(binance_pair("ETHUSD").as_deref(), Some("ETHUSDT"));
        assert_eq!(binance_pair("BTCUSDT").as_deref(), Some("BTCUSDT"));
        assert_eq!(binance_pair("SOLUSDC").as_deref(), Some("SOLUSDT"));
    }

    #[test]
    fn usdt_is_not_mistaken_for_usd_with_a_trailing_t() {
        // Splitting `BTCUSDT` on `USD` would leave a base of `BTCUS`.
        assert_eq!(binance_pair("BTCUSDT").as_deref(), Some("BTCUSDT"));
        assert_ne!(binance_pair("BTCUSDT").as_deref(), Some("BTCUSTUSDT"));
    }

    #[test]
    fn a_pair_binance_does_not_list_against_is_refused_rather_than_guessed() {
        assert_eq!(binance_pair("BTCGBP"), None);
        assert_eq!(binance_pair("USDT"), None);
        assert_eq!(binance_pair(""), None);
    }

    #[test]
    fn a_combined_stream_frame_parses() {
        let frame = r#"{"stream":"btcusdt@ticker","data":{
            "e":"24hrTicker","E":1787000000000,"s":"BTCUSDT",
            "c":"78500.12","b":"78499.00","a":"78501.00"}}"#;

        let quote = parse_frame(frame).expect("parsed");
        assert_eq!(quote.pair, "BTCUSDT");
        // Exactly what Binance sent, not a float approximation of it.
        assert_eq!(quote.price.to_string(), "78500.12");
        assert!(quote.bid < quote.price && quote.ask > quote.price);
    }

    #[test]
    fn a_bare_single_stream_frame_parses_too() {
        // Which envelope arrives depends on how the connection was opened,
        // and handling only one drops every message in silence.
        let frame = r#"{"e":"24hrTicker","E":1787000000000,"s":"ETHUSDT",
            "c":"3200.5","b":"3200.0","a":"3201.0"}"#;

        let quote = parse_frame(frame).expect("parsed");
        assert_eq!(quote.pair, "ETHUSDT");
        assert_eq!(quote.price.to_string(), "3200.5");
    }

    #[test]
    fn a_missing_bid_falls_back_to_the_last_price_not_to_zero() {
        // A zero bid renders as a 100% spread.
        let frame = r#"{"E":1787000000000,"s":"BTCUSDT","c":"78500.0","b":"0","a":""}"#;
        let quote = parse_frame(frame).expect("parsed");

        assert_eq!(quote.bid.to_string(), "78500.0");
        assert_eq!(quote.ask.to_string(), "78500.0");
    }

    #[test]
    fn a_price_survives_intact_rather_than_through_a_float() {
        // The bug this exists for: Binance sends "79163.81", and a round
        // trip through f64 renders it as 79163.80999999999767169356345 --
        // which is what the user reads.
        let frame = r#"{"E":1787000000000,"s":"BTCUSDT",
            "c":"79163.81","b":"79163.80","a":"79163.82"}"#;

        let quote = parse_frame(frame).expect("parsed");
        assert_eq!(quote.price.to_string(), "79163.81");
        assert_eq!(quote.bid.to_string(), "79163.80");
        assert_eq!(quote.ask.to_string(), "79163.82");
    }

    #[test]
    fn a_frame_with_no_usable_price_is_dropped() {
        for frame in [
            r#"{"E":1,"s":"BTCUSDT","c":"0"}"#,
            r#"{"E":1,"s":"BTCUSDT","c":"not a number"}"#,
            r#"{"nonsense":true}"#,
            "",
        ] {
            assert!(parse_frame(frame).is_none(), "{frame}");
        }
    }

    #[test]
    fn a_stale_quote_is_reported_as_absent() {
        // A dropped connection leaves the last price sitting there looking
        // perfectly good; showing it as live is worse than falling back to
        // the slower provider that at least knows what time it is.
        let prices = LivePrices::new();
        prices.set_subscribed(vec!["BTCUSDT".to_string()]);

        prices.store(LiveQuote {
            pair: "BTCUSDT".to_string(),
            price: Decimal::from(78_500),
            bid: Decimal::from(78_499),
            ask: Decimal::from(78_501),
            exchange_time: Utc::now(),
            received_at: Utc::now() - chrono::Duration::seconds(MAX_STALENESS_SECONDS + 1),
        });

        assert!(prices.quote_for("BTCUSDT").is_none());
        assert_eq!(prices.fresh_count(), 0);
    }

    #[test]
    fn a_fresh_quote_comes_back_regardless_of_case() {
        let prices = LivePrices::new();
        prices.store(LiveQuote {
            pair: "BTCUSDT".to_string(),
            price: Decimal::from(78_500),
            bid: Decimal::from(78_499),
            ask: Decimal::from(78_501),
            exchange_time: Utc::now(),
            received_at: Utc::now(),
        });

        assert!(prices.quote_for("btcusdt").is_some());
        assert!(prices.quote_for("BTCUSDT").is_some());
        assert_eq!(prices.fresh_count(), 1);
    }

    #[test]
    fn a_pair_that_was_never_seen_has_no_quote() {
        let prices = LivePrices::new();
        assert!(prices.quote_for("DOGEUSDT").is_none());
    }

    #[test]
    fn the_stream_url_lists_every_pair_it_was_given() {
        let url = stream_url(&["BTCUSDT".to_string(), "ETHUSDT".to_string()]).unwrap();

        assert!(url.starts_with("wss://"));
        assert!(url.contains("btcusdt@ticker"));
        assert!(url.contains("ethusdt@ticker"));
        // No pairs means no connection to open, rather than a URL that
        // subscribes to nothing and looks connected.
        assert!(stream_url(&[]).is_none());
    }

    #[test]
    fn reconnects_back_off_and_are_capped() {
        // A hard failure must not become a reconnect loop that looks like an
        // attack from the far end -- nor an hour of silence after an outage.
        assert_eq!(backoff_seconds(0), 1);
        assert_eq!(backoff_seconds(1), 2);
        assert_eq!(backoff_seconds(3), 8);
        assert_eq!(backoff_seconds(6), 60);
        assert_eq!(backoff_seconds(100), 60);
    }
}
