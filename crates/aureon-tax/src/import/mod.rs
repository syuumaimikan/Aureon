//! Reading an exchange export into transactions.
//!
//! One parser, driven by a [`CsvFormat`] describing the venue. See
//! [`format`] for why that is data rather than code.
//!
//! # Nothing is guessed
//!
//! A row that cannot be understood is reported, not approximated. A tax report
//! built from approximations is worse than one that is missing rows, because
//! the missing rows are visible and the approximations are not. So the result
//! of an import is [`ImportReport`]: what was read, what was skipped, and
//! exactly why — in a form a review screen can list.

pub mod format;

use std::collections::HashMap;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::{TaxError, TaxResult};
use crate::transaction::{Asset, Transaction, TxKind, Venue};

pub use format::{built_in, find, generic, Column, CsvFormat};

/// A row that could not be read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkippedRow {
    /// 1-based, counting the header, so it matches what a spreadsheet shows.
    pub line: usize,
    pub reason: String,
    /// The row as it appeared, so the user can see what needs fixing.
    pub raw: String,
}

/// The outcome of reading a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub format_id: String,
    pub transactions: Vec<Transaction>,
    /// Rows that could not be read. Never silently dropped.
    pub skipped: Vec<SkippedRow>,
    /// Transaction types this venue produced that this build does not know.
    ///
    /// Listed separately from `skipped` because they are one fixable thing —
    /// a mapping to add — rather than a hundred separate problems.
    pub unknown_kinds: Vec<String>,
}

impl ImportReport {
    /// Whether every row was read.
    pub fn is_complete(&self) -> bool {
        self.skipped.is_empty() && self.unknown_kinds.is_empty()
    }

    /// Rows read, for a summary line.
    pub fn imported(&self) -> usize {
        self.transactions.len()
    }
}

/// Read a CSV in a known format.
///
/// `label` names the account or sub-account, so two Binance accounts do not
/// merge into one venue.
pub fn read_csv(text: &str, format: &CsvFormat, label: Option<&str>) -> TaxResult<ImportReport> {
    let mut reader = csv::ReaderBuilder::new()
        // Exports are inconsistent about trailing empty columns, and a strict
        // reader rejects the whole file over one short row.
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());

    let headers = reader
        .headers()
        .map_err(|error| TaxError::Import(format!("could not read the header row: {error}")))?
        .clone();

    let index = HeaderIndex::build(&headers, format)?;

    let mut venue = Venue::exchange(&format.id);
    venue.label = label.unwrap_or(&format.label).to_string();

    let mut transactions: Vec<Transaction> = Vec::new();
    let mut skipped = Vec::new();
    let mut unknown_kinds: Vec<String> = Vec::new();

    for (offset, record) in reader.records().enumerate() {
        // +2: one for the header, one because spreadsheets count from 1.
        let line = offset + 2;

        let record = match record {
            Ok(record) => record,
            Err(error) => {
                skipped.push(SkippedRow {
                    line,
                    reason: format!("malformed row: {error}"),
                    raw: String::new(),
                });
                continue;
            }
        };

        let raw = record.iter().collect::<Vec<_>>().join(",");

        match read_row(&record, &index, format, &venue) {
            Ok(Some(transaction)) => transactions.push(transaction),
            // A blank row, or one this format says to ignore.
            Ok(None) => {}
            Err(RowError::UnknownKind(label)) => {
                if !unknown_kinds.iter().any(|seen| seen == &label) {
                    unknown_kinds.push(label.clone());
                }
                skipped.push(SkippedRow {
                    line,
                    reason: format!("'{label}' is not a transaction type this build knows"),
                    raw,
                });
            }
            Err(RowError::Other(reason)) => {
                skipped.push(SkippedRow { line, reason, raw });
            }
        }
    }

    if format.ledger_style {
        transactions = pair_ledger_rows(transactions);
    }

    Ok(ImportReport {
        format_id: format.id.clone(),
        transactions,
        skipped,
        unknown_kinds,
    })
}

/// Rejoin the two halves of a trade in a ledger-style export.
///
/// Binance writes buying ETH with USDT as `+10 ETH` and `-30000 USDT` sharing
/// a timestamp. Neither row can be valued alone — `+10 ETH` says nothing about
/// what was paid — so a pair at one timestamp becomes a single trade carrying
/// both sides.
///
/// Only an unambiguous pair is joined: exactly one acquisition and exactly one
/// disposal in the same second. Three rows at one timestamp could be a
/// three-way route or two unrelated fills, and guessing between them would
/// invent a trade that did not happen. Those are left as they are, valued
/// individually at market, and marked so a review screen can show them.
fn pair_ledger_rows(transactions: Vec<Transaction>) -> Vec<Transaction> {
    use std::collections::BTreeMap as Map;

    let mut groups: Map<i64, Vec<Transaction>> = Map::new();
    for transaction in transactions {
        groups
            .entry(transaction.timestamp.timestamp())
            .or_default()
            .push(transaction);
    }

    let mut paired = Vec::new();

    for (_, group) in groups {
        let (out_going, incoming): (Vec<Transaction>, Vec<Transaction>) =
            group.into_iter().partition(|item| item.kind.is_disposal());

        // Anything that is neither — a deposit, a reward — passes through.
        let (movements, incoming): (Vec<Transaction>, Vec<Transaction>) = incoming
            .into_iter()
            .partition(|item| !matches!(item.kind, TxKind::Buy));
        paired.extend(movements);

        if out_going.len() == 1 && incoming.len() == 1 {
            let disposal = &out_going[0];
            let acquisition = &incoming[0];

            // Two rows for the same asset are not a trade; they are two fills.
            if disposal.base_asset != acquisition.base_asset {
                let mut trade = Transaction::new(
                    acquisition.timestamp,
                    TxKind::Trade,
                    acquisition.base_asset.clone(),
                    acquisition.base_amount,
                    acquisition.venue.clone(),
                )
                .with_quote(disposal.base_asset.as_str(), disposal.base_amount);

                // Whichever side carried the fee keeps it.
                if let (Some(asset), Some(amount)) =
                    (&acquisition.fee_asset, acquisition.fee_amount)
                {
                    trade = trade.with_fee(asset.as_str(), amount);
                } else if let (Some(asset), Some(amount)) =
                    (&disposal.fee_asset, disposal.fee_amount)
                {
                    trade = trade.with_fee(asset.as_str(), amount);
                }

                paired.push(trade);
                continue;
            }
        }

        // Unpaired: valued at market individually, and said so.
        for mut transaction in out_going.into_iter().chain(incoming) {
            transaction.warnings.push(
                "this ledger row had no matching counterparty, so it is valued at the \
                 market price of the asset rather than what was actually paid"
                    .to_string(),
            );
            paired.push(transaction);
        }
    }

    paired.sort_by(|left, right| {
        left.timestamp
            .cmp(&right.timestamp)
            .then_with(|| left.id.cmp(&right.id))
    });
    paired
}

/// Read a CSV, working out the format from its header row.
///
/// Used when a user uploads a file without saying where it came from. Returns
/// the format alongside the report so the UI can confirm the guess rather than
/// applying it silently — a misidentified venue means a misidentified time
/// zone, which is the expensive kind of wrong.
pub fn detect_and_read(text: &str, label: Option<&str>) -> TaxResult<(CsvFormat, ImportReport)> {
    let mut best: Option<(usize, CsvFormat)> = None;

    for format in built_in() {
        // The generic format matches many headers loosely, so it only wins if
        // nothing else does.
        if format.id == "generic" {
            continue;
        }
        let score = header_score(text, &format);
        if score > 0 && best.as_ref().map(|(top, _)| score > *top).unwrap_or(true) {
            best = Some((score, format));
        }
    }

    let format = best.map(|(_, format)| format).unwrap_or_else(generic);
    let report = read_csv(text, &format, label)?;
    Ok((format, report))
}

/// How many of a format's required columns this file's header contains.
fn header_score(text: &str, format: &CsvFormat) -> usize {
    let Some(header) = text.lines().next() else {
        return 0;
    };
    let cells: Vec<String> = header
        .split(',')
        .map(|cell| cell.trim().trim_matches('"').to_lowercase())
        .collect();

    let required = [
        &format.timestamp,
        &format.kind,
        &format.base_asset,
        &format.base_amount,
    ];

    let mut score = 0;
    for column in required {
        if column
            .names
            .iter()
            .any(|name| cells.iter().any(|cell| cell == &name.to_lowercase()))
        {
            score += 1;
        }
    }

    // All four or nothing: a partial match is more likely a coincidence than a
    // format, and picking the wrong venue picks the wrong time zone.
    if score == required.len() {
        score
    } else {
        0
    }
}

enum RowError {
    UnknownKind(String),
    Other(String),
}

/// Where each field lives in this file's header.
struct HeaderIndex {
    timestamp: usize,
    kind: usize,
    base_asset: usize,
    base_amount: usize,
    quote_asset: Option<usize>,
    quote_amount: Option<usize>,
    fee_asset: Option<usize>,
    fee_amount: Option<usize>,
}

impl HeaderIndex {
    fn build(headers: &csv::StringRecord, format: &CsvFormat) -> TaxResult<Self> {
        let lookup: HashMap<String, usize> = headers
            .iter()
            .enumerate()
            .map(|(position, name)| (name.trim().trim_matches('"').to_lowercase(), position))
            .collect();

        let find_one = |column: &Column| -> Option<usize> {
            column
                .names
                .iter()
                .find_map(|name| lookup.get(&name.to_lowercase()).copied())
        };

        let required = |column: &Column, what: &str| -> TaxResult<usize> {
            find_one(column).ok_or_else(|| {
                TaxError::Import(format!(
                    "this file has no {what} column — expected one of: {}. Found: {}",
                    column.names.join(", "),
                    headers.iter().collect::<Vec<_>>().join(", ")
                ))
            })
        };

        Ok(Self {
            timestamp: required(&format.timestamp, "date")?,
            kind: required(&format.kind, "transaction type")?,
            base_asset: required(&format.base_asset, "asset")?,
            base_amount: required(&format.base_amount, "amount")?,
            quote_asset: find_one(&format.quote_asset),
            quote_amount: find_one(&format.quote_amount),
            fee_asset: find_one(&format.fee_asset),
            fee_amount: find_one(&format.fee_amount),
        })
    }
}

fn cell(record: &csv::StringRecord, at: Option<usize>) -> Option<&str> {
    at.and_then(|position| record.get(position))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Parse a number, tolerating the decorations exports carry.
///
/// Thousands separators, currency symbols and parenthesised negatives all
/// appear in real files. Rejecting them would make a valid export unreadable;
/// mis-reading one would change an amount.
fn parse_decimal(raw: &str) -> Option<Decimal> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Accounting style: (1,234) means -1234.
    let (negative, body) = match trimmed
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        Some(inner) => (true, inner),
        None => (false, trimmed),
    };

    let cleaned: String = body
        .chars()
        .filter(|character| {
            character.is_ascii_digit()
                || *character == '.'
                || *character == '-'
                || *character == '+'
        })
        .collect();

    if cleaned.is_empty() || cleaned == "-" || cleaned == "+" {
        return None;
    }

    let value = Decimal::from_str(&cleaned).ok()?;
    Some(if negative { -value } else { value })
}

fn read_row(
    record: &csv::StringRecord,
    index: &HeaderIndex,
    format: &CsvFormat,
    venue: &Venue,
) -> Result<Option<Transaction>, RowError> {
    // A wholly blank row is padding, not an error.
    if record.iter().all(|cell| cell.trim().is_empty()) {
        return Ok(None);
    }

    let raw_timestamp = record.get(index.timestamp).unwrap_or_default();
    let timestamp = format
        .parse_timestamp(raw_timestamp)
        .map_err(|error| RowError::Other(error.to_string()))?;

    let raw_kind = record.get(index.kind).unwrap_or_default();
    let mut kind = format
        .parse_kind(raw_kind)
        .ok_or_else(|| RowError::UnknownKind(raw_kind.to_string()))?;

    let asset = record
        .get(index.base_asset)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| RowError::Other("this row names no asset".to_string()))?;

    let raw_amount = record.get(index.base_amount).unwrap_or_default();
    let mut amount = parse_decimal(raw_amount)
        .ok_or_else(|| RowError::Other(format!("could not read '{raw_amount}' as an amount")))?;

    // A signed export uses one column for both directions. A negative amount
    // means the asset left, so a "buy" row with a negative amount is a sell.
    if format.signed_amounts && amount.is_sign_negative() {
        kind = match kind {
            TxKind::Buy => TxKind::Sell,
            TxKind::Deposit => TxKind::Withdrawal,
            other => other,
        };
        amount = -amount;
    }

    if amount.is_zero() {
        // A zero-amount row moves nothing. Keeping it would put an empty
        // disposal in the report for every dust entry an exchange emits.
        return Ok(None);
    }

    let mut transaction = Transaction::new(timestamp, kind, asset, amount, venue.clone());

    if let (Some(quote_asset), Some(raw)) = (
        cell(record, index.quote_asset),
        cell(record, index.quote_amount),
    ) {
        if let Some(value) = parse_decimal(raw) {
            transaction = transaction.with_quote(quote_asset, value.abs());
        }
    }

    if let Some(raw) = cell(record, index.fee_amount) {
        if let Some(value) = parse_decimal(raw) {
            if !value.is_zero() {
                // A fee column with no currency column is charged in the asset
                // being traded, which is the near-universal convention.
                let fee_asset = cell(record, index.fee_asset).unwrap_or(asset);
                transaction = transaction.with_fee(fee_asset, value.abs());
            }
        }
    }

    // A trade-style row needs both sides. Without them it cannot be valued,
    // and the engine would treat it as a gift — so it is flagged here, where
    // the row number is still known.
    //
    // A ledger row legitimately has one side: `+10 ETH` is half of a trade
    // whose other half is its own row. Those are paired up after reading.
    if !format.ledger_style
        && matches!(transaction.kind, TxKind::Buy | TxKind::Sell | TxKind::Trade)
        && transaction.quote_asset.is_none()
    {
        return Err(RowError::Other(format!(
            "a {} needs the amount paid or received, and this row has none",
            transaction.kind.as_str()
        )));
    }

    Ok(Some(transaction))
}

/// Merge imports from several files, dropping anything already present.
///
/// Re-importing a file after adding new rows to it is normal, and every
/// transaction's id is derived from its content, so the duplicates fall out
/// here rather than doubling the year's gain.
pub fn merge(existing: &[Transaction], incoming: Vec<Transaction>) -> Vec<Transaction> {
    let mut seen: std::collections::HashSet<String> =
        existing.iter().map(|item| item.id.clone()).collect();

    let mut merged: Vec<Transaction> = existing.to_vec();
    for transaction in incoming {
        // Inserts and reports novelty in one step, so a file containing the
        // same row twice is also deduplicated against itself.
        if seen.insert(transaction.id.clone()) {
            merged.push(transaction);
        }
    }
    merged.sort_by(|left, right| {
        left.timestamp
            .cmp(&right.timestamp)
            .then_with(|| left.id.cmp(&right.id))
    });
    merged
}

/// The assets an import mentions, for checking price coverage before running
/// a calculation that would otherwise fail row by row.
pub fn assets_used(transactions: &[Transaction]) -> Vec<Asset> {
    let mut assets: Vec<Asset> = Vec::new();
    for transaction in transactions {
        for candidate in [
            Some(&transaction.base_asset),
            transaction.quote_asset.as_ref(),
            transaction.fee_asset.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if !assets.contains(candidate) {
                assets.push(candidate.clone());
            }
        }
    }
    assets.sort();
    assets
}
