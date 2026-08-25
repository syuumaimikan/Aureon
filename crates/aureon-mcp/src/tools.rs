//! What an assistant is allowed to do.
//!
//! # Reading is free; writing is opt-in; trading is not offered
//!
//! Three tiers, and the boundaries are deliberate.
//!
//! **Read** tools answer questions — holdings, a year's figures, a price, what
//! a sale *would* do. They cannot change anything, so an assistant can use
//! them freely.
//!
//! **Write** tools change a transaction history, which changes what someone
//! owes. They are off unless `AUREON_MCP_ALLOW_WRITES` is set, because an
//! assistant that can silently rewrite a tax record is a different product
//! from one that can read it, and nobody should get the second by accident.
//!
//! **Trading** is not exposed at all — not read-only, not behind a flag.
//! There is no tool here that places an order, enables a bot, or moves money,
//! and that is a property of the tool list rather than a check inside one.
//! Aureon's order path requires a deliberate human action in a client that
//! shows the demo-mode banner; routing around that through a chat transcript
//! would defeat the point of having it.

use serde_json::{json, Value};

/// One callable tool.
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
    /// Whether it modifies stored data.
    pub writes: bool,
}

/// Every tool this build offers, before the write filter.
pub fn all() -> Vec<Tool> {
    vec![
        Tool {
            name: "crypto_portfolio",
            description:
                "Crypto holdings: quantity, book cost, market value and unrealised gain per \
                 asset. Book cost is a fact; market value is an estimate. Assets that could \
                 not be priced are listed separately and excluded from the total, so a total \
                 is never quietly partial.",
            schema: || json!({ "type": "object", "properties": {} }),
            writes: false,
        },
        Tool {
            name: "crypto_report",
            description:
                "A tax year's figures: realised gain, income, and the total that goes on a \
                 return, with breakdowns by asset and exchange and the position carried in \
                 from the previous year. Always states which cost-basis method produced it \
                 (総平均法 or 移動平均法) — the same trades give different figures under each, \
                 so a number without the method cannot be checked. These are computed \
                 figures, not tax advice.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "year": {
                            "type": "integer",
                            "description":
                                "Tax year. Omit for the most recent year with transactions.",
                        },
                        "language": {
                            "type": "string",
                            "enum": ["en", "ja"],
                            "description": "Language for the one-line summary.",
                        }
                    }
                })
            },
            writes: false,
        },
        Tool {
            name: "crypto_ledger",
            description:
                "Every tax year at once, computed in sequence — each year's closing position \
                 opens the next. Use this to compare years or to find which years have \
                 figures that could not be fully computed.",
            schema: || json!({ "type": "object", "properties": {} }),
            writes: false,
        },
        Tool {
            name: "crypto_transactions",
            description:
                "The stored crypto transaction history, newest first. Every figure elsewhere \
                 is derived from these rows.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "year": { "type": "integer", "description": "One tax year." },
                        "asset": { "type": "string", "description": "Ticker, e.g. BTC." },
                        "venue": { "type": "string", "description": "Exchange id, e.g. bitflyer." },
                        "limit": {
                            "type": "integer",
                            "description": "Rows to return. Default 50, maximum 500.",
                        }
                    }
                })
            },
            writes: false,
        },
        Tool {
            name: "crypto_simulate",
            description:
                "What selling would do to this year's figures, before doing it. Places no \
                 order and changes nothing — this is a calculation. Returns the proceeds, \
                 cost basis and realised gain, the year's total before and after, and the \
                 caveats that make the estimate less exact than it looks.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "asset": { "type": "string", "description": "Ticker to sell, e.g. BTC." },
                        "quantity": {
                            "type": "string",
                            "description":
                                "How much, as a decimal string. Omit both this and proceeds \
                                 to mean the whole position.",
                        },
                        "proceeds": {
                            "type": "string",
                            "description":
                                "Alternatively, how much fiat to raise, as a decimal string.",
                        }
                    },
                    "required": ["asset"]
                })
            },
            writes: false,
        },
        Tool {
            name: "crypto_gain_cap",
            description:
                "How much of an asset could be sold while keeping the year's taxable total \
                 under a cap. Returns nothing sellable when the cap is already exceeded, \
                 which is not the same as zero.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "asset": { "type": "string" },
                        "cap": {
                            "type": "string",
                            "description": "Maximum taxable total for the year, as a decimal string.",
                        }
                    },
                    "required": ["asset", "cap"]
                })
            },
            writes: false,
        },
        Tool {
            name: "market_forecast",
            description:
                "The AI's view of an instrument: direction probabilities, confidence, expected \
                 return, a prediction interval, and the reasoning behind it. Never a single \
                 predicted price — every forecast carries its uncertainty, because a point \
                 estimate invites treating a guess as a fact.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "symbol": { "type": "string", "description": "e.g. AAPL, 7203, BTCUSD." },
                        "asset_class": {
                            "type": "string",
                            "enum": ["stock", "crypto", "etf", "forex", "index", "commodity"],
                        },
                        "exchange": { "type": "string", "description": "e.g. NASDAQ, TSE." },
                        "timeframe": {
                            "type": "string",
                            "enum": ["m5", "m15", "h1", "h4", "d1", "w1"],
                        },
                        "language": { "type": "string", "enum": ["en", "ja"] }
                    },
                    "required": ["symbol"]
                })
            },
            writes: false,
        },
        Tool {
            name: "market_news",
            description:
                "Business headlines, filterable by region, symbol, event type and sentiment. \
                 Regions carry their own locale: Japanese market coverage barely exists in \
                 English, so asking for the JP region returns Japanese-language sources.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "regions": {
                            "type": "string",
                            "description": "Comma-separated: global,us,jp,eu,uk,cn,kr.",
                        },
                        "symbols": { "type": "string", "description": "Comma-separated tickers." },
                        "query": { "type": "string", "description": "Free-text search." },
                        "limit": { "type": "integer" }
                    }
                })
            },
            writes: false,
        },
        // ------------------------------------------------------------ writes
        Tool {
            name: "crypto_import",
            description:
                "Read an exchange CSV export into the transaction history. Set dry_run true \
                 to see what a file contains — and which time zone its timestamps were read \
                 in — without storing anything. Prefer a dry run first: a JST export read as \
                 UTC moves a year-end trade into the wrong tax year, and that is invisible \
                 once committed. Re-importing the same file does not duplicate rows.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "csv": { "type": "string", "description": "The file's contents." },
                        "format": {
                            "type": "string",
                            "description":
                                "Venue id, e.g. bitflyer. Detected from the header when omitted.",
                        },
                        "label": {
                            "type": "string",
                            "description": "Names this account, e.g. 'Binance (main)'.",
                        },
                        "dry_run": { "type": "boolean", "description": "Default false." }
                    },
                    "required": ["csv"]
                })
            },
            writes: true,
        },
        Tool {
            name: "crypto_add_transaction",
            description:
                "Add or correct one transaction by hand. Marked as a hand edit, which stops a \
                 later import overwriting it. Changes what the year's figures come to, so \
                 confirm the details with the user before calling this.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "timestamp": {
                            "type": "string",
                            "description": "RFC 3339, e.g. 2026-03-01T09:00:00Z.",
                        },
                        "kind": {
                            "type": "string",
                            "enum": [
                                "buy", "sell", "trade", "deposit", "withdrawal", "staking",
                                "lending", "airdrop", "mining", "bonus", "fee", "gas_fee",
                                "nft_buy", "nft_sell", "gift", "lost"
                            ],
                        },
                        "base_asset": { "type": "string" },
                        "base_amount": {
                            "type": "string",
                            "description": "Always positive; direction comes from the kind.",
                        },
                        "quote_asset": { "type": "string" },
                        "quote_amount": { "type": "string" },
                        "fee_asset": { "type": "string" },
                        "fee_amount": { "type": "string" },
                        "venue": { "type": "string" },
                        "comment": { "type": "string" }
                    },
                    "required": ["timestamp", "kind", "base_asset", "base_amount"]
                })
            },
            writes: true,
        },
        Tool {
            name: "crypto_delete_transaction",
            description:
                "Remove one transaction by id. Changes the year's figures. Not reversible \
                 from here — the row would have to be re-imported or re-entered.",
            schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "id": {
                            "type": "string",
                            "description": "Transaction id, from crypto_transactions.",
                        }
                    },
                    "required": ["id"]
                })
            },
            writes: true,
        },
    ]
}

/// The tools this process will actually serve.
///
/// Filtered rather than gated at call time, so an assistant is never told
/// about a tool it would be refused for using — a listed-then-refused tool
/// reads as a fault rather than a policy.
pub fn available(allow_writes: bool) -> Vec<Tool> {
    all()
        .into_iter()
        .filter(|tool| allow_writes || !tool.writes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_here_places_an_order() {
        // The whole safety posture in one assertion. Aureon's order path
        // requires a deliberate action in a client that shows the demo-mode
        // banner; routing around it through a chat transcript would defeat
        // the point of having it.
        let forbidden = [
            "order",
            "trade_execute",
            "buy",
            "sell",
            "execute",
            "place",
            "withdraw",
            "transfer",
            "broker",
            "live",
        ];
        for tool in all() {
            for word in forbidden {
                assert!(
                    !tool.name.contains(word),
                    "`{}` looks like it could move money",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn writes_are_off_by_default() {
        let read_only = available(false);
        assert!(read_only.iter().all(|tool| !tool.writes));
        assert!(
            read_only.len() < all().len(),
            "the filter should actually remove something"
        );
    }

    #[test]
    fn enabling_writes_offers_every_tool() {
        assert_eq!(available(true).len(), all().len());
    }

    #[test]
    fn simulation_is_a_read_because_it_places_nothing() {
        // It runs the engine over a hypothetical trade and stores none of it.
        let simulate = all()
            .into_iter()
            .find(|tool| tool.name == "crypto_simulate")
            .expect("crypto_simulate should exist");
        assert!(!simulate.writes);
        assert!(simulate.description.contains("Places no order"));
    }

    #[test]
    fn every_tool_has_a_unique_name() {
        let names: std::collections::HashSet<_> = all().iter().map(|tool| tool.name).collect();
        assert_eq!(names.len(), all().len());
    }

    #[test]
    fn every_schema_is_an_object_with_properties() {
        // An assistant cannot call a tool whose schema it cannot read.
        for tool in all() {
            let schema = (tool.schema)();
            assert_eq!(schema["type"], "object", "{}", tool.name);
            assert!(schema.get("properties").is_some(), "{}", tool.name);
        }
    }

    #[test]
    fn every_required_field_is_declared_in_properties() {
        // A required field the schema does not describe is one an assistant
        // will omit and then be refused for omitting.
        for tool in all() {
            let schema = (tool.schema)();
            let properties = schema["properties"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            for required in schema["required"].as_array().unwrap_or(&vec![]) {
                let name = required.as_str().unwrap_or("");
                assert!(
                    properties.contains_key(name),
                    "{} requires `{name}` but does not describe it",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn a_write_tool_says_that_it_changes_the_figures() {
        // So an assistant has the context to confirm before calling it.
        for tool in all().iter().filter(|tool| tool.writes) {
            let description = tool.description.to_lowercase();
            assert!(
                description.contains("changes")
                    || description.contains("stores")
                    || description.contains("history"),
                "`{}` does not say it modifies anything",
                tool.name
            );
        }
    }

    #[test]
    fn the_forecast_tool_says_it_never_gives_a_single_price() {
        // The platform's central rule, stated where an assistant will read it.
        let forecast = all()
            .into_iter()
            .find(|tool| tool.name == "market_forecast")
            .expect("market_forecast should exist");
        assert!(forecast
            .description
            .contains("Never a single predicted price"));
    }

    #[test]
    fn the_report_tool_says_it_is_not_tax_advice() {
        let report = all()
            .into_iter()
            .find(|tool| tool.name == "crypto_report")
            .expect("crypto_report should exist");
        assert!(report.description.contains("not tax advice"));
    }
}
