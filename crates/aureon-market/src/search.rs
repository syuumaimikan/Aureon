//! Symbol resolution across the whole listed universe.
//!
//! The curated catalog in [`crate::universe`] is only the offline fast path.
//! Every other listed ticker — the rest of the TSE, the full US tape, more
//! crypto pairs — is resolved here through the provider's search endpoint and
//! mapped back onto an [`InstrumentId`] Aureon can quote and chart.

use aureon_core::{AssetClass, InstrumentId};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};

use crate::{
    error::{MarketDataError, Result},
    universe::{search_catalog_in_sector, MarketVenue},
};

const DEFAULT_SEARCH_BASE_URL: &str = "https://query2.finance.yahoo.com";
const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Aureon/0.1";

/// One resolved instrument, whether it came from the catalog or a live lookup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolSearchResult {
    pub id: InstrumentId,
    pub display_name: String,
    pub display_name_ja: Option<String>,
    pub venue: MarketVenue,
    /// Vendor symbol the provider expects (e.g. `7203.T`, `BTC-USD`).
    pub provider_symbol: String,
    /// `catalog` when served offline, `yahoo-finance` when resolved live.
    pub source: &'static str,
    /// The sector, when the catalog knows one.
    ///
    /// `None` for a live-resolved ticker rather than a guess: the provider
    /// does not return a sector in a form that matches the catalog's
    /// vocabulary, and inventing one would make a sector filter quietly
    /// unreliable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sector: Option<String>,
}

/// Symbol discovery is a separate capability from price data: a provider can
/// serve prices without serving search, and vice versa.
pub trait SymbolSearchProvider: Send + Sync {
    fn search<'a>(
        &'a self,
        query: String,
        limit: usize,
    ) -> crate::provider::ProviderFuture<'a, Result<Vec<SymbolSearchResult>>>;
}

/// Yahoo Finance symbol search. Covers every TSE and US listing plus the
/// crypto, FX, index, and commodity tickers Aureon can chart.
#[derive(Debug, Clone)]
pub struct YahooSymbolSearchProvider {
    client: Client,
    base_url: String,
}

impl Default for YahooSymbolSearchProvider {
    fn default() -> Self {
        Self::new(None)
    }
}

impl YahooSymbolSearchProvider {
    pub fn new(base_url: Option<String>) -> Self {
        let client = Client::builder()
            .user_agent(DEFAULT_USER_AGENT)
            .build()
            .expect("yahoo search client should build");

        Self {
            client,
            base_url: base_url.unwrap_or_else(|| DEFAULT_SEARCH_BASE_URL.to_string()),
        }
    }

    fn build_url(&self, query: &str, limit: usize) -> Result<Url> {
        let mut url = Url::parse(self.base_url.trim_end_matches('/'))
            .map_err(|error| MarketDataError::Provider(error.to_string()))?;
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| MarketDataError::Provider("invalid search base URL".to_string()))?;
            segments.push("v1");
            segments.push("finance");
            segments.push("search");
        }

        url.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("quotesCount", &limit.to_string())
            .append_pair("newsCount", "0")
            .append_pair("listsCount", "0");

        Ok(url)
    }
}

impl SymbolSearchProvider for YahooSymbolSearchProvider {
    fn search<'a>(
        &'a self,
        query: String,
        limit: usize,
    ) -> crate::provider::ProviderFuture<'a, Result<Vec<SymbolSearchResult>>> {
        Box::pin(async move {
            let query = query.trim().to_string();
            if query.is_empty() {
                return Err(MarketDataError::InvalidRequest(
                    "search query must not be empty".to_string(),
                ));
            }

            let limit = limit.clamp(1, 50);
            let url = self.build_url(&query, limit)?;
            let response = self
                .client
                .get(url)
                .send()
                .await
                .map_err(|error| MarketDataError::Provider(error.to_string()))?;
            let status = response.status();
            if !status.is_success() {
                return Err(MarketDataError::Provider(format!(
                    "symbol search failed with HTTP {status}"
                )));
            }

            let body = response
                .json::<YahooSearchResponse>()
                .await
                .map_err(|error| MarketDataError::Provider(error.to_string()))?;

            Ok(body
                .quotes
                .into_iter()
                .filter_map(|quote| quote.into_result())
                .take(limit)
                .collect())
        })
    }
}

/// Resolve a query against the catalog first, then the live provider.
///
/// Catalog hits are ranked ahead of live hits because they carry curated
/// Japanese names and sector labels, and they never fail offline.
pub async fn resolve_symbols(
    provider: Option<&dyn SymbolSearchProvider>,
    query: &str,
    limit: usize,
) -> Vec<SymbolSearchResult> {
    resolve_symbols_in_sector(provider, query, None, limit).await
}

/// Resolve, optionally narrowed to one catalog sector.
///
/// A sector is a catalog classification, so a sector filter is answered from
/// the catalog alone — the live provider is not consulted. That is why it is
/// a separate entry point rather than a filter applied to the merged list:
/// asking the provider for results that would all be discarded is a slow way
/// to return nothing.
pub async fn resolve_symbols_in_sector(
    provider: Option<&dyn SymbolSearchProvider>,
    query: &str,
    sector: Option<&str>,
    limit: usize,
) -> Vec<SymbolSearchResult> {
    let limit = limit.clamp(1, 50);
    let mut results: Vec<SymbolSearchResult> = search_catalog_in_sector(query, sector, limit)
        .into_iter()
        .map(|entry| SymbolSearchResult {
            provider_symbol: provider_symbol_for(&entry.id),
            id: entry.id.clone(),
            display_name: entry.display_name.clone(),
            display_name_ja: Some(entry.display_name_ja.clone()),
            venue: entry.venue,
            source: "catalog",
            sector: entry.sector.clone(),
        })
        .collect();

    // A sector filter is a catalog question; the provider cannot answer it.
    if sector.is_some() || results.len() >= limit {
        results.truncate(limit);
        return results;
    }

    let Some(provider) = provider else {
        return results;
    };

    match provider.search(query.to_string(), limit).await {
        Ok(remote) => {
            for candidate in remote {
                if results.len() >= limit {
                    break;
                }
                let already_known = results.iter().any(|existing| {
                    existing.id.symbol == candidate.id.symbol
                        && existing.id.asset_class == candidate.id.asset_class
                });
                if !already_known {
                    results.push(candidate);
                }
            }
        }
        Err(error) => {
            tracing::debug!(error = %error, query, "live symbol search failed");
        }
    }

    results
}

/// Vendor symbol for an instrument, mirroring the price provider's mapping.
pub fn provider_symbol_for(id: &InstrumentId) -> String {
    let symbol = id.symbol.trim().to_uppercase();
    match id.asset_class {
        AssetClass::Crypto => {
            if symbol.contains('-') {
                return symbol;
            }
            // Yahoo names crypto pairs `BASE-QUOTE`. Every fiat quote has to
            // be split, not just USD: a JPY-denominated user asking for
            // BTCJPY would otherwise get "symbol may be delisted", which is
            // the primary audience for this platform.
            //
            // Longest first, so `USDT` is not mistaken for `USD` with a
            // trailing T -- that would turn BTCUSDT into `BTCUS-DT`.
            const FIAT_QUOTES: [&str; 9] = [
                "USDT", "USDC", "JPY", "USD", "EUR", "GBP", "KRW", "AUD", "CAD",
            ];
            for quote in FIAT_QUOTES {
                if let Some(base) = symbol.strip_suffix(quote) {
                    if !base.is_empty() {
                        return format!("{base}-{quote}");
                    }
                }
            }
            symbol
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
            "SPX" | "GSPC" => "^GSPC".to_string(),
            "NDX" => "^NDX".to_string(),
            "IXIC" => "^IXIC".to_string(),
            "DJI" | "DJIA" => "^DJI".to_string(),
            "N225" | "NIKKEI" => "^N225".to_string(),
            // TOPIX is deliberately absent. The provider serves no cash
            // TOPIX index under any ticker -- only ETFs tracking it and the
            // `TPY=F` future. Mapping the index onto the future would answer
            // a question about one instrument with prices from another, so
            // the catalog does not offer it and a search for "TOPIX" returns
            // the tracking ETFs instead, which is the actionable answer.
            "VIX" => "^VIX".to_string(),
            other if other.starts_with('^') => symbol,
            _ => symbol,
        },
        AssetClass::Commodity => match symbol.as_str() {
            "XAUUSD" => "GC=F".to_string(),
            "XAGUSD" => "SI=F".to_string(),
            "WTI" | "USOIL" => "CL=F".to_string(),
            "NGAS" => "NG=F".to_string(),
            _ => symbol,
        },
        AssetClass::Stock | AssetClass::Etf => match id.exchange.as_deref() {
            Some(exchange)
                if matches!(
                    exchange.trim().to_ascii_uppercase().as_str(),
                    "TSE" | "JPX" | "TYO"
                ) =>
            {
                if symbol.ends_with(".T") {
                    symbol
                } else {
                    format!("{symbol}.T")
                }
            }
            _ => symbol,
        },
    }
}

/// Invert a vendor symbol back into an Aureon instrument.
pub fn instrument_from_provider_symbol(
    provider_symbol: &str,
    quote_type: Option<&str>,
    exchange: Option<&str>,
) -> Option<(InstrumentId, MarketVenue)> {
    let raw = provider_symbol.trim().to_uppercase();
    if raw.is_empty() {
        return None;
    }

    let quote_type = quote_type.unwrap_or("").to_ascii_uppercase();

    if raw.starts_with('^') || quote_type == "INDEX" {
        let symbol = raw.trim_start_matches('^').to_string();
        let normalized = match symbol.as_str() {
            "GSPC" => "SPX".to_string(),
            other => other.to_string(),
        };
        return Some((
            InstrumentId::new(normalized, AssetClass::Index),
            MarketVenue::Index,
        ));
    }

    if raw.ends_with("=X") || quote_type == "CURRENCY" {
        let symbol = raw.trim_end_matches("=X").to_string();
        return Some((
            InstrumentId::new(symbol, AssetClass::Forex),
            MarketVenue::Forex,
        ));
    }

    if raw.ends_with("=F") || quote_type == "FUTURE" {
        return Some((
            InstrumentId::new(raw, AssetClass::Commodity),
            MarketVenue::Commodity,
        ));
    }

    if quote_type == "CRYPTOCURRENCY" || raw.ends_with("-USD") {
        let symbol = raw.replace('-', "");
        return Some((
            InstrumentId::new(symbol, AssetClass::Crypto),
            MarketVenue::Crypto,
        ));
    }

    if let Some(code) = raw.strip_suffix(".T") {
        let asset_class = if quote_type == "ETF" {
            AssetClass::Etf
        } else {
            AssetClass::Stock
        };
        return Some((
            InstrumentId::new(code, asset_class).with_exchange("TSE"),
            MarketVenue::Tse,
        ));
    }

    // Anything left with a foreign suffix is a market Aureon does not price yet.
    if raw.contains('.') {
        return None;
    }

    let asset_class = if quote_type == "ETF" {
        AssetClass::Etf
    } else {
        AssetClass::Stock
    };
    let mut id = InstrumentId::new(raw, asset_class);
    if let Some(exchange) = exchange.filter(|value| !value.trim().is_empty()) {
        id = id.with_exchange(exchange);
    }
    Some((id, MarketVenue::Us))
}

#[derive(Debug, Deserialize)]
struct YahooSearchResponse {
    #[serde(default)]
    quotes: Vec<YahooSearchQuote>,
}

#[derive(Debug, Deserialize)]
struct YahooSearchQuote {
    symbol: Option<String>,
    #[serde(rename = "quoteType")]
    quote_type: Option<String>,
    #[serde(rename = "shortname")]
    short_name: Option<String>,
    #[serde(rename = "longname")]
    long_name: Option<String>,
    #[serde(rename = "exchDisp")]
    exchange_display: Option<String>,
    exchange: Option<String>,
}

impl YahooSearchQuote {
    fn into_result(self) -> Option<SymbolSearchResult> {
        let provider_symbol = self.symbol.clone()?;
        let (id, venue) = instrument_from_provider_symbol(
            &provider_symbol,
            self.quote_type.as_deref(),
            self.exchange.as_deref(),
        )?;
        let display_name = self
            .long_name
            .or(self.short_name)
            .or_else(|| self.exchange_display.clone())
            .unwrap_or_else(|| id.symbol.clone());

        Some(SymbolSearchResult {
            sector: None,
            id,
            display_name,
            display_name_ja: None,
            venue,
            provider_symbol,
            source: "yahoo-finance",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_japanese_listing_back_to_tse_instrument() {
        let (id, venue) = instrument_from_provider_symbol("6501.T", Some("EQUITY"), Some("JPX"))
            .expect("TSE listing should resolve");
        assert_eq!(id.symbol, "6501");
        assert_eq!(id.exchange.as_deref(), Some("TSE"));
        assert_eq!(venue, MarketVenue::Tse);
    }

    #[test]
    fn maps_crypto_pair_back_to_instrument() {
        let (id, venue) = instrument_from_provider_symbol("BTC-USD", Some("CRYPTOCURRENCY"), None)
            .expect("crypto pair should resolve");
        assert_eq!(id.symbol, "BTCUSD");
        assert_eq!(id.asset_class, AssetClass::Crypto);
        assert_eq!(venue, MarketVenue::Crypto);
    }

    #[test]
    fn rejects_unsupported_foreign_listings() {
        assert!(instrument_from_provider_symbol("BMW.DE", Some("EQUITY"), Some("GER")).is_none());
    }

    #[test]
    fn provider_symbol_round_trips_for_tse() {
        let id = InstrumentId::new("7203", AssetClass::Stock).with_exchange("TSE");
        assert_eq!(provider_symbol_for(&id), "7203.T");
    }

    #[test]
    fn provider_symbol_maps_nikkei_index() {
        let id = InstrumentId::new("N225", AssetClass::Index);
        assert_eq!(provider_symbol_for(&id), "^N225");
    }

    #[test]
    fn every_catalogued_index_maps_to_a_provider_ticker() {
        // A wrong ticker fails as "this index has no data", which reads as an
        // outage rather than as a typo -- so each one is pinned here.
        for (symbol, expected) in [
            ("SPX", "^GSPC"),
            ("NDX", "^NDX"),
            ("DJI", "^DJI"),
            ("N225", "^N225"),
            ("VIX", "^VIX"),
        ] {
            let id = InstrumentId::new(symbol, AssetClass::Index);
            assert_eq!(provider_symbol_for(&id), expected, "{symbol}");
        }
    }

    #[test]
    fn an_index_ticker_round_trips_back_to_its_catalogue_symbol() {
        // Otherwise a search result would carry a symbol the rest of the app
        // cannot look up again.
        for symbol in ["SPX", "N225", "DJI", "NDX", "VIX"] {
            let id = InstrumentId::new(symbol, AssetClass::Index);
            let provider = provider_symbol_for(&id);
            let (back, _) =
                instrument_from_provider_symbol(&provider, Some("INDEX"), None).expect(symbol);
            assert_eq!(back.symbol, symbol, "{provider}");
        }
    }

    #[tokio::test]
    async fn resolves_from_catalog_without_a_live_provider() {
        let results = resolve_symbols(None, "トヨタ", 5).await;
        assert!(results.iter().any(|item| item.id.symbol == "7203"));
        assert_eq!(results[0].source, "catalog");
    }
}

#[cfg(test)]
mod crypto_pair_tests {
    use super::provider_symbol_for;
    use aureon_core::{AssetClass, InstrumentId};

    fn crypto(symbol: &str) -> String {
        provider_symbol_for(&InstrumentId::new(symbol, AssetClass::Crypto))
    }

    #[test]
    fn a_dollar_pair_is_split() {
        assert_eq!(crypto("BTCUSD"), "BTC-USD");
    }

    #[test]
    fn a_yen_pair_is_split_too() {
        // The case that was broken: a JPY-denominated user asking for BTCJPY
        // got "symbol may be delisted", which is the primary audience here.
        assert_eq!(crypto("BTCJPY"), "BTC-JPY");
        assert_eq!(crypto("ETHJPY"), "ETH-JPY");
    }

    #[test]
    fn a_stablecoin_quote_is_not_mistaken_for_its_prefix() {
        // Matching "USD" first would turn BTCUSDT into `BTCUS-DT`, which is
        // not a symbol anywhere.
        assert_eq!(crypto("BTCUSDT"), "BTC-USDT");
        assert_eq!(crypto("ETHUSDC"), "ETH-USDC");
    }

    #[test]
    fn an_already_split_pair_is_left_alone() {
        assert_eq!(crypto("BTC-USD"), "BTC-USD");
    }

    #[test]
    fn a_bare_ticker_with_no_quote_passes_through() {
        assert_eq!(crypto("BTC"), "BTC");
    }

    #[test]
    fn a_quote_that_is_the_whole_symbol_is_not_split_into_nothing() {
        // "JPY" alone must not become "-JPY".
        assert_eq!(crypto("JPY"), "JPY");
        assert_eq!(crypto("USD"), "USD");
    }
}
