//! What something was worth, at the moment it moved.
//!
//! Every figure in a crypto tax report comes from a price lookup, so this is
//! where the report is most easily wrong and hardest to check afterwards. Two
//! decisions follow from that.
//!
//! **A missing price is an error, not a zero.** Treating an unknown price as
//! zero turns an unpriceable disposal into a total loss and an unpriceable
//! acquisition into free money, and both look like plausible numbers on a
//! summary page.
//!
//! **Every lookup is auditable.** [`RecordedPrice`] carries where the figure
//! came from and how far it was from the requested time, because "why is this
//! gain what it is" is the question a user asks when a number surprises them.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, TimeZone, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::{TaxError, TaxResult};
use crate::transaction::Asset;

/// A price, with enough context to explain itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedPrice {
    pub asset: Asset,
    pub quote: Asset,
    pub price: Decimal,
    /// The timestamp of the observation actually used.
    pub observed_at: DateTime<Utc>,
    /// Where it came from — an exchange, a vendor, or the user.
    pub source: String,
}

/// Somewhere a price can be looked up.
pub trait PriceSource: Send + Sync {
    /// The price of one unit of `asset` in `quote` at `at`.
    ///
    /// Returns [`TaxError::MissingPrice`] rather than a default when nothing
    /// is known: a report is better wrong-and-loud than wrong-and-quiet.
    fn price_at(&self, asset: &Asset, quote: &Asset, at: DateTime<Utc>) -> TaxResult<Decimal>;

    /// The most recent price known, however old it is.
    ///
    /// # Why this is separate from [`Self::price_at`]
    ///
    /// They answer different questions. "What was BTC worth when this trade
    /// happened" must refuse an observation from the wrong day, because the
    /// answer would be wrong. "What is BTC worth now" wants the newest close
    /// there is: it may be twenty hours old, but the alternative is reporting
    /// that a holding has no value, which is a stronger and falser claim.
    ///
    /// Without this split, a daily-resolution table reports every crypto
    /// holding as unpriced from 13:00 UTC until the next day's bar lands.
    fn latest_price(&self, asset: &Asset, quote: &Asset) -> TaxResult<Decimal> {
        self.price_at(asset, quote, Utc::now())
    }

    /// The same lookup, with its provenance. Defaults to wrapping
    /// [`Self::price_at`] for sources that cannot say more.
    fn recorded_price_at(
        &self,
        asset: &Asset,
        quote: &Asset,
        at: DateTime<Utc>,
    ) -> TaxResult<RecordedPrice> {
        Ok(RecordedPrice {
            asset: asset.clone(),
            quote: quote.clone(),
            price: self.price_at(asset, quote, at)?,
            observed_at: at,
            source: "unknown".to_string(),
        })
    }
}

/// How far from the requested minute a price may be taken, for minute data.
///
/// Crypto trades continuously, so a gap this wide means the series genuinely
/// has a hole rather than that the market was closed. Wider than this and the
/// figure stops describing the transaction.
pub const MAX_PRICE_GAP: Duration = Duration::minutes(30);

/// The gap allowed for daily data.
///
/// A daily series has one observation per day, so the nearest one to an
/// afternoon trade is legitimately hours away — refusing it would make every
/// figure unresolvable. Half a day, so a trade is always matched to the
/// closest daily close rather than reaching past it to the next.
pub const MAX_DAILY_PRICE_GAP: Duration = Duration::hours(13);

/// How often the source observes a price.
///
/// The tolerance for "near enough" is a property of the data, not a global
/// constant: 30 minutes is right for minute bars and refuses every lookup
/// against daily ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    #[default]
    Minute,
    Daily,
}

impl Resolution {
    fn max_gap(&self) -> Duration {
        match self {
            Self::Minute => MAX_PRICE_GAP,
            Self::Daily => MAX_DAILY_PRICE_GAP,
        }
    }
}

/// Minute-resolution price history, held in memory.
///
/// Minute resolution because that is the granularity a disposal actually
/// happens at: an hourly close can be several percent away from the price a
/// trade filled at, and that difference lands directly in the reported gain.
#[derive(Debug, Default, Clone)]
pub struct PriceTable {
    /// `(asset, quote) -> timestamp -> price`, ordered so the nearest
    /// observation either side can be found without scanning.
    series: BTreeMap<(String, String), BTreeMap<i64, Decimal>>,
    source: String,
    resolution: Resolution,
}

impl PriceTable {
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            series: BTreeMap::new(),
            source: source.into(),
            resolution: Resolution::Minute,
        }
    }

    /// Declare how often the source observes, which sets how far a lookup may
    /// reach. Building a table from daily bars without this refuses every
    /// lookup that is not within half an hour of midnight.
    pub fn with_resolution(mut self, resolution: Resolution) -> Self {
        self.resolution = resolution;
        self
    }

    /// Record one observation.
    pub fn insert(
        &mut self,
        asset: &Asset,
        quote: &Asset,
        at: DateTime<Utc>,
        price: Decimal,
    ) -> &mut Self {
        self.series
            .entry((asset.as_str().to_string(), quote.as_str().to_string()))
            .or_default()
            // Keyed by whole minutes: the source is minute data, and keying by
            // the exact second would make two observations of the same minute
            // into two points.
            .insert(at.timestamp() / 60, price);
        self
    }

    /// How many observations are held.
    pub fn len(&self) -> usize {
        self.series.values().map(|points| points.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The nearest observation to `at`, within [`MAX_PRICE_GAP`].
    ///
    /// Nearest in either direction rather than the last one before: a
    /// transaction one minute after the last observation of the day is better
    /// served by that observation than refused, and a gap large enough to
    /// matter is caught by the bound rather than by direction.
    fn nearest(
        &self,
        asset: &Asset,
        quote: &Asset,
        at: DateTime<Utc>,
    ) -> Option<(DateTime<Utc>, Decimal)> {
        let points = self
            .series
            .get(&(asset.as_str().to_string(), quote.as_str().to_string()))?;
        let wanted = at.timestamp() / 60;

        let before = points.range(..=wanted).next_back();
        let after = points.range(wanted..).next();

        let pick = match (before, after) {
            (Some((earlier, earlier_price)), Some((later, later_price))) => {
                if wanted - earlier <= later - wanted {
                    (*earlier, *earlier_price)
                } else {
                    (*later, *later_price)
                }
            }
            (Some((minute, price)), None) | (None, Some((minute, price))) => (*minute, *price),
            (None, None) => return None,
        };

        let observed = DateTime::from_timestamp(pick.0 * 60, 0)?;
        if (observed - at).num_minutes().abs() > self.resolution.max_gap().num_minutes() {
            return None;
        }
        Some((observed, pick.1))
    }
}

impl PriceTable {
    /// The newest observation for a pair, with its timestamp.
    fn newest(&self, asset: &Asset, quote: &Asset) -> Option<(DateTime<Utc>, Decimal)> {
        let series = self.series.get(&(asset.to_string(), quote.to_string()))?;
        let (stamp, price) = series.iter().next_back()?;
        Utc.timestamp_opt(*stamp, 0).single().map(|at| (at, *price))
    }
}

impl PriceSource for PriceTable {
    fn latest_price(&self, asset: &Asset, quote: &Asset) -> TaxResult<Decimal> {
        if asset == quote {
            return Ok(Decimal::ONE);
        }

        if let Some((_, price)) = self.newest(asset, quote) {
            return Ok(price);
        }

        // The same single cross-rate hop `price_at` allows, for the common
        // case of holding USDT prices and needing JPY.
        for bridge in ["USDT", "USD", "BTC", "ETH"] {
            let bridge = Asset::new(bridge);
            if bridge == *asset || bridge == *quote {
                continue;
            }
            if let (Some((_, left)), Some((_, right))) =
                (self.newest(asset, &bridge), self.newest(&bridge, quote))
            {
                return Ok(left * right);
            }
        }

        Err(TaxError::MissingPrice {
            asset: asset.to_string(),
            quote: quote.to_string(),
            at: Utc::now(),
        })
    }

    fn price_at(&self, asset: &Asset, quote: &Asset, at: DateTime<Utc>) -> TaxResult<Decimal> {
        // An asset quoted in itself is 1, whatever the table says.
        if asset == quote {
            return Ok(Decimal::ONE);
        }

        if let Some((_, price)) = self.nearest(asset, quote, at) {
            return Ok(price);
        }

        // A cross rate through the quote's own price, for the common case of
        // holding USDT prices and needing JPY. Only one hop: chaining further
        // would compound two spreads into a figure nobody could check.
        for bridge in ["USDT", "USD", "BTC", "ETH"] {
            let bridge = Asset::new(bridge);
            if bridge == *asset || bridge == *quote {
                continue;
            }
            if let (Some((_, left)), Some((_, right))) = (
                self.nearest(asset, &bridge, at),
                self.nearest(&bridge, quote, at),
            ) {
                return Ok(left * right);
            }
        }

        Err(TaxError::MissingPrice {
            asset: asset.to_string(),
            quote: quote.to_string(),
            at,
        })
    }

    fn recorded_price_at(
        &self,
        asset: &Asset,
        quote: &Asset,
        at: DateTime<Utc>,
    ) -> TaxResult<RecordedPrice> {
        if asset == quote {
            return Ok(RecordedPrice {
                asset: asset.clone(),
                quote: quote.clone(),
                price: Decimal::ONE,
                observed_at: at,
                source: "identity".to_string(),
            });
        }

        match self.nearest(asset, quote, at) {
            Some((observed_at, price)) => Ok(RecordedPrice {
                asset: asset.clone(),
                quote: quote.clone(),
                price,
                observed_at,
                source: self.source.clone(),
            }),
            None => Ok(RecordedPrice {
                asset: asset.clone(),
                quote: quote.clone(),
                price: self.price_at(asset, quote, at)?,
                observed_at: at,
                // Named so a surprising figure can be traced to a cross rate
                // rather than a direct observation.
                source: format!("{} (cross rate)", self.source),
            }),
        }
    }
}

/// Prices supplied by the user, one per asset, fixed for all time.
///
/// For an asset no price feed covers — a custom token, an NFT collection —
/// where the alternative is excluding it from the report entirely.
#[derive(Debug, Default, Clone)]
pub struct ManualPrices {
    prices: BTreeMap<(String, String), Decimal>,
}

impl ManualPrices {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, asset: &Asset, quote: &Asset, price: Decimal) -> &mut Self {
        self.prices.insert(
            (asset.as_str().to_string(), quote.as_str().to_string()),
            price,
        );
        self
    }
}

impl PriceSource for ManualPrices {
    fn price_at(&self, asset: &Asset, quote: &Asset, at: DateTime<Utc>) -> TaxResult<Decimal> {
        if asset == quote {
            return Ok(Decimal::ONE);
        }
        self.prices
            .get(&(asset.as_str().to_string(), quote.as_str().to_string()))
            .copied()
            .ok_or_else(|| TaxError::MissingPrice {
                asset: asset.to_string(),
                quote: quote.to_string(),
                at,
            })
    }
}

/// Try each source in turn, in the order given.
///
/// Put the most specific first: a user's own price for a token should win over
/// a feed's guess at it.
pub struct LayeredPrices {
    sources: Vec<Box<dyn PriceSource>>,
}

impl LayeredPrices {
    pub fn new(sources: Vec<Box<dyn PriceSource>>) -> Self {
        Self { sources }
    }
}

impl PriceSource for LayeredPrices {
    fn latest_price(&self, asset: &Asset, quote: &Asset) -> TaxResult<Decimal> {
        // Forwarded rather than inherited from the default, which would fall
        // back to `price_at(now)` and reintroduce the staleness limit this
        // method exists to step around.
        for source in &self.sources {
            if let Ok(price) = source.latest_price(asset, quote) {
                return Ok(price);
            }
        }
        Err(TaxError::MissingPrice {
            asset: asset.to_string(),
            quote: quote.to_string(),
            at: Utc::now(),
        })
    }

    fn price_at(&self, asset: &Asset, quote: &Asset, at: DateTime<Utc>) -> TaxResult<Decimal> {
        for source in &self.sources {
            if let Ok(price) = source.price_at(asset, quote, at) {
                return Ok(price);
            }
        }
        Err(TaxError::MissingPrice {
            asset: asset.to_string(),
            quote: quote.to_string(),
            at,
        })
    }

    fn recorded_price_at(
        &self,
        asset: &Asset,
        quote: &Asset,
        at: DateTime<Utc>,
    ) -> TaxResult<RecordedPrice> {
        for source in &self.sources {
            if let Ok(recorded) = source.recorded_price_at(asset, quote, at) {
                return Ok(recorded);
            }
        }
        Err(TaxError::MissingPrice {
            asset: asset.to_string(),
            quote: quote.to_string(),
            at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn table() -> PriceTable {
        let mut table = PriceTable::new("test-feed");
        let btc = Asset::new("BTC");
        let jpy = Asset::new("JPY");
        table.insert(&btc, &jpy, at("2026-03-01T09:00:00Z"), dec!(9000000));
        table.insert(&btc, &jpy, at("2026-03-01T09:01:00Z"), dec!(9010000));
        table.insert(&btc, &jpy, at("2026-03-01T09:02:00Z"), dec!(9020000));
        table
    }

    #[test]
    fn an_exact_minute_returns_that_minutes_price() {
        let price = table()
            .price_at(
                &Asset::new("BTC"),
                &Asset::new("JPY"),
                at("2026-03-01T09:01:00Z"),
            )
            .unwrap();
        assert_eq!(price, dec!(9010000));
    }

    #[test]
    fn any_time_within_a_minute_gets_that_minutes_price() {
        // The data is minute resolution, so a trade at 09:01:50 happened
        // during the 09:01 bar. Reaching forward to 09:02 because it is
        // "nearer in seconds" would use a price from after the trade.
        for second in ["09:01:00", "09:01:20", "09:01:50", "09:01:59"] {
            let price = table()
                .price_at(
                    &Asset::new("BTC"),
                    &Asset::new("JPY"),
                    at(&format!("2026-03-01T{second}Z")),
                )
                .unwrap();
            assert_eq!(price, dec!(9010000), "at {second}");
        }
    }

    #[test]
    fn a_minute_with_no_observation_takes_the_nearest_one_either_side() {
        // Feeds have holes. Within the gap bound, the closest observation is a
        // better answer than refusing to value the transaction at all.
        let mut table = PriceTable::new("test-feed");
        let btc = Asset::new("BTC");
        let jpy = Asset::new("JPY");
        table.insert(&btc, &jpy, at("2026-03-01T09:00:00Z"), dec!(9000000));
        table.insert(&btc, &jpy, at("2026-03-01T09:10:00Z"), dec!(9100000));

        // 09:04 is nearer to 09:00; 09:06 is nearer to 09:10.
        assert_eq!(
            table
                .price_at(&btc, &jpy, at("2026-03-01T09:04:00Z"))
                .unwrap(),
            dec!(9000000)
        );
        assert_eq!(
            table
                .price_at(&btc, &jpy, at("2026-03-01T09:06:00Z"))
                .unwrap(),
            dec!(9100000)
        );
    }

    #[test]
    fn a_gap_too_wide_to_describe_the_trade_is_an_error_not_a_guess() {
        // A price from hours away is not the price the trade filled at, and a
        // silently-substituted one lands directly in the reported gain.
        let error = table()
            .price_at(
                &Asset::new("BTC"),
                &Asset::new("JPY"),
                at("2026-03-01T15:00:00Z"),
            )
            .unwrap_err();
        assert!(matches!(error, TaxError::MissingPrice { .. }));
    }

    #[test]
    fn an_unknown_asset_is_an_error_rather_than_zero() {
        // Zero would turn an unpriceable disposal into a total loss and an
        // unpriceable acquisition into free money.
        let error = table()
            .price_at(
                &Asset::new("SHIB"),
                &Asset::new("JPY"),
                at("2026-03-01T09:00:00Z"),
            )
            .unwrap_err();
        assert!(matches!(error, TaxError::MissingPrice { .. }));
    }

    #[test]
    fn an_asset_priced_in_itself_is_one() {
        let price = table()
            .price_at(
                &Asset::new("BTC"),
                &Asset::new("BTC"),
                at("2026-03-01T09:00:00Z"),
            )
            .unwrap();
        assert_eq!(price, Decimal::ONE);
    }

    #[test]
    fn a_cross_rate_is_used_when_there_is_no_direct_pair() {
        // Holding USDT prices and needing JPY is the common case for anyone
        // who trades on an offshore exchange.
        let mut table = PriceTable::new("test-feed");
        let sol = Asset::new("SOL");
        let usdt = Asset::new("USDT");
        let jpy = Asset::new("JPY");
        table.insert(&sol, &usdt, at("2026-03-01T09:00:00Z"), dec!(150));
        table.insert(&usdt, &jpy, at("2026-03-01T09:00:00Z"), dec!(150));

        let price = table
            .price_at(&sol, &jpy, at("2026-03-01T09:00:00Z"))
            .unwrap();
        assert_eq!(price, dec!(22500));
    }

    #[test]
    fn a_cross_rate_says_so_when_asked_where_it_came_from() {
        // A surprising figure should be traceable to a cross rate rather than
        // looking like a direct observation.
        let mut table = PriceTable::new("test-feed");
        let sol = Asset::new("SOL");
        let usdt = Asset::new("USDT");
        let jpy = Asset::new("JPY");
        table.insert(&sol, &usdt, at("2026-03-01T09:00:00Z"), dec!(150));
        table.insert(&usdt, &jpy, at("2026-03-01T09:00:00Z"), dec!(150));

        let recorded = table
            .recorded_price_at(&sol, &jpy, at("2026-03-01T09:00:00Z"))
            .unwrap();
        assert!(
            recorded.source.contains("cross rate"),
            "{}",
            recorded.source
        );
    }

    #[test]
    fn a_recorded_price_names_the_observation_it_used() {
        let recorded = table()
            .recorded_price_at(
                &Asset::new("BTC"),
                &Asset::new("JPY"),
                at("2026-03-01T09:01:20Z"),
            )
            .unwrap();
        assert_eq!(recorded.observed_at, at("2026-03-01T09:01:00Z"));
        assert_eq!(recorded.source, "test-feed");
    }

    #[test]
    fn two_observations_in_one_minute_collapse_to_one_point() {
        // The source is minute data; keying by the second would make one
        // minute into sixty points and inflate the table for nothing.
        let mut table = PriceTable::new("test-feed");
        let btc = Asset::new("BTC");
        let jpy = Asset::new("JPY");
        table.insert(&btc, &jpy, at("2026-03-01T09:00:10Z"), dec!(9000000));
        table.insert(&btc, &jpy, at("2026-03-01T09:00:50Z"), dec!(9005000));
        assert_eq!(table.len(), 1);
        assert_eq!(
            table
                .price_at(&btc, &jpy, at("2026-03-01T09:00:00Z"))
                .unwrap(),
            dec!(9005000)
        );
    }

    #[test]
    fn a_users_own_price_wins_over_a_feeds_guess() {
        // For a token no feed covers properly, the user's figure is the better
        // one — and the alternative is excluding it from the report.
        let mut manual = ManualPrices::new();
        let token = Asset::new("MYTOKEN");
        let jpy = Asset::new("JPY");
        manual.set(&token, &jpy, dec!(42));

        let mut feed = PriceTable::new("feed");
        feed.insert(&token, &jpy, at("2026-03-01T09:00:00Z"), dec!(1));

        let layered = LayeredPrices::new(vec![Box::new(manual), Box::new(feed)]);
        assert_eq!(
            layered
                .price_at(&token, &jpy, at("2026-03-01T09:00:00Z"))
                .unwrap(),
            dec!(42)
        );
    }

    #[test]
    fn a_layered_lookup_falls_through_to_the_next_source() {
        let manual = ManualPrices::new();
        let layered = LayeredPrices::new(vec![Box::new(manual), Box::new(table())]);
        assert_eq!(
            layered
                .price_at(
                    &Asset::new("BTC"),
                    &Asset::new("JPY"),
                    at("2026-03-01T09:00:00Z")
                )
                .unwrap(),
            dec!(9000000)
        );
    }

    #[test]
    fn a_layered_lookup_with_nothing_to_offer_still_errors() {
        let layered = LayeredPrices::new(vec![Box::new(ManualPrices::new())]);
        assert!(layered
            .price_at(
                &Asset::new("BTC"),
                &Asset::new("JPY"),
                at("2026-03-01T09:00:00Z")
            )
            .is_err());
    }
}

#[cfg(test)]
mod resolution_tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn daily() -> PriceTable {
        let mut table = PriceTable::new("daily-bars").with_resolution(Resolution::Daily);
        let btc = Asset::new("BTC");
        let jpy = Asset::new("JPY");
        table.insert(&btc, &jpy, at("2026-08-24T00:00:00Z"), dec!(12000000));
        table.insert(&btc, &jpy, at("2026-08-25T00:00:00Z"), dec!(12350000));
        table
    }

    #[test]
    fn a_daily_table_can_value_an_afternoon_trade() {
        // The bug this fixes: a 30-minute tolerance refuses every lookup
        // against daily bars except the few minutes around midnight, so a
        // portfolio valued at 08:33 showed every asset as unpriced.
        let price = daily()
            .price_at(
                &Asset::new("BTC"),
                &Asset::new("JPY"),
                at("2026-08-25T08:33:00Z"),
            )
            .unwrap();
        assert_eq!(price, dec!(12350000));
    }

    #[test]
    fn a_daily_lookup_takes_the_nearer_days_close() {
        let btc = Asset::new("BTC");
        let jpy = Asset::new("JPY");

        // 20:00 on the 24th is nearer to the 25th's midnight close.
        assert_eq!(
            daily()
                .price_at(&btc, &jpy, at("2026-08-24T20:00:00Z"))
                .unwrap(),
            dec!(12350000)
        );
        // 04:00 is still nearer to the 24th's.
        assert_eq!(
            daily()
                .price_at(&btc, &jpy, at("2026-08-24T04:00:00Z"))
                .unwrap(),
            dec!(12000000)
        );
    }

    #[test]
    fn a_daily_table_still_refuses_a_price_from_days_away() {
        // The tolerance widens with the resolution; it does not disappear.
        assert!(daily()
            .price_at(
                &Asset::new("BTC"),
                &Asset::new("JPY"),
                at("2026-09-15T12:00:00Z")
            )
            .is_err());
    }

    #[test]
    fn a_minute_table_keeps_the_tighter_tolerance() {
        // Declaring the resolution must not loosen minute data, where a
        // half-hour-old price is already a different price.
        let mut table = PriceTable::new("minute-bars");
        let btc = Asset::new("BTC");
        let jpy = Asset::new("JPY");
        table.insert(&btc, &jpy, at("2026-08-25T00:00:00Z"), dec!(12000000));

        assert!(table
            .price_at(&btc, &jpy, at("2026-08-25T08:33:00Z"))
            .is_err());
    }

    #[test]
    fn minute_is_the_default_so_a_table_is_never_accidentally_loose() {
        assert_eq!(Resolution::default(), Resolution::Minute);
    }
}
