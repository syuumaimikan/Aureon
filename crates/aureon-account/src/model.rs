//! What an account holds.
//!
//! Everything here is per-user and syncs across devices: favourites, the AI
//! watchlist, alert thresholds, and display preferences. A phone and a desktop
//! signed into the same account see the same lists because both read them from
//! the server rather than from local storage.

use aureon_core::{AssetClass, InstrumentId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    appearance::Appearance,
    credentials::PasswordHashString,
    error::{AccountError, Result},
};

/// Hard ceiling on how many instruments the AI may watch for one account.
///
/// Every watched symbol is a recurring forecast: candles, a model run, and a
/// news fetch. This bound is what stops one account from turning the server
/// into a scraper.
pub const MAX_AI_WATCHLIST_LIMIT: usize = 50;

/// Default number of AI-watched instruments for a new account.
pub const DEFAULT_AI_WATCHLIST_LIMIT: usize = 8;

/// Hard ceiling on favourites. Generous, since a favourite costs nothing until
/// it is opened.
pub const MAX_FAVORITES: usize = 300;

/// A saved instrument reference.
///
/// Stored as its parts rather than a formatted string so a symbol containing a
/// separator cannot corrupt the record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InstrumentRef {
    pub symbol: String,
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
}

impl InstrumentRef {
    pub fn new(symbol: &str, asset_class: &str, exchange: Option<&str>) -> Self {
        Self {
            symbol: symbol.trim().to_uppercase(),
            asset_class: asset_class.trim().to_lowercase(),
            exchange: exchange
                .map(|value| value.trim().to_uppercase())
                .filter(|value| !value.is_empty()),
        }
    }

    /// Resolve into a domain instrument, rejecting an unknown asset class.
    pub fn to_instrument(&self) -> Result<InstrumentId> {
        let asset_class = self.asset_class.parse::<AssetClass>().map_err(|_| {
            AccountError::Invalid(format!("unsupported asset class '{}'", self.asset_class))
        })?;
        if self.symbol.trim().is_empty() {
            return Err(AccountError::Invalid("symbol is required".to_string()));
        }

        let mut instrument = InstrumentId::new(&self.symbol, asset_class);
        if let Some(exchange) = self.exchange.as_deref() {
            instrument = instrument.with_exchange(exchange);
        }
        Ok(instrument)
    }

    /// Whether two references point at the same instrument.
    ///
    /// A reference without an exchange matches one with it, so adding `AAPL`
    /// from search and `AAPL/NASDAQ` from the catalog does not create a
    /// duplicate.
    pub fn same_instrument(&self, other: &Self) -> bool {
        if !self.symbol.eq_ignore_ascii_case(&other.symbol) {
            return false;
        }
        if !self.asset_class.eq_ignore_ascii_case(&other.asset_class) {
            return false;
        }
        match (self.exchange.as_deref(), other.exchange.as_deref()) {
            (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
            _ => true,
        }
    }
}

/// When to raise an alert on a watched instrument.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AlertSettings {
    /// Notify when price moves this fraction within the lookback.
    pub price_move_threshold: f64,
    /// Bars the move is measured over.
    pub lookback_bars: u32,
    /// Notify when the AI's expected return exceeds this, either way.
    pub forecast_move_threshold: f64,
    /// Ignore a forecast the model is not confident about, however large.
    pub min_forecast_confidence: f64,
    /// Master switch for realised-move alerts.
    pub notify_on_price_move: bool,
    /// Master switch for forecast alerts.
    pub notify_on_forecast: bool,
    /// Suppress repeats for this many minutes.
    pub cooldown_minutes: u32,
}

impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            // 5% is a genuine move on an equity and background noise on a
            // small-cap crypto; per-instrument tuning is a later refinement.
            price_move_threshold: 0.05,
            lookback_bars: 12,
            forecast_move_threshold: 0.03,
            // A confident-sounding forecast the model does not stand behind is
            // exactly what should not become a push notification.
            min_forecast_confidence: 0.6,
            notify_on_price_move: true,
            notify_on_forecast: true,
            cooldown_minutes: 60,
        }
    }
}

impl AlertSettings {
    pub fn validate(&self) -> Result<()> {
        if !(0.001..=1.0).contains(&self.price_move_threshold) {
            return Err(AccountError::Invalid(
                "price_move_threshold must be between 0.1% and 100%".to_string(),
            ));
        }
        if !(0.001..=1.0).contains(&self.forecast_move_threshold) {
            return Err(AccountError::Invalid(
                "forecast_move_threshold must be between 0.1% and 100%".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&self.min_forecast_confidence) {
            return Err(AccountError::Invalid(
                "min_forecast_confidence must be between 0 and 1".to_string(),
            ));
        }
        if !(1..=500).contains(&self.lookback_bars) {
            return Err(AccountError::Invalid(
                "lookback_bars must be between 1 and 500".to_string(),
            ));
        }
        if self.cooldown_minutes > 60 * 24 {
            return Err(AccountError::Invalid(
                "cooldown_minutes must be at most a day".to_string(),
            ));
        }
        Ok(())
    }
}

/// Per-account preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountSettings {
    /// UI language. One of [`SUPPORTED_LANGUAGES`].
    #[serde(default = "default_language")]
    pub language: String,
    /// How many instruments the AI may watch for this account.
    #[serde(default = "default_watchlist_limit")]
    pub ai_watchlist_limit: usize,
    /// Bar size the AI watchlist forecasts on.
    #[serde(default = "default_timeframe")]
    pub ai_timeframe: String,
    #[serde(default)]
    pub alerts: AlertSettings,
    /// Base currency for display.
    #[serde(default = "default_currency")]
    pub base_currency: String,
    /// How the workspace is drawn. Presentation only — nothing here can
    /// change what a bot does or what the risk engine allows.
    #[serde(default)]
    pub appearance: Appearance,
}

/// Languages the interface is translated into.
///
/// The list lives here rather than in the frontend because the server
/// validates what it is asked to store: an account should not be able to hold
/// a language no build can render, which would leave the user looking at a
/// blank interface with no way to change it back.
pub const SUPPORTED_LANGUAGES: [&str; 8] = ["en", "ja", "zh", "ko", "es", "fr", "de", "pt"];

fn default_language() -> String {
    "en".to_string()
}

fn default_watchlist_limit() -> usize {
    DEFAULT_AI_WATCHLIST_LIMIT
}

fn default_timeframe() -> String {
    "d1".to_string()
}

fn default_currency() -> String {
    "USD".to_string()
}

impl Default for AccountSettings {
    fn default() -> Self {
        Self {
            language: default_language(),
            ai_watchlist_limit: DEFAULT_AI_WATCHLIST_LIMIT,
            ai_timeframe: default_timeframe(),
            alerts: AlertSettings::default(),
            base_currency: default_currency(),
            appearance: Appearance::default(),
        }
    }
}

impl AccountSettings {
    pub fn validate(&self) -> Result<()> {
        if !SUPPORTED_LANGUAGES.contains(&self.language.as_str()) {
            return Err(AccountError::Invalid(format!(
                "unsupported language '{}'; this build speaks {}",
                self.language,
                SUPPORTED_LANGUAGES.join(", ")
            )));
        }
        if self.ai_watchlist_limit == 0 || self.ai_watchlist_limit > MAX_AI_WATCHLIST_LIMIT {
            return Err(AccountError::Invalid(format!(
                "ai_watchlist_limit must be between 1 and {MAX_AI_WATCHLIST_LIMIT}"
            )));
        }
        if self.ai_timeframe.parse::<aureon_core::Timeframe>().is_err() {
            return Err(AccountError::Invalid(format!(
                "unsupported timeframe '{}'",
                self.ai_timeframe
            )));
        }
        self.alerts.validate()?;
        self.appearance.validate()
    }
}

/// A user account.
///
/// The password digest lives here but is skipped on serialization, so an
/// account can be returned from an API handler without a redaction step that
/// someone could forget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: Uuid,
    /// Lowercased, unique.
    pub email: String,
    pub display_name: String,
    #[serde(skip)]
    pub password_hash: PasswordHashString,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub settings: AccountSettings,
    /// Instruments the user starred.
    #[serde(default)]
    pub favorites: Vec<InstrumentRef>,
    /// Instruments the AI forecasts on a schedule.
    #[serde(default)]
    pub ai_watchlist: Vec<InstrumentRef>,
}

impl Account {
    pub fn new(email: &str, display_name: &str, password_hash: PasswordHashString) -> Result<Self> {
        let email = normalize_email(email)?;
        let display_name = display_name.trim();
        if display_name.is_empty() {
            return Err(AccountError::Invalid(
                "display name is required".to_string(),
            ));
        }

        let now = Utc::now();
        Ok(Self {
            id: Uuid::new_v4(),
            email,
            display_name: display_name.to_string(),
            password_hash,
            created_at: now,
            updated_at: now,
            settings: AccountSettings::default(),
            favorites: Vec::new(),
            ai_watchlist: Vec::new(),
        })
    }

    /// Star an instrument. Adding one already present is not an error.
    pub fn add_favorite(&mut self, reference: InstrumentRef) -> Result<()> {
        reference.to_instrument()?;

        if self
            .favorites
            .iter()
            .any(|existing| existing.same_instrument(&reference))
        {
            return Ok(());
        }
        if self.favorites.len() >= MAX_FAVORITES {
            return Err(AccountError::LimitReached(format!(
                "at most {MAX_FAVORITES} favourites"
            )));
        }

        self.favorites.push(reference);
        self.updated_at = Utc::now();
        Ok(())
    }

    /// Unstar an instrument. Returns whether anything was removed.
    pub fn remove_favorite(&mut self, reference: &InstrumentRef) -> bool {
        let before = self.favorites.len();
        self.favorites
            .retain(|existing| !existing.same_instrument(reference));
        let removed = self.favorites.len() != before;
        if removed {
            self.updated_at = Utc::now();
        }
        removed
    }

    pub fn is_favorite(&self, reference: &InstrumentRef) -> bool {
        self.favorites
            .iter()
            .any(|existing| existing.same_instrument(reference))
    }

    /// Add an instrument to the AI watchlist, respecting the account's limit.
    pub fn add_to_watchlist(&mut self, reference: InstrumentRef) -> Result<()> {
        reference.to_instrument()?;

        if self
            .ai_watchlist
            .iter()
            .any(|existing| existing.same_instrument(&reference))
        {
            return Ok(());
        }

        let limit = self.settings.ai_watchlist_limit.min(MAX_AI_WATCHLIST_LIMIT);
        if self.ai_watchlist.len() >= limit {
            return Err(AccountError::LimitReached(format!(
                "the AI watchlist holds {limit} instruments; raise the limit in settings or \
                 remove one first"
            )));
        }

        self.ai_watchlist.push(reference);
        self.updated_at = Utc::now();
        Ok(())
    }

    pub fn remove_from_watchlist(&mut self, reference: &InstrumentRef) -> bool {
        let before = self.ai_watchlist.len();
        self.ai_watchlist
            .retain(|existing| !existing.same_instrument(reference));
        let removed = self.ai_watchlist.len() != before;
        if removed {
            self.updated_at = Utc::now();
        }
        removed
    }

    /// Replace the settings, trimming the watchlist if the limit shrank.
    ///
    /// Lowering the limit has to do something about the excess, and silently
    /// keeping it would mean a stated limit the system does not honour. The
    /// oldest entries survive, since those are the ones the user chose first.
    pub fn apply_settings(&mut self, settings: AccountSettings) -> Result<Vec<InstrumentRef>> {
        settings.validate()?;

        let limit = settings.ai_watchlist_limit.min(MAX_AI_WATCHLIST_LIMIT);
        let dropped = if self.ai_watchlist.len() > limit {
            self.ai_watchlist.split_off(limit)
        } else {
            Vec::new()
        };

        self.settings = settings;
        self.updated_at = Utc::now();
        Ok(dropped)
    }
}

/// Lowercase and sanity-check an email address.
///
/// Deliberately permissive: the only reliable validation is sending a message
/// to it, and rejecting unusual-but-legal addresses is a real bug.
pub fn normalize_email(email: &str) -> Result<String> {
    let trimmed = email.trim().to_lowercase();
    if trimmed.is_empty() {
        return Err(AccountError::Invalid("email is required".to_string()));
    }
    if trimmed.len() > 320 {
        return Err(AccountError::Invalid("email is too long".to_string()));
    }

    let mut parts = trimmed.splitn(2, '@');
    let local = parts.next().unwrap_or_default();
    let domain = parts.next().unwrap_or_default();
    if local.is_empty() || domain.is_empty() || !domain.contains('.') || domain.starts_with('.') {
        return Err(AccountError::Invalid(
            "that does not look like an email address".to_string(),
        ));
    }

    Ok(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::hash_password;

    fn account() -> Account {
        Account::new(
            "Person@Example.COM",
            "Test Person",
            hash_password("the quiet ferry at dawn").unwrap(),
        )
        .unwrap()
    }

    fn reference(symbol: &str) -> InstrumentRef {
        InstrumentRef::new(symbol, "stock", Some("NASDAQ"))
    }

    #[test]
    fn emails_are_normalized_to_lowercase() {
        assert_eq!(account().email, "person@example.com");
    }

    #[test]
    fn malformed_emails_are_rejected() {
        for candidate in ["", "  ", "no-at-sign", "@example.com", "person@", "a@b"] {
            assert!(normalize_email(candidate).is_err(), "{candidate:?}");
        }
    }

    #[test]
    fn unusual_but_legal_emails_are_accepted() {
        for candidate in [
            "person+tag@example.co.jp",
            "first.last@sub.domain.example",
            "x@y.zz",
        ] {
            assert!(normalize_email(candidate).is_ok(), "{candidate}");
        }
    }

    #[test]
    fn the_password_hash_is_not_serialized() {
        // An account can be returned from a handler without a redaction step
        // that someone might forget to add.
        let json = serde_json::to_string(&account()).unwrap();
        assert!(!json.contains("password"), "{json}");
        assert!(!json.contains("argon2"), "{json}");
    }

    #[test]
    fn favorites_add_and_remove() {
        let mut account = account();
        account.add_favorite(reference("AAPL")).unwrap();
        assert!(account.is_favorite(&reference("AAPL")));
        assert_eq!(account.favorites.len(), 1);

        assert!(account.remove_favorite(&reference("AAPL")));
        assert!(!account.is_favorite(&reference("AAPL")));
        assert!(!account.remove_favorite(&reference("AAPL")));
    }

    #[test]
    fn adding_a_favorite_twice_is_not_an_error() {
        let mut account = account();
        account.add_favorite(reference("AAPL")).unwrap();
        account.add_favorite(reference("AAPL")).unwrap();
        assert_eq!(account.favorites.len(), 1);
    }

    #[test]
    fn a_reference_without_an_exchange_matches_one_with_it() {
        // Starring AAPL from search then AAPL/NASDAQ from the catalog must not
        // produce two entries.
        let mut account = account();
        account
            .add_favorite(InstrumentRef::new("AAPL", "stock", None))
            .unwrap();
        account.add_favorite(reference("AAPL")).unwrap();
        assert_eq!(account.favorites.len(), 1);
    }

    #[test]
    fn different_asset_classes_are_different_instruments() {
        let mut account = account();
        account
            .add_favorite(InstrumentRef::new("BTCUSD", "crypto", None))
            .unwrap();
        account
            .add_favorite(InstrumentRef::new("BTCUSD", "stock", None))
            .unwrap();
        assert_eq!(account.favorites.len(), 2);
    }

    #[test]
    fn an_invalid_instrument_is_rejected() {
        let mut account = account();
        assert!(account
            .add_favorite(InstrumentRef::new("AAPL", "tulips", None))
            .is_err());
        assert!(account
            .add_favorite(InstrumentRef::new("", "stock", None))
            .is_err());
    }

    #[test]
    fn the_watchlist_honours_the_accounts_limit() {
        let mut account = account();
        account.settings.ai_watchlist_limit = 3;

        for symbol in ["AAPL", "MSFT", "NVDA"] {
            account.add_to_watchlist(reference(symbol)).unwrap();
        }
        let error = account
            .add_to_watchlist(reference("AMZN"))
            .expect_err("should refuse the fourth");
        assert!(matches!(error, AccountError::LimitReached(_)));
        assert_eq!(account.ai_watchlist.len(), 3);
    }

    #[test]
    fn raising_the_limit_allows_more() {
        let mut account = account();
        account.settings.ai_watchlist_limit = 1;
        account.add_to_watchlist(reference("AAPL")).unwrap();
        assert!(account.add_to_watchlist(reference("MSFT")).is_err());

        let mut settings = account.settings.clone();
        settings.ai_watchlist_limit = 5;
        account.apply_settings(settings).unwrap();

        account.add_to_watchlist(reference("MSFT")).unwrap();
        assert_eq!(account.ai_watchlist.len(), 2);
    }

    #[test]
    fn lowering_the_limit_trims_the_watchlist() {
        // A stated limit the system does not honour would be worse than none.
        let mut account = account();
        account.settings.ai_watchlist_limit = 5;
        for symbol in ["AAPL", "MSFT", "NVDA", "AMZN", "META"] {
            account.add_to_watchlist(reference(symbol)).unwrap();
        }

        let mut settings = account.settings.clone();
        settings.ai_watchlist_limit = 2;
        let dropped = account.apply_settings(settings).unwrap();

        assert_eq!(account.ai_watchlist.len(), 2);
        assert_eq!(dropped.len(), 3);
        // The first-chosen entries survive.
        assert_eq!(account.ai_watchlist[0].symbol, "AAPL");
        assert_eq!(dropped[0].symbol, "NVDA");
    }

    #[test]
    fn the_watchlist_limit_cannot_exceed_the_hard_ceiling() {
        let mut account = account();
        let mut settings = account.settings.clone();
        settings.ai_watchlist_limit = MAX_AI_WATCHLIST_LIMIT + 1;

        assert!(
            account.apply_settings(settings).is_err(),
            "one account must not be able to turn the server into a scraper"
        );
    }

    #[test]
    fn settings_reject_nonsense() {
        let mut account = account();

        let mut settings = account.settings.clone();
        settings.language = "klingon".to_string();
        assert!(account.apply_settings(settings).is_err());

        let mut settings = account.settings.clone();
        settings.ai_timeframe = "fortnight".to_string();
        assert!(account.apply_settings(settings).is_err());

        let mut settings = account.settings.clone();
        settings.ai_watchlist_limit = 0;
        assert!(account.apply_settings(settings).is_err());
    }

    #[test]
    fn alert_settings_reject_nonsense() {
        let too_large = AlertSettings {
            price_move_threshold: 5.0,
            ..AlertSettings::default()
        };
        assert!(too_large.validate().is_err());

        let impossible_confidence = AlertSettings {
            min_forecast_confidence: 1.5,
            ..AlertSettings::default()
        };
        assert!(impossible_confidence.validate().is_err());

        let no_lookback = AlertSettings {
            lookback_bars: 0,
            ..AlertSettings::default()
        };
        assert!(no_lookback.validate().is_err());
    }

    #[test]
    fn default_alert_settings_are_sensible() {
        let alerts = AlertSettings::default();
        assert!(alerts.validate().is_ok());
        assert!(
            alerts.min_forecast_confidence >= 0.5,
            "a forecast the model does not stand behind should not become a notification"
        );
        assert!(alerts.cooldown_minutes > 0, "alerts must not repeat freely");
    }

    #[test]
    fn settings_survive_a_json_round_trip_with_defaults_filled_in() {
        // An older client sending a partial settings object must not wipe
        // fields it did not know about.
        let settings: AccountSettings = serde_json::from_str(r#"{"language":"ja"}"#).unwrap();
        assert_eq!(settings.language, "ja");
        assert_eq!(settings.ai_watchlist_limit, DEFAULT_AI_WATCHLIST_LIMIT);
        assert!(settings.validate().is_ok());
    }
    #[test]
    fn every_supported_language_is_accepted() {
        for language in SUPPORTED_LANGUAGES {
            let settings = AccountSettings {
                language: language.to_string(),
                ..AccountSettings::default()
            };
            assert!(
                settings.validate().is_ok(),
                "'{language}' is listed as supported but rejected by validation"
            );
        }
    }

    #[test]
    fn a_language_no_build_can_render_is_refused() {
        // Storing one would leave the user looking at a blank interface with
        // no way to change it back.
        let settings = AccountSettings {
            language: "tlh".to_string(),
            ..AccountSettings::default()
        };
        let error = settings
            .validate()
            .expect_err("this should not be accepted");
        // The message names what is available, because the alternative is a
        // dead end.
        assert!(error.to_string().contains("en"), "{error}");
    }

    #[test]
    fn an_invalid_appearance_fails_the_whole_settings_validation() {
        // Otherwise a bad accent colour would be stored and only fail later,
        // in the browser, with no message.
        let settings = AccountSettings {
            appearance: Appearance {
                accent: "not a colour".to_string(),
                ..Appearance::default()
            },
            ..AccountSettings::default()
        };
        assert!(settings.validate().is_err());
    }
}
