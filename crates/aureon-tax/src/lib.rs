//! Crypto cost basis, realised gains, and the numbers a tax return needs.
//!
//! Separate from the trading engine on purpose. Trading cares about what a
//! price will do next; this cares about what it did, to the yen, at a moment
//! that has already passed. They share almost nothing — different precision
//! requirements, different failure modes, different definition of "correct" —
//! and mixing them would let a rounding choice made for a chart change a
//! number on someone's tax return.
//!
//! ```
//! use aureon_tax::{Asset, Engine, Method, PriceTable, Transaction, TxKind, Venue};
//! use rust_decimal_macros::dec;
//!
//! # fn at(text: &str) -> chrono::DateTime<chrono::Utc> {
//! #     chrono::DateTime::parse_from_rfc3339(text).unwrap().into()
//! # }
//! let jpy = Asset::new("JPY");
//! let prices = PriceTable::new("example");
//!
//! let bought = Transaction::new(
//!     at("2026-02-01T00:00:00Z"), TxKind::Buy, "BTC", dec!(1), Venue::exchange("bitflyer"),
//! ).with_quote("JPY", dec!(9000000));
//!
//! let sold = Transaction::new(
//!     at("2026-06-01T00:00:00Z"), TxKind::Sell, "BTC", dec!(0.5), Venue::exchange("bitflyer"),
//! ).with_quote("JPY", dec!(5500000));
//!
//! let engine = Engine::new(Method::TotalAverage, jpy, &prices);
//! let result = engine.run(&[bought, sold], &Default::default()).unwrap();
//!
//! // Half a coin that cost 4,500,000 sold for 5,500,000.
//! assert_eq!(result.total_gain(), dec!(1000000));
//! ```
//!
//! # What this will not do
//!
//! It computes figures; it does not give tax advice, and it does not know a
//! user's other income, deductions, or which elections they have filed. The
//! method is an input because it is a decision the user made with their tax
//! office, not one this code is entitled to make for them.

pub mod chain;
pub mod cost_basis;
pub mod error;
pub mod import;
pub mod ledger;
pub mod portfolio;
pub mod price;
pub mod report;
pub mod simulate;
pub mod store;
pub mod transaction;

pub use chain::{ChainError, ChainScanner, ScanOutcome};
pub use cost_basis::{
    to_filing_precision, Calculation, Engine, Holding, IncomeEvent, Method, RealizedGain,
};
pub use error::{TaxError, TaxResult};
pub use import::{read_csv, CsvFormat, ImportReport, SkippedRow};
pub use ledger::{Ledger, LedgerResult, LedgerSettings, YearResult};
pub use portfolio::{value_at, Portfolio, Position};
pub use price::{
    LayeredPrices, ManualPrices, PriceSource, PriceTable, RecordedPrice, Resolution,
    MAX_DAILY_PRICE_GAP, MAX_PRICE_GAP,
};
pub use report::{
    annual, income_csv, realized_csv, years_covered, AnnualReport, AssetSummary, IncomeSummary,
    TaxYear, VenueSummary,
};
pub use simulate::{quantity_within_gain_cap, simulate, ProposedTrade, Simulation};
pub use store::{InMemoryTaxStore, ManualPrice, TaxStore, TransactionQuery, WatchedWallet};
pub use transaction::{Asset, Transaction, TxKind, Venue, VenueKind};
