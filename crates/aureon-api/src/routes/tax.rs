//! Crypto history, cost basis, portfolio, and the figures a return needs.
//!
//! Every endpoint here is account-scoped and derives its figures on read.
//! Nothing computed is cached, because a realised gain depends on the
//! cost-basis method and a cached figure computed under the other method looks
//! authoritative and is wrong.
//!
//! # What is deliberately absent
//!
//! There is no "tax owed" endpoint. Producing one needs a user's other income,
//! deductions, and filed elections, none of which this knows — so it reports
//! 雑所得 from crypto activity and stops there.

use std::sync::Arc;

use aureon_tax::{
    import,
    portfolio::Portfolio,
    price::{LayeredPrices, ManualPrices, PriceSource},
    report::{income_csv, realized_csv, AnnualReport},
    store::{ManualPrice, StoreError, TransactionQuery, WatchedWallet},
    Asset, ImportReport, Ledger, LedgerResult, LedgerSettings, Method, ProposedTrade, Simulation,
    Transaction, TxKind,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use chrono::Utc;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{auth::AuthenticatedAccount, error::ApiError, state::AppState};

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound(_) => ApiError::BadRequest(error.to_string()),
            StoreError::Backend(message) => ApiError::InternalMessage(message),
        }
    }
}

impl From<aureon_tax::TaxError> for ApiError {
    fn from(error: aureon_tax::TaxError) -> Self {
        ApiError::BadRequest(error.to_string())
    }
}

// ---------------------------------------------------------------- helpers

/// Build the price source for an account.
///
/// The user's own prices come first, so a figure they supplied for a token no
/// feed covers wins over whatever a feed guessed. Without that ordering, a
/// deliberate correction would be silently overridden.
async fn prices_for(
    state: &Arc<AppState>,
    caller: &AuthenticatedAccount,
    assets: &[Asset],
    base: &Asset,
    first: Option<chrono::DateTime<Utc>>,
) -> Result<LayeredPrices, ApiError> {
    let mut manual = ManualPrices::new();
    for entry in state.tax.manual_prices(caller.id()).await? {
        manual.set(&entry.asset, &entry.quote, entry.price);
    }

    let table = crate::services::crypto_price_table(state, assets, base, first).await;

    Ok(LayeredPrices::new(vec![Box::new(manual), Box::new(table)]))
}

/// Load an account's ledger, ready to compute from.
async fn ledger_for(
    state: &Arc<AppState>,
    caller: &AuthenticatedAccount,
) -> Result<(Ledger, LayeredPrices), ApiError> {
    let settings = state.tax.settings(caller.id()).await?;
    let transactions = state.tax.all_transactions(caller.id()).await?;
    let assets = import::assets_used(&transactions);
    let base = settings.base();

    // The span fetched follows the history, so the oldest disposal is still
    // priceable rather than falling outside a fixed window.
    let first = transactions.first().map(|entry| entry.timestamp);
    let prices = prices_for(state, caller, &assets, &base, first).await?;
    Ok((Ledger::new(settings, transactions), prices))
}

// ------------------------------------------------------------- transactions

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub year: Option<i32>,
    pub asset: Option<String>,
    pub venue: Option<String>,
    pub kind: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct TransactionListResponse {
    pub transactions: Vec<Transaction>,
    /// How many the account holds in total, so a page knows where it sits.
    pub total: usize,
    /// Venues present in the history, for a filter menu.
    pub venues: Vec<String>,
    /// Assets present, likewise.
    pub assets: Vec<String>,
    /// Years covered, in the account's own calendar.
    pub years: Vec<i32>,
}

pub async fn list_transactions(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Query(query): Query<ListQuery>,
) -> Result<Json<TransactionListResponse>, ApiError> {
    let settings = state.tax.settings(caller.id()).await?;
    let all = state.tax.all_transactions(caller.id()).await?;

    let mut venues: Vec<String> = all
        .iter()
        .map(|transaction| transaction.venue.id.clone())
        .collect();
    venues.sort();
    venues.dedup();

    let assets: Vec<String> = import::assets_used(&all)
        .into_iter()
        .map(|asset| asset.as_str().to_string())
        .collect();

    let years: Vec<i32> = aureon_tax::years_covered(&all, &settings.timezone)
        .into_iter()
        .map(|year| year.year)
        .collect();

    let transactions = state
        .tax
        .list_transactions(
            caller.id(),
            &TransactionQuery {
                year: query.year,
                asset: query.asset,
                venue: query.venue,
                kind: query.kind,
                limit: query.limit.or(Some(200)).map(|limit| limit.clamp(1, 2000)),
                offset: query.offset,
            },
        )
        .await?;

    Ok(Json(TransactionListResponse {
        transactions,
        total: all.len(),
        venues,
        assets,
        years,
    }))
}

/// A transaction as a client submits it.
///
/// Separate from [`Transaction`] because the id is derived from the content
/// rather than supplied: letting a client choose one would let it overwrite an
/// unrelated row by guessing.
#[derive(Debug, Deserialize)]
pub struct TransactionInput {
    pub timestamp: chrono::DateTime<Utc>,
    pub kind: String,
    pub base_asset: String,
    pub base_amount: Decimal,
    #[serde(default)]
    pub quote_asset: Option<String>,
    #[serde(default)]
    pub quote_amount: Option<Decimal>,
    #[serde(default)]
    pub fee_asset: Option<String>,
    #[serde(default)]
    pub fee_amount: Option<Decimal>,
    #[serde(default)]
    pub venue: Option<String>,
    #[serde(default)]
    pub comment: String,
}

impl TransactionInput {
    fn build(self) -> Result<Transaction, ApiError> {
        let kind: TxKind = self.kind.parse().map_err(|_| {
            ApiError::BadRequest(format!("'{}' is not a transaction type", self.kind))
        })?;

        let venue = match self.venue.as_deref() {
            Some(id) if !id.trim().is_empty() => aureon_tax::Venue::exchange(id),
            _ => aureon_tax::Venue::manual(),
        };

        let mut transaction = Transaction::new(
            self.timestamp,
            kind,
            self.base_asset.as_str(),
            self.base_amount,
            venue,
        );

        if let (Some(asset), Some(amount)) = (&self.quote_asset, self.quote_amount) {
            transaction = transaction.with_quote(asset.as_str(), amount);
        }
        if let (Some(asset), Some(amount)) = (&self.fee_asset, self.fee_amount) {
            transaction = transaction.with_fee(asset.as_str(), amount);
        }
        transaction = transaction.with_comment(&self.comment);

        let issues = transaction.validate();
        if !issues.is_empty() {
            return Err(ApiError::BadRequest(issues.join("; ")));
        }
        Ok(transaction)
    }
}

/// Add or correct one transaction by hand.
///
/// Marked as a hand edit, which is what stops a later import overwriting it.
pub async fn save_transaction(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(input): Json<TransactionInput>,
) -> Result<Json<Transaction>, ApiError> {
    let transaction = input.build()?;
    state
        .tax
        .upsert(caller.id(), std::slice::from_ref(&transaction), false)
        .await?;
    Ok(Json(transaction))
}

#[derive(Debug, Serialize)]
pub struct DeletedResponse {
    pub deleted: bool,
}

pub async fn delete_transaction(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(id): Path<String>,
) -> Result<Json<DeletedResponse>, ApiError> {
    let deleted = state.tax.delete(caller.id(), &id).await?;
    Ok(Json(DeletedResponse { deleted }))
}

#[derive(Debug, Serialize)]
pub struct RemovedResponse {
    pub removed: usize,
}

/// Undo an import by removing everything one venue contributed.
pub async fn delete_venue(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(venue): Path<String>,
) -> Result<Json<RemovedResponse>, ApiError> {
    let removed = state.tax.delete_venue(caller.id(), &venue).await?;
    Ok(Json(RemovedResponse { removed }))
}

// ------------------------------------------------------------------ import

#[derive(Debug, Deserialize)]
pub struct ImportRequest {
    /// The file's contents.
    pub csv: String,
    /// Which venue wrote it. Omit to detect from the header.
    #[serde(default)]
    pub format: Option<String>,
    /// Names this account, so two Binance accounts stay distinguishable.
    #[serde(default)]
    pub label: Option<String>,
    /// When false, the file is read and reported on but nothing is stored.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Serialize)]
pub struct ImportResponse {
    pub format_id: String,
    pub format_label: String,
    /// The zone the file's timestamps were read in — the detail most likely to
    /// be wrong, so it is reported rather than assumed.
    pub timezone: String,
    pub imported: usize,
    pub stored: usize,
    pub skipped: Vec<aureon_tax::SkippedRow>,
    pub unknown_kinds: Vec<String>,
    /// A sample of what was read, so a user can confirm before committing.
    pub preview: Vec<Transaction>,
    pub dry_run: bool,
}

pub async fn import_csv(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<ImportRequest>,
) -> Result<Json<ImportResponse>, ApiError> {
    if request.csv.trim().is_empty() {
        return Err(ApiError::BadRequest("the file is empty".to_string()));
    }

    let (format, report): (aureon_tax::CsvFormat, ImportReport) = match &request.format {
        Some(id) => {
            let format = import::find(id)
                .ok_or_else(|| ApiError::BadRequest(format!("'{id}' is not a known format")))?;
            let report = import::read_csv(&request.csv, &format, request.label.as_deref())?;
            (format, report)
        }
        None => import::detect_and_read(&request.csv, request.label.as_deref())?,
    };

    let stored = if request.dry_run {
        0
    } else {
        state
            .tax
            .upsert(caller.id(), &report.transactions, true)
            .await?
    };

    Ok(Json(ImportResponse {
        format_id: format.id.clone(),
        format_label: format.label.clone(),
        timezone: format.timezone.clone(),
        imported: report.imported(),
        stored,
        skipped: report.skipped,
        unknown_kinds: report.unknown_kinds,
        preview: report.transactions.into_iter().take(20).collect(),
        dry_run: request.dry_run,
    }))
}

#[derive(Debug, Serialize)]
pub struct FormatsResponse {
    pub formats: Vec<FormatSummary>,
}

#[derive(Debug, Serialize)]
pub struct FormatSummary {
    pub id: String,
    pub label: String,
    pub timezone: String,
}

/// The exchanges this build can read. Unauthenticated: it is a capability
/// list, and a client needs it to render an upload screen.
pub async fn list_formats() -> Json<FormatsResponse> {
    Json(FormatsResponse {
        formats: import::built_in()
            .into_iter()
            .map(|format| FormatSummary {
                id: format.id,
                label: format.label,
                timezone: format.timezone,
            })
            .collect(),
    })
}

// ----------------------------------------------------------------- figures

#[derive(Debug, Serialize)]
pub struct LedgerResponse {
    pub result: LedgerResult,
    /// Years that could not be fully computed. A client should block filing
    /// on this rather than showing a total that quietly excluded something.
    pub incomplete_years: Vec<i32>,
}

/// Every year, computed in sequence.
pub async fn get_ledger(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<LedgerResponse>, ApiError> {
    let (ledger, prices) = ledger_for(&state, &caller).await?;
    let result = ledger.run(&prices)?;
    let incomplete_years = result.incomplete_years();
    Ok(Json(LedgerResponse {
        result,
        incomplete_years,
    }))
}

#[derive(Debug, Serialize)]
pub struct ReportResponse {
    pub report: AnnualReport,
    pub headline: String,
}

#[derive(Debug, Deserialize)]
pub struct ReportQuery {
    #[serde(default)]
    pub language: Option<String>,
}

/// One year's figures.
pub async fn get_report(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(year): Path<i32>,
    Query(query): Query<ReportQuery>,
) -> Result<Json<ReportResponse>, ApiError> {
    let (ledger, prices) = ledger_for(&state, &caller).await?;
    let report = ledger.report_for(year, &prices)?;
    let headline = report.headline(query.language.as_deref().unwrap_or("en"));
    Ok(Json(ReportResponse { report, headline }))
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    /// `realized` or `income`.
    #[serde(default)]
    pub kind: Option<String>,
}

/// The working behind a year's total, as CSV.
///
/// This is what an accountant asks for: one row per disposal, each carrying
/// the unit cost used, so a figure can be traced to a method rather than taken
/// on trust.
pub async fn export_year(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(year): Path<i32>,
    Query(query): Query<ExportQuery>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;

    let (ledger, prices) = ledger_for(&state, &caller).await?;
    let calculation = ledger.calculation_for(year, &prices)?;

    let (body, name) = match query.kind.as_deref() {
        Some("income") => (
            income_csv(&calculation),
            format!("aureon-income-{year}.csv"),
        ),
        _ => (
            realized_csv(&calculation),
            format!("aureon-realized-{year}.csv"),
        ),
    };

    let mut response = body.into_response();
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        "text/csv; charset=utf-8".parse().expect("a valid header"),
    );
    response.headers_mut().insert(
        axum::http::header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{name}\"")
            .parse()
            .expect("a valid header"),
    );
    Ok(response)
}

/// What is held now, valued.
pub async fn get_portfolio(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<Portfolio>, ApiError> {
    let (ledger, prices) = ledger_for(&state, &caller).await?;
    // The live valuation, not the historical one -- see
    // `Ledger::portfolio_now` for why the two are different questions.
    Ok(Json(ledger.portfolio_now(&prices)?))
}

// -------------------------------------------------------------- simulation

#[derive(Debug, Deserialize)]
pub struct SimulateRequest {
    pub asset: String,
    /// How much. Omit both this and `proceeds` to mean the whole position.
    #[serde(default)]
    pub quantity: Option<Decimal>,
    /// A fiat amount to raise instead — "sell ¥1,000,000 of BTC".
    #[serde(default)]
    pub proceeds: Option<Decimal>,
    #[serde(default)]
    pub kind: Option<String>,
}

/// What a trade would do to this year, before making it.
///
/// Places nothing. There is no path from here to the trading engine.
pub async fn simulate_trade(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<SimulateRequest>,
) -> Result<Json<Simulation>, ApiError> {
    let (ledger, prices) = ledger_for(&state, &caller).await?;

    let kind: TxKind = request
        .kind
        .as_deref()
        .unwrap_or("sell")
        .parse()
        .map_err(|_| ApiError::BadRequest("that is not a transaction type".to_string()))?;

    let proposal = ProposedTrade {
        kind,
        asset: Asset::new(&request.asset),
        quantity: request.quantity,
        proceeds: request.proceeds,
        at: None,
    };

    Ok(Json(ledger.simulate(&proposal, &prices)?))
}

#[derive(Debug, Deserialize)]
pub struct GainCapRequest {
    pub asset: String,
    /// The most taxable income to end the year with.
    pub cap: Decimal,
}

#[derive(Debug, Serialize)]
pub struct GainCapResponse {
    pub asset: String,
    /// How much could be sold. `None` when the cap is already exceeded —
    /// which is not the same as zero, and must not be shown as "sell nothing
    /// and you are fine".
    pub quantity: Option<Decimal>,
    pub cap: Decimal,
    pub already_exceeded: bool,
}

/// How much could be sold without the year's taxable total exceeding a cap.
pub async fn gain_cap(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<GainCapRequest>,
) -> Result<Json<GainCapResponse>, ApiError> {
    let settings = state.tax.settings(caller.id()).await?;
    let transactions = state.tax.all_transactions(caller.id()).await?;
    let assets = import::assets_used(&transactions);
    let base = settings.base();
    let first = transactions.first().map(|entry| entry.timestamp);
    let prices = prices_for(&state, &caller, &assets, &base, first).await?;

    let asset = Asset::new(&request.asset);
    let quantity = aureon_tax::quantity_within_gain_cap(
        &asset,
        request.cap,
        &transactions,
        &Default::default(),
        settings.method,
        &base,
        &prices,
        None,
    )?;

    Ok(Json(GainCapResponse {
        asset: asset.as_str().to_string(),
        already_exceeded: quantity.is_none(),
        quantity,
        cap: request.cap,
    }))
}

// ----------------------------------------------------------------- settings

#[derive(Debug, Serialize)]
pub struct TaxSettingsResponse {
    pub settings: LedgerSettings,
    /// The methods available, with their Japanese names, so a picker does not
    /// have to hardcode them.
    pub methods: Vec<MethodOption>,
}

#[derive(Debug, Serialize)]
pub struct MethodOption {
    pub id: String,
    pub name_ja: String,
    /// True for the one the NTA assumes without a filed election.
    pub is_default: bool,
}

pub async fn get_settings(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<TaxSettingsResponse>, ApiError> {
    Ok(Json(TaxSettingsResponse {
        settings: state.tax.settings(caller.id()).await?,
        methods: vec![
            MethodOption {
                id: Method::TotalAverage.as_str().to_string(),
                name_ja: Method::TotalAverage.japanese_name().to_string(),
                is_default: true,
            },
            MethodOption {
                id: Method::MovingAverage.as_str().to_string(),
                name_ja: Method::MovingAverage.japanese_name().to_string(),
                is_default: false,
            },
        ],
    }))
}

#[derive(Debug, Deserialize)]
pub struct SettingsInput {
    pub method: String,
    #[serde(default)]
    pub base_currency: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
}

pub async fn update_settings(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(input): Json<SettingsInput>,
) -> Result<Json<LedgerSettings>, ApiError> {
    let method = match input.method.as_str() {
        "total_average" => Method::TotalAverage,
        "moving_average" => Method::MovingAverage,
        other => {
            return Err(ApiError::BadRequest(format!(
                "'{other}' is not a cost-basis method"
            )))
        }
    };

    let current = state.tax.settings(caller.id()).await?;
    let timezone = input.timezone.unwrap_or(current.timezone);
    // Rejected here rather than at report time: an unknown zone would silently
    // fall back to UTC and move every year boundary.
    if timezone.parse::<chrono_tz::Tz>().is_err() {
        return Err(ApiError::BadRequest(format!(
            "'{timezone}' is not a time zone this build knows"
        )));
    }

    let settings = LedgerSettings {
        method,
        base_currency: input
            .base_currency
            .unwrap_or(current.base_currency)
            .to_uppercase(),
        timezone,
    };

    state.tax.save_settings(caller.id(), &settings).await?;
    Ok(Json(settings))
}

// ----------------------------------------------------------- manual prices

#[derive(Debug, Serialize)]
pub struct ManualPricesResponse {
    pub prices: Vec<ManualPrice>,
    /// Assets in the history that no source can price, so a user knows which
    /// ones need a figure before a report will total.
    pub needed: Vec<String>,
}

pub async fn list_manual_prices(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<ManualPricesResponse>, ApiError> {
    let (ledger, prices) = ledger_for(&state, &caller).await?;
    let settings = ledger.settings().clone();
    let base = settings.base();

    let mut needed = Vec::new();
    for asset in import::assets_used(ledger.transactions()) {
        if asset == base {
            continue;
        }
        if prices.price_at(&asset, &base, Utc::now()).is_err() {
            needed.push(asset.as_str().to_string());
        }
    }

    Ok(Json(ManualPricesResponse {
        prices: state.tax.manual_prices(caller.id()).await?,
        needed,
    }))
}

#[derive(Debug, Deserialize)]
pub struct ManualPriceInput {
    pub asset: String,
    #[serde(default)]
    pub quote: Option<String>,
    pub price: Decimal,
    #[serde(default)]
    pub note: String,
}

pub async fn set_manual_price(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(input): Json<ManualPriceInput>,
) -> Result<Json<ManualPrice>, ApiError> {
    if input.price.is_sign_negative() {
        return Err(ApiError::BadRequest(
            "a price cannot be negative".to_string(),
        ));
    }

    let settings = state.tax.settings(caller.id()).await?;
    let price = ManualPrice {
        asset: Asset::new(&input.asset),
        quote: Asset::new(&input.quote.unwrap_or(settings.base_currency)),
        price: input.price,
        note: input.note,
    };

    state.tax.set_manual_price(caller.id(), &price).await?;
    Ok(Json(price))
}

pub async fn delete_manual_price(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path((asset, quote)): Path<(String, String)>,
) -> Result<Json<DeletedResponse>, ApiError> {
    let deleted = state
        .tax
        .delete_manual_price(caller.id(), &asset, &quote)
        .await?;
    Ok(Json(DeletedResponse { deleted }))
}

// ----------------------------------------------------------------- wallets

#[derive(Debug, Serialize)]
pub struct WalletsResponse {
    pub wallets: Vec<WatchedWallet>,
    /// Chains this build can scan. Empty when no RPC endpoint is configured,
    /// which a client should say rather than offering a button that fails.
    pub available_chains: Vec<String>,
}

pub async fn list_wallets(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<WalletsResponse>, ApiError> {
    Ok(Json(WalletsResponse {
        wallets: state.tax.wallets(caller.id()).await?,
        available_chains: state
            .chain_scanner
            .as_ref()
            .map(|scanner| scanner.chains())
            .unwrap_or_default(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct WalletInput {
    pub chain: String,
    pub address: String,
    #[serde(default)]
    pub label: String,
}

pub async fn add_wallet(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(input): Json<WalletInput>,
) -> Result<Json<WatchedWallet>, ApiError> {
    let wallet = WatchedWallet::new(&input.chain, &input.address, &input.label);

    if wallet.address.is_empty() {
        return Err(ApiError::BadRequest("an address is required".to_string()));
    }
    // Checked up front so a typo is caught here rather than as an empty scan.
    if let Some(scanner) = state.chain_scanner.as_ref() {
        if !scanner.supports(&wallet.chain) {
            return Err(ApiError::BadRequest(format!(
                "'{}' is not a chain this build can scan. Available: {}",
                wallet.chain,
                scanner.chains().join(", ")
            )));
        }
        if let Err(reason) = scanner.validate_address(&wallet.chain, &wallet.address) {
            return Err(ApiError::BadRequest(reason));
        }
    }

    state.tax.add_wallet(caller.id(), &wallet).await?;
    Ok(Json(wallet))
}

pub async fn remove_wallet(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path((chain, address)): Path<(String, String)>,
) -> Result<Json<DeletedResponse>, ApiError> {
    let deleted = state
        .tax
        .remove_wallet(caller.id(), &chain, &address)
        .await?;
    Ok(Json(DeletedResponse { deleted }))
}

#[derive(Debug, Serialize)]
pub struct ScanResponse {
    pub chain: String,
    pub address: String,
    pub found: usize,
    pub stored: usize,
    /// Transactions the scanner could not classify, which need a human.
    pub unclassified: Vec<String>,
    pub preview: Vec<Transaction>,
}

/// Pull on-chain activity for one watched wallet.
pub async fn scan_wallet(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    headers: HeaderMap,
    Path((chain, address)): Path<(String, String)>,
) -> Result<Json<ScanResponse>, ApiError> {
    let _ = &headers;

    let scanner = state.chain_scanner.as_ref().ok_or_else(|| {
        ApiError::ServiceUnavailable(
            "no blockchain RPC endpoint is configured, so wallets cannot be scanned. \
             Set ETHERSCAN_API_KEY or an equivalent."
                .to_string(),
        )
    })?;

    let outcome = scanner
        .scan(&chain, &address)
        .await
        .map_err(|error| ApiError::ServiceUnavailable(error.to_string()))?;

    let stored = state
        .tax
        .upsert(caller.id(), &outcome.transactions, true)
        .await?;

    // Record where the scan reached, so a rescan does not start over.
    let mut wallet = WatchedWallet::new(&chain, &address, "");
    wallet.last_scanned_at = Some(Utc::now());
    wallet.last_block = outcome.last_block;
    state.tax.add_wallet(caller.id(), &wallet).await?;

    Ok(Json(ScanResponse {
        chain,
        address,
        found: outcome.transactions.len(),
        stored,
        unclassified: outcome.unclassified,
        preview: outcome.transactions.into_iter().take(20).collect(),
    }))
}
