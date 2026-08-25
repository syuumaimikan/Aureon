//! Working out what a disposal cost you.
//!
//! Japan's National Tax Agency permits two methods for crypto, and which one
//! you use is a filed election rather than a preference:
//!
//! * **総平均法** (total average) — the default. One average cost per asset per
//!   year: every acquisition in the year is pooled, and every disposal in that
//!   year uses the same figure. It cannot be computed until the year is
//!   complete, which is why a mid-year figure from this method is always
//!   provisional.
//! * **移動平均法** (moving average) — elected by filing. The average is
//!   recomputed on each acquisition, and a disposal uses whatever the average
//!   is at that moment.
//!
//! The two give different answers for the same trades. That is expected, not a
//! bug, and the reason [`Calculation`] always reports which one it used.
//!
//! # Carrying over
//!
//! Both methods carry the closing position of one year into the next as an
//! opening quantity and cost. A year computed without its opening balance
//! reports a gain that is wrong by the whole unrealised gain of everything
//! held at the start — which is the single largest error this module exists to
//! avoid.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::{TaxError, TaxResult};
use crate::price::PriceSource;
use crate::transaction::{Asset, Transaction, TxKind};

/// Which method the books are kept on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// 総平均法. The NTA's default when no election has been filed.
    #[default]
    TotalAverage,
    /// 移動平均法. Requires an election.
    MovingAverage,
}

impl Method {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::TotalAverage => "total_average",
            Self::MovingAverage => "moving_average",
        }
    }

    /// The Japanese name, which is what appears on the filing.
    pub fn japanese_name(&self) -> &'static str {
        match self {
            Self::TotalAverage => "総平均法",
            Self::MovingAverage => "移動平均法",
        }
    }
}

/// What is held in one asset, and what it cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Holding {
    pub asset: Asset,
    /// Units held.
    pub quantity: Decimal,
    /// Total book cost of those units, in the base fiat.
    pub cost: Decimal,
}

impl Holding {
    pub fn new(asset: Asset) -> Self {
        Self {
            asset,
            quantity: Decimal::ZERO,
            cost: Decimal::ZERO,
        }
    }

    /// Book cost per unit, or zero when nothing is held.
    pub fn average_cost(&self) -> Decimal {
        if self.quantity.is_zero() {
            Decimal::ZERO
        } else {
            self.cost / self.quantity
        }
    }
}

/// One realised gain or loss.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealizedGain {
    pub transaction_id: String,
    pub timestamp: DateTime<Utc>,
    pub asset: Asset,
    /// Units disposed of.
    pub quantity: Decimal,
    /// What was received, in base fiat, net of fees.
    pub proceeds: Decimal,
    /// The book cost of those units.
    pub cost: Decimal,
    /// `proceeds - cost`. Negative is a loss.
    pub gain: Decimal,
    /// The unit cost used, so a figure can be traced back to a method.
    pub unit_cost: Decimal,
    pub kind: TxKind,
    pub venue: String,
}

/// Income recognised on receipt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncomeEvent {
    pub transaction_id: String,
    pub timestamp: DateTime<Utc>,
    pub asset: Asset,
    pub quantity: Decimal,
    /// Value in base fiat when received. Also becomes the cost basis, so it is
    /// not taxed a second time on disposal.
    pub value: Decimal,
    pub kind: TxKind,
}

/// The result of running a set of transactions through the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calculation {
    pub method: Method,
    pub base_currency: Asset,
    /// The tax year, when the run was scoped to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    pub realized: Vec<RealizedGain>,
    pub income: Vec<IncomeEvent>,
    /// Closing position per asset, ready to open the next year.
    pub holdings: BTreeMap<String, Holding>,
    /// Things that could not be valued and were excluded, named so a user can
    /// fix them rather than wonder why a total looks wrong.
    pub unresolved: Vec<String>,
}

impl Calculation {
    /// Total realised gain, net of losses.
    pub fn total_gain(&self) -> Decimal {
        self.realized.iter().map(|entry| entry.gain).sum()
    }

    /// Total income recognised.
    pub fn total_income(&self) -> Decimal {
        self.income.iter().map(|entry| entry.value).sum()
    }

    /// What Japan calls 雑所得: realised gains plus income.
    pub fn taxable_total(&self) -> Decimal {
        self.total_gain() + self.total_income()
    }

    /// Realised gain per asset.
    pub fn gain_by_asset(&self) -> BTreeMap<String, Decimal> {
        let mut totals: BTreeMap<String, Decimal> = BTreeMap::new();
        for entry in &self.realized {
            *totals
                .entry(entry.asset.as_str().to_string())
                .or_insert(Decimal::ZERO) += entry.gain;
        }
        totals
    }

    /// Realised gain per venue, for a per-exchange breakdown.
    pub fn gain_by_venue(&self) -> BTreeMap<String, Decimal> {
        let mut totals: BTreeMap<String, Decimal> = BTreeMap::new();
        for entry in &self.realized {
            *totals.entry(entry.venue.clone()).or_insert(Decimal::ZERO) += entry.gain;
        }
        totals
    }
}

/// Runs transactions through a cost-basis method.
pub struct Engine<'a> {
    method: Method,
    base: Asset,
    prices: &'a dyn PriceSource,
}

impl<'a> Engine<'a> {
    pub fn new(method: Method, base: Asset, prices: &'a dyn PriceSource) -> Self {
        Self {
            method,
            base,
            prices,
        }
    }

    /// Run every transaction, in time order.
    ///
    /// `opening` is the closing position of the previous year. Omitting it
    /// when there is one overstates the gain by the entire unrealised gain of
    /// everything held at the start of the period.
    pub fn run(
        &self,
        transactions: &[Transaction],
        opening: &BTreeMap<String, Holding>,
    ) -> TaxResult<Calculation> {
        let mut ordered: Vec<&Transaction> = transactions.iter().collect();
        // Timestamp, then acquisitions before disposals, then id.
        //
        // The middle key is not a tiebreak for tidiness. Exchanges timestamp
        // to the second, so a staking reward credited and immediately sold
        // shares a second with its own sale -- and processing the sale first
        // would dispose of something not yet acquired, giving it a zero cost
        // basis and reporting the entire proceeds as gain.
        //
        // The id last keeps the order stable across runs, so a moving-average
        // figure computed twice from identical data agrees with itself.
        ordered.sort_by(|left, right| {
            left.timestamp
                .cmp(&right.timestamp)
                .then_with(|| left.kind.is_disposal().cmp(&right.kind.is_disposal()))
                .then_with(|| left.id.cmp(&right.id))
        });

        let mut holdings: BTreeMap<String, Holding> = opening.clone();
        let mut realized = Vec::new();
        let mut income = Vec::new();
        let mut unresolved = Vec::new();

        // 総平均法 needs the year's whole acquisition pool before any disposal
        // can be priced, so it is computed up front from all acquisitions.
        let pooled = if self.method == Method::TotalAverage {
            Some(self.pool_acquisitions(&ordered, opening, &mut unresolved))
        } else {
            None
        };

        for transaction in ordered {
            if let Err(error) = self.apply(
                transaction,
                &mut holdings,
                &mut realized,
                &mut income,
                &pooled,
            ) {
                // One unpriceable transaction must not abandon the report. It
                // is named and skipped, so the rest of the year still totals.
                unresolved.push(format!(
                    "{} {} {} at {}: {error}",
                    transaction.kind.as_str(),
                    transaction.base_amount,
                    transaction.base_asset,
                    transaction.timestamp.format("%Y-%m-%d %H:%M")
                ));
            }
        }

        let year = transactions.first().map(|first| first.timestamp.year());

        Ok(Calculation {
            method: self.method,
            base_currency: self.base.clone(),
            year,
            realized,
            income,
            holdings,
            unresolved,
        })
    }

    /// Average cost per asset over every acquisition in the period, including
    /// the opening position. This is 総平均法's single figure.
    fn pool_acquisitions(
        &self,
        transactions: &[&Transaction],
        opening: &BTreeMap<String, Holding>,
        unresolved: &mut Vec<String>,
    ) -> BTreeMap<String, Decimal> {
        let mut totals: BTreeMap<String, (Decimal, Decimal)> = BTreeMap::new();

        // The opening position is part of the pool, not separate from it.
        for (ticker, holding) in opening {
            let entry = totals
                .entry(ticker.clone())
                .or_insert((Decimal::ZERO, Decimal::ZERO));
            entry.0 += holding.quantity;
            entry.1 += holding.cost;
        }

        for transaction in transactions {
            let (asset, quantity, cost) = match self.acquisition_of(transaction) {
                Ok(Some(parts)) => parts,
                Ok(None) => continue,
                Err(error) => {
                    unresolved.push(format!(
                        "could not value the acquisition of {} {}: {error}",
                        transaction.base_amount, transaction.base_asset
                    ));
                    continue;
                }
            };

            let entry = totals
                .entry(asset.as_str().to_string())
                .or_insert((Decimal::ZERO, Decimal::ZERO));
            entry.0 += quantity;
            entry.1 += cost;
        }

        totals
            .into_iter()
            .map(|(ticker, (quantity, cost))| {
                let average = if quantity.is_zero() {
                    Decimal::ZERO
                } else {
                    cost / quantity
                };
                (ticker, average)
            })
            .collect()
    }

    /// What this transaction acquires, if anything: `(asset, quantity, cost)`.
    fn acquisition_of(
        &self,
        transaction: &Transaction,
    ) -> TaxResult<Option<(Asset, Decimal, Decimal)>> {
        // A movement changes where an asset sits, not what it cost.
        if transaction.kind.is_movement() {
            return Ok(None);
        }

        match transaction.kind {
            TxKind::Buy | TxKind::NftSell => {
                let cost = self.value_of_transaction(transaction)?;
                Ok(Some((
                    transaction.base_asset.clone(),
                    transaction.base_amount,
                    cost,
                )))
            }
            TxKind::Trade => {
                // The incoming asset is acquired at the value of what was
                // given up, which is the same figure as the disposal proceeds.
                // Using the incoming asset's own quoted price instead would
                // let a thin market's spread invent a gain out of nothing.
                let quote = transaction
                    .quote_asset
                    .as_ref()
                    .ok_or_else(|| TaxError::Incomplete("a trade needs both sides".to_string()))?;
                let quote_amount = transaction.quote_amount.unwrap_or(Decimal::ZERO);
                let value = self.value_in_base(quote, quote_amount, transaction.timestamp)?;
                Ok(Some((
                    transaction.base_asset.clone(),
                    transaction.base_amount,
                    value,
                )))
            }
            kind if kind.is_income() => {
                // Income is acquired at its value on receipt, and that value
                // becomes the basis so it is not taxed twice.
                let value = self.value_in_base(
                    &transaction.base_asset,
                    transaction.base_amount,
                    transaction.timestamp,
                )?;
                Ok(Some((
                    transaction.base_asset.clone(),
                    transaction.base_amount,
                    value,
                )))
            }
            _ => Ok(None),
        }
    }

    fn apply(
        &self,
        transaction: &Transaction,
        holdings: &mut BTreeMap<String, Holding>,
        realized: &mut Vec<RealizedGain>,
        income: &mut Vec<IncomeEvent>,
        pooled: &Option<BTreeMap<String, Decimal>>,
    ) -> TaxResult<()> {
        // Movements are recorded but change nothing: the cost basis travels
        // with the coin.
        if transaction.kind.is_movement() {
            return Ok(());
        }

        if transaction.kind.is_income() {
            let value = self.value_in_base(
                &transaction.base_asset,
                transaction.base_amount,
                transaction.timestamp,
            )?;
            income.push(IncomeEvent {
                transaction_id: transaction.id.clone(),
                timestamp: transaction.timestamp,
                asset: transaction.base_asset.clone(),
                quantity: transaction.base_amount,
                value,
                kind: transaction.kind,
            });
            self.credit(
                holdings,
                &transaction.base_asset,
                transaction.base_amount,
                value,
            );
            return Ok(());
        }

        match transaction.kind {
            TxKind::Buy => {
                let cost = self.value_of_transaction(transaction)?;
                self.credit(
                    holdings,
                    &transaction.base_asset,
                    transaction.base_amount,
                    cost,
                );
            }

            TxKind::Sell => {
                let proceeds = self.value_of_transaction(transaction)?;
                let fee = self.fee_in_base(transaction)?;
                self.debit(
                    holdings,
                    transaction,
                    &transaction.base_asset,
                    transaction.base_amount,
                    proceeds - fee,
                    realized,
                    pooled,
                )?;
            }

            TxKind::Trade => {
                // A swap is two things at once: a disposal of what was given
                // up, and an acquisition of what came back at the same value.
                let quote = transaction
                    .quote_asset
                    .as_ref()
                    .ok_or_else(|| TaxError::Incomplete("a trade needs both sides".to_string()))?;
                let quote_amount = transaction.quote_amount.unwrap_or(Decimal::ZERO);
                let value = self.value_in_base(quote, quote_amount, transaction.timestamp)?;
                let fee = self.fee_in_base(transaction)?;

                self.debit(
                    holdings,
                    transaction,
                    quote,
                    quote_amount,
                    value - fee,
                    realized,
                    pooled,
                )?;
                self.credit(
                    holdings,
                    &transaction.base_asset,
                    transaction.base_amount,
                    value,
                );
            }

            TxKind::NftBuy => {
                // The crypto spent is disposed of; the NFT is acquired at that
                // value, so selling it later is measured against what it
                // actually cost.
                let quote = transaction.quote_asset.as_ref().ok_or_else(|| {
                    TaxError::Incomplete("an NFT purchase needs the asset paid with".to_string())
                })?;
                let quote_amount = transaction.quote_amount.unwrap_or(Decimal::ZERO);
                let value = self.value_in_base(quote, quote_amount, transaction.timestamp)?;
                let fee = self.fee_in_base(transaction)?;

                self.debit(
                    holdings,
                    transaction,
                    quote,
                    quote_amount,
                    value - fee,
                    realized,
                    pooled,
                )?;
                // The gas spent buying it is part of what the NFT cost.
                self.credit(
                    holdings,
                    &transaction.base_asset,
                    transaction.base_amount,
                    value + fee,
                );
            }

            TxKind::NftSell => {
                let proceeds = self.value_of_transaction(transaction)?;
                let fee = self.fee_in_base(transaction)?;
                self.debit(
                    holdings,
                    transaction,
                    &transaction.base_asset,
                    transaction.base_amount,
                    proceeds - fee,
                    realized,
                    pooled,
                )?;
                if let (Some(asset), Some(amount)) =
                    (&transaction.quote_asset, transaction.quote_amount)
                {
                    self.credit(holdings, asset, amount, proceeds);
                }
            }

            TxKind::Fee | TxKind::GasFee => {
                // Spending crypto is spending crypto, whoever it goes to. The
                // proceeds are nothing, so this realises the loss of its basis.
                self.debit(
                    holdings,
                    transaction,
                    &transaction.base_asset,
                    transaction.base_amount,
                    Decimal::ZERO,
                    realized,
                    pooled,
                )?;
            }

            TxKind::Gift => {
                let value = self.value_in_base(
                    &transaction.base_asset,
                    transaction.base_amount,
                    transaction.timestamp,
                )?;
                self.debit(
                    holdings,
                    transaction,
                    &transaction.base_asset,
                    transaction.base_amount,
                    value,
                    realized,
                    pooled,
                )?;
            }

            TxKind::Lost => {
                // Nothing was received, so the whole basis is the loss.
                self.debit(
                    holdings,
                    transaction,
                    &transaction.base_asset,
                    transaction.base_amount,
                    Decimal::ZERO,
                    realized,
                    pooled,
                )?;
            }

            _ => {}
        }

        Ok(())
    }

    /// Add to a holding at a known cost.
    fn credit(
        &self,
        holdings: &mut BTreeMap<String, Holding>,
        asset: &Asset,
        quantity: Decimal,
        cost: Decimal,
    ) {
        // Fiat is the unit of measure, not a holding with a basis.
        if *asset == self.base {
            return;
        }
        let holding = holdings
            .entry(asset.as_str().to_string())
            .or_insert_with(|| Holding::new(asset.clone()));
        holding.quantity += quantity;
        holding.cost += cost;
    }

    /// Remove from a holding, realising a gain.
    #[allow(clippy::too_many_arguments)]
    fn debit(
        &self,
        holdings: &mut BTreeMap<String, Holding>,
        transaction: &Transaction,
        asset: &Asset,
        quantity: Decimal,
        proceeds: Decimal,
        realized: &mut Vec<RealizedGain>,
        pooled: &Option<BTreeMap<String, Decimal>>,
    ) -> TaxResult<()> {
        // Selling fiat for crypto is a purchase, not a disposal.
        if *asset == self.base {
            return Ok(());
        }

        let holding = holdings
            .entry(asset.as_str().to_string())
            .or_insert_with(|| Holding::new(asset.clone()));

        let unit_cost = match pooled {
            // 総平均法: the same figure for every disposal in the year.
            Some(averages) => averages
                .get(asset.as_str())
                .copied()
                .unwrap_or(Decimal::ZERO),
            // 移動平均法: whatever the running average is right now.
            None => holding.average_cost(),
        };

        let cost = unit_cost * quantity;

        holding.quantity -= quantity;
        holding.cost -= cost;

        // A holding driven below zero means the history is incomplete — a
        // missing deposit, most often. The quantity is left negative rather
        // than clamped, because clamping hides it and a user needs to know
        // which asset to go and fix.
        if holding.quantity.is_zero() {
            // Rounding across many disposals can leave a residue of cost with
            // no units behind it, which would then be applied to a future
            // purchase. Clearing it at zero keeps the books honest.
            holding.cost = Decimal::ZERO;
        }

        realized.push(RealizedGain {
            transaction_id: transaction.id.clone(),
            timestamp: transaction.timestamp,
            asset: asset.clone(),
            quantity,
            proceeds,
            cost,
            gain: proceeds - cost,
            unit_cost,
            kind: transaction.kind,
            venue: transaction.venue.label.clone(),
        });

        Ok(())
    }

    /// What a transaction was worth, in base fiat.
    ///
    /// Prefers what was actually paid or received, because that is a fact
    /// about this trade. Falls back to the market price of the asset itself
    /// for a ledger row whose counterparty could not be identified — less
    /// exact, but far better than dropping the transaction, and the importer
    /// marks such rows so a review screen can show which figures came from a
    /// market price rather than a receipt.
    fn value_of_transaction(&self, transaction: &Transaction) -> TaxResult<Decimal> {
        if let (Some(asset), Some(amount)) = (&transaction.quote_asset, transaction.quote_amount) {
            return self.value_in_base(asset, amount, transaction.timestamp);
        }
        self.value_in_base(
            &transaction.base_asset,
            transaction.base_amount,
            transaction.timestamp,
        )
    }

    /// A transaction's fee, in base fiat.
    fn fee_in_base(&self, transaction: &Transaction) -> TaxResult<Decimal> {
        match (&transaction.fee_asset, transaction.fee_amount) {
            (Some(asset), Some(amount)) => self.value_in_base(asset, amount, transaction.timestamp),
            _ => Ok(Decimal::ZERO),
        }
    }

    /// Convert an amount of any asset into base fiat at a point in time.
    fn value_in_base(
        &self,
        asset: &Asset,
        amount: Decimal,
        at: DateTime<Utc>,
    ) -> TaxResult<Decimal> {
        // Fiat is already in the unit of measure.
        if *asset == self.base {
            return Ok(amount);
        }
        let price = self.prices.price_at(asset, &self.base, at)?;
        Ok(amount * price)
    }
}

/// Round to the precision a filing is stated in.
///
/// Japanese returns are in whole yen. Rounding only at the end rather than at
/// each step matters: rounding every disposal would accumulate a drift of
/// hundreds of yen across a busy year, in a direction nobody chose.
pub fn to_filing_precision(value: Decimal) -> Decimal {
    value.round_dp(0)
}
