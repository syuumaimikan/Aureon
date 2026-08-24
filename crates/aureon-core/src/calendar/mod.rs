//! Exchange trading calendars: which days are open, and which hours.
//!
//! Aureon needs this in three places, and getting it wrong is visible in all
//! of them: the forecast must place future bars on real trading times, the
//! order ticket must tell the user when a price is stale, and a backtest must
//! not invent bars that never traded.
//!
//! Sessions are defined in **exchange-local time** and converted to UTC per
//! day, so daylight saving is handled by construction rather than by an
//! offset constant. Tokyo has no DST but does have a lunch break; New York has
//! no lunch break but does have DST and early closes. Both shapes are
//! expressed by the same [`SessionWindow`] list.
//!
//! ```
//! use aureon_core::{AssetClass, MarketCalendar};
//!
//! let calendar = MarketCalendar::for_instrument(AssetClass::Stock, Some("TSE"));
//! assert_eq!(calendar, MarketCalendar::Tokyo);
//! ```

pub mod holidays;

use std::{fmt, str::FromStr};

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::AssetClass;

pub use holidays::{
    japan_holidays, tokyo_exchange_holidays, united_states_early_closes, united_states_holidays,
    EarlyClose, Holiday,
};

/// Guard on the day-scanning loops. Two weeks is far longer than any real
/// exchange closure, so hitting it means something is wrong, not that a market
/// is genuinely shut that long.
const MAX_LOOKAHEAD_DAYS: i64 = 14;

/// Which part of the trading day a window covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionLabel {
    /// The only session of the day.
    Regular,
    /// 前場 — Tokyo's morning session.
    Morning,
    /// 後場 — Tokyo's afternoon session.
    Afternoon,
    /// A stretch of a market that never really closes during the week.
    Continuous,
}

impl SessionLabel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Morning => "morning",
            Self::Afternoon => "afternoon",
            Self::Continuous => "continuous",
        }
    }

    /// Japanese label, for the workspace.
    pub fn label_ja(&self) -> &'static str {
        match self {
            Self::Regular => "立会時間",
            Self::Morning => "前場",
            Self::Afternoon => "後場",
            Self::Continuous => "連続取引",
        }
    }
}

/// One continuous stretch of trading, in UTC.
///
/// Half-open: a bar may open at `open` but not at `close`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionWindow {
    pub open: DateTime<Utc>,
    pub close: DateTime<Utc>,
    pub label: SessionLabel,
    /// True when the exchange shortened this session.
    pub is_early_close: bool,
}

impl SessionWindow {
    pub fn contains(&self, at: DateTime<Utc>) -> bool {
        at >= self.open && at < self.close
    }
}

/// What the market is doing right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketPhase {
    /// Trading.
    Open,
    /// Between two sessions on a trading day — Tokyo's lunch break.
    Break,
    /// A trading day, but before the open or after the close.
    Closed,
    /// An exchange holiday.
    Holiday,
    /// Saturday or Sunday.
    Weekend,
}

impl MarketPhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Break => "break",
            Self::Closed => "closed",
            Self::Holiday => "holiday",
            Self::Weekend => "weekend",
        }
    }
}

/// A full status reading, ready to render.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarketStatus {
    pub calendar: MarketCalendar,
    pub phase: MarketPhase,
    pub is_open: bool,
    pub as_of: DateTime<Utc>,
    /// Exchange-local time, formatted, so the UI need not carry a tz database.
    pub local_time: String,
    pub timezone: String,
    /// The session in progress, when one is.
    pub current_session: Option<SessionWindow>,
    /// Every session on the current local trading day.
    pub todays_sessions: Vec<SessionWindow>,
    pub next_open: Option<DateTime<Utc>>,
    pub next_close: Option<DateTime<Utc>>,
    pub seconds_until_open: Option<i64>,
    pub seconds_until_close: Option<i64>,
    pub holiday_name_en: Option<String>,
    pub holiday_name_ja: Option<String>,
    /// True when today's close is earlier than usual.
    pub is_early_close: bool,
    pub reason_en: String,
    pub reason_ja: String,
}

/// The trading calendar an instrument follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketCalendar {
    /// Never closes: crypto.
    Continuous,
    /// NYSE / NASDAQ: 09:30–16:00 America/New_York, US market holidays,
    /// 13:00 early closes.
    UnitedStates,
    /// TSE: 09:00–11:30 and 12:30–15:30 Asia/Tokyo, Japanese public holidays,
    /// and the year-end exchange closure.
    Tokyo,
    /// Spot FX: Sunday 17:00 through Friday 17:00 America/New_York.
    Forex,
    /// Futures-backed commodities: Sunday 18:00 through Friday 17:00
    /// America/New_York, with a daily one-hour settlement break.
    Futures,
}

impl Default for MarketCalendar {
    fn default() -> Self {
        Self::Continuous
    }
}

impl MarketCalendar {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::UnitedStates => "united_states",
            Self::Tokyo => "tokyo",
            Self::Forex => "forex",
            Self::Futures => "futures",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Continuous => "24/7",
            Self::UnitedStates => "NYSE / NASDAQ",
            Self::Tokyo => "Tokyo Stock Exchange",
            Self::Forex => "Spot FX",
            Self::Futures => "Futures",
        }
    }

    /// Pick the calendar for an instrument.
    ///
    /// The exchange code decides for equities and ETFs, because a Japanese
    /// listing and a US listing are the same asset class with completely
    /// different hours.
    pub fn for_instrument(asset_class: AssetClass, exchange: Option<&str>) -> Self {
        let is_japanese = exchange
            .map(|code| {
                matches!(
                    code.trim().to_ascii_uppercase().as_str(),
                    "TSE" | "JPX" | "TYO" | "TOKYO"
                )
            })
            .unwrap_or(false);

        match asset_class {
            AssetClass::Crypto => Self::Continuous,
            AssetClass::Forex => Self::Forex,
            AssetClass::Commodity => Self::Futures,
            AssetClass::Stock | AssetClass::Etf | AssetClass::Index => {
                if is_japanese {
                    Self::Tokyo
                } else {
                    Self::UnitedStates
                }
            }
        }
    }

    /// IANA zone the sessions are defined in.
    pub fn timezone(&self) -> Tz {
        match self {
            Self::Tokyo => chrono_tz::Asia::Tokyo,
            Self::Continuous => chrono_tz::UTC,
            _ => chrono_tz::America::New_York,
        }
    }

    /// Exchange-local date for a UTC instant.
    pub fn local_date(&self, at: DateTime<Utc>) -> NaiveDate {
        at.with_timezone(&self.timezone()).date_naive()
    }

    /// Holiday for `local_date`, if any.
    pub fn holiday_on(&self, local_date: NaiveDate) -> Option<Holiday> {
        let year = local_date.year();
        match self {
            Self::Continuous => None,
            Self::Tokyo => tokyo_exchange_holidays(year)
                .into_iter()
                .find(|holiday| holiday.date == local_date),
            // FX and futures follow the US holiday schedule closely enough
            // that treating them as US holidays is the honest approximation;
            // both do trade abbreviated sessions on some of these days.
            Self::UnitedStates | Self::Forex | Self::Futures => united_states_holidays(year)
                .into_iter()
                .find(|holiday| holiday.date == local_date),
        }
    }

    /// Whether the exchange trades at all on `local_date`.
    pub fn is_trading_day(&self, local_date: NaiveDate) -> bool {
        !self.sessions_on(local_date).is_empty()
    }

    /// Every trading window on a local date, in order.
    ///
    /// An empty list means the exchange is shut that day.
    pub fn sessions_on(&self, local_date: NaiveDate) -> Vec<SessionWindow> {
        let timezone = self.timezone();
        let weekday = local_date.weekday();

        // Continuous markets ignore weekends and holidays entirely.
        if matches!(self, Self::Continuous) {
            let Some(open) = to_utc(timezone, local_date, midnight()) else {
                return Vec::new();
            };
            let Some(close) = local_date
                .succ_opt()
                .and_then(|next| to_utc(timezone, next, midnight()))
            else {
                return Vec::new();
            };
            return vec![SessionWindow {
                open,
                close,
                label: SessionLabel::Continuous,
                is_early_close: false,
            }];
        }

        if self.holiday_on(local_date).is_some() {
            return Vec::new();
        }

        match self {
            Self::Continuous => unreachable!("handled above"),

            Self::UnitedStates => {
                if matches!(weekday, Weekday::Sat | Weekday::Sun) {
                    return Vec::new();
                }
                let is_early_close = united_states_early_closes(local_date.year())
                    .iter()
                    .any(|close| close.date == local_date);
                let close_time = if is_early_close {
                    time(13, 0)
                } else {
                    time(16, 0)
                };

                build_window(
                    timezone,
                    local_date,
                    time(9, 30),
                    close_time,
                    SessionLabel::Regular,
                    is_early_close,
                )
                .into_iter()
                .collect()
            }

            Self::Tokyo => {
                if matches!(weekday, Weekday::Sat | Weekday::Sun) {
                    return Vec::new();
                }
                // The TSE extended its afternoon close by 30 minutes on
                // 2024-11-05. Backtests over older data must use the old hours.
                let extended = NaiveDate::from_ymd_opt(2024, 11, 5)
                    .map(|switch| local_date >= switch)
                    .unwrap_or(true);
                let afternoon_close = if extended { time(15, 30) } else { time(15, 0) };

                let mut sessions = Vec::with_capacity(2);
                sessions.extend(build_window(
                    timezone,
                    local_date,
                    time(9, 0),
                    time(11, 30),
                    SessionLabel::Morning,
                    false,
                ));
                sessions.extend(build_window(
                    timezone,
                    local_date,
                    time(12, 30),
                    afternoon_close,
                    SessionLabel::Afternoon,
                    false,
                ));
                sessions
            }

            Self::Forex => match weekday {
                Weekday::Sat => Vec::new(),
                // The week opens Sunday evening in New York.
                Weekday::Sun => window_to_midnight(
                    timezone,
                    local_date,
                    time(17, 0),
                    SessionLabel::Continuous,
                ),
                Weekday::Fri => build_window(
                    timezone,
                    local_date,
                    midnight(),
                    time(17, 0),
                    SessionLabel::Continuous,
                    false,
                )
                .into_iter()
                .collect(),
                _ => window_to_midnight(
                    timezone,
                    local_date,
                    midnight(),
                    SessionLabel::Continuous,
                ),
            },

            Self::Futures => match weekday {
                Weekday::Sat => Vec::new(),
                Weekday::Sun => window_to_midnight(
                    timezone,
                    local_date,
                    time(18, 0),
                    SessionLabel::Continuous,
                ),
                Weekday::Fri => build_window(
                    timezone,
                    local_date,
                    midnight(),
                    time(17, 0),
                    SessionLabel::Continuous,
                    false,
                )
                .into_iter()
                .collect(),
                // Monday to Thursday break for an hour at the settlement.
                _ => {
                    let mut sessions = Vec::with_capacity(2);
                    sessions.extend(build_window(
                        timezone,
                        local_date,
                        midnight(),
                        time(17, 0),
                        SessionLabel::Continuous,
                        false,
                    ));
                    sessions.extend(window_to_midnight(
                        timezone,
                        local_date,
                        time(18, 0),
                        SessionLabel::Continuous,
                    ));
                    sessions
                }
            },
        }
    }

    /// Is the market trading at this instant?
    pub fn is_open(&self, at: DateTime<Utc>) -> bool {
        self.session_at(at).is_some()
    }

    /// The session covering `at`, if any.
    pub fn session_at(&self, at: DateTime<Utc>) -> Option<SessionWindow> {
        self.sessions_on(self.local_date(at))
            .into_iter()
            .find(|session| session.contains(at))
    }

    /// The next session open strictly after `at`.
    pub fn next_open_after(&self, at: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let mut local_date = self.local_date(at);
        for _ in 0..MAX_LOOKAHEAD_DAYS {
            if let Some(session) = self
                .sessions_on(local_date)
                .into_iter()
                .find(|session| session.open > at)
            {
                return Some(session.open);
            }
            local_date = local_date.succ_opt()?;
        }
        None
    }

    /// The next session close at or after `at`.
    pub fn next_close_after(&self, at: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let mut local_date = self.local_date(at);
        for _ in 0..MAX_LOOKAHEAD_DAYS {
            if let Some(session) = self
                .sessions_on(local_date)
                .into_iter()
                .find(|session| session.close > at)
            {
                return Some(session.close);
            }
            local_date = local_date.succ_opt()?;
        }
        None
    }

    /// The timestamp of the next bar after `from`, given a bar length.
    ///
    /// This is what keeps a forecast honest: stepping forward naively puts
    /// bars on Saturdays, on holidays, and inside Tokyo's lunch break. When
    /// the naive step lands outside a session, the bar moves to the next
    /// session open instead.
    ///
    /// It also absorbs daylight saving. A daily US bar stamped 13:30 UTC steps
    /// to 13:30 UTC the next day; if that day is on standard time, 13:30 UTC
    /// is 08:30 in New York — before the open — and the bar is pushed to the
    /// 14:30 UTC open automatically.
    pub fn next_bar_time(&self, from: DateTime<Utc>, bar_seconds: i64) -> DateTime<Utc> {
        let bar_seconds = bar_seconds.max(1);
        let mut candidate = from + Duration::seconds(bar_seconds);

        if matches!(self, Self::Continuous) {
            return candidate;
        }

        // Each iteration jumps to a strictly later session open, so this
        // terminates; the bound only guards against a malformed calendar.
        for _ in 0..MAX_LOOKAHEAD_DAYS * 4 {
            if self.is_open(candidate) {
                return candidate;
            }
            match self.next_open_after(candidate - Duration::seconds(1)) {
                Some(next) => candidate = next,
                None => return candidate,
            }
        }

        candidate
    }

    /// A complete status reading for `at`.
    pub fn status_at(&self, at: DateTime<Utc>) -> MarketStatus {
        let timezone = self.timezone();
        let local_date = self.local_date(at);
        let todays_sessions = self.sessions_on(local_date);
        let current_session = todays_sessions
            .iter()
            .find(|session| session.contains(at))
            .cloned();
        let holiday = self.holiday_on(local_date);

        let phase = if current_session.is_some() {
            MarketPhase::Open
        } else if holiday.is_some() {
            MarketPhase::Holiday
        } else if todays_sessions.is_empty() {
            if matches!(local_date.weekday(), Weekday::Sat | Weekday::Sun) {
                MarketPhase::Weekend
            } else {
                MarketPhase::Closed
            }
        } else if is_between_sessions(&todays_sessions, at) {
            MarketPhase::Break
        } else {
            MarketPhase::Closed
        };

        let next_open = if current_session.is_some() {
            None
        } else {
            self.next_open_after(at - Duration::seconds(1))
        };
        let next_close = current_session
            .as_ref()
            .map(|session| session.close)
            .or_else(|| self.next_close_after(at));

        let is_early_close = todays_sessions
            .iter()
            .any(|session| session.is_early_close);

        let (reason_en, reason_ja) =
            describe(self, phase, holiday.as_ref(), is_early_close, next_open, at);

        MarketStatus {
            calendar: *self,
            phase,
            is_open: current_session.is_some(),
            as_of: at,
            local_time: at
                .with_timezone(&timezone)
                .format("%Y-%m-%d %H:%M")
                .to_string(),
            timezone: timezone.name().to_string(),
            seconds_until_open: next_open.map(|open| (open - at).num_seconds().max(0)),
            seconds_until_close: next_close
                .filter(|_| current_session.is_some())
                .map(|close| (close - at).num_seconds().max(0)),
            current_session,
            todays_sessions,
            next_open,
            next_close,
            holiday_name_en: holiday.as_ref().map(|value| value.name_en.to_string()),
            holiday_name_ja: holiday.as_ref().map(|value| value.name_ja.to_string()),
            is_early_close,
            reason_en,
            reason_ja,
        }
    }

    /// Status right now.
    pub fn status(&self) -> MarketStatus {
        self.status_at(Utc::now())
    }
}

impl fmt::Display for MarketCalendar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MarketCalendar {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "continuous" | "crypto" | "24/7" => Ok(Self::Continuous),
            "united_states" | "us" | "nyse" | "nasdaq" => Ok(Self::UnitedStates),
            "tokyo" | "tse" | "jpx" => Ok(Self::Tokyo),
            "forex" | "fx" => Ok(Self::Forex),
            "futures" | "cme" => Ok(Self::Futures),
            _ => Err("unsupported market calendar"),
        }
    }
}

// ---------------------------------------------------------------- internals

fn midnight() -> NaiveTime {
    NaiveTime::from_hms_opt(0, 0, 0).expect("midnight is a valid time")
}

fn time(hour: u32, minute: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(hour, minute, 0).expect("session times are valid")
}

/// Convert an exchange-local wall clock time to UTC.
///
/// `earliest()` resolves the ambiguous hour when clocks go back; times inside
/// a spring-forward gap have no local instant and yield `None`, which callers
/// treat as "no session".
fn to_utc(timezone: Tz, date: NaiveDate, at: NaiveTime) -> Option<DateTime<Utc>> {
    timezone
        .from_local_datetime(&date.and_time(at))
        .earliest()
        .map(|value| value.with_timezone(&Utc))
}

fn build_window(
    timezone: Tz,
    date: NaiveDate,
    open: NaiveTime,
    close: NaiveTime,
    label: SessionLabel,
    is_early_close: bool,
) -> Option<SessionWindow> {
    let open = to_utc(timezone, date, open)?;
    let close = to_utc(timezone, date, close)?;
    if close <= open {
        return None;
    }
    Some(SessionWindow {
        open,
        close,
        label,
        is_early_close,
    })
}

/// A window running from `open` to the start of the next local day.
///
/// Used by the round-the-clock calendars so consecutive days join without a
/// gap: one day's window ends exactly where the next day's begins.
fn window_to_midnight(
    timezone: Tz,
    date: NaiveDate,
    open: NaiveTime,
    label: SessionLabel,
) -> Vec<SessionWindow> {
    let Some(open) = to_utc(timezone, date, open) else {
        return Vec::new();
    };
    let Some(close) = date
        .succ_opt()
        .and_then(|next| to_utc(timezone, next, midnight()))
    else {
        return Vec::new();
    };
    if close <= open {
        return Vec::new();
    }
    vec![SessionWindow {
        open,
        close,
        label,
        is_early_close: false,
    }]
}

/// True when `at` sits in the gap between two of the day's sessions.
fn is_between_sessions(sessions: &[SessionWindow], at: DateTime<Utc>) -> bool {
    sessions
        .windows(2)
        .any(|pair| at >= pair[0].close && at < pair[1].open)
}

fn describe(
    calendar: &MarketCalendar,
    phase: MarketPhase,
    holiday: Option<&Holiday>,
    is_early_close: bool,
    next_open: Option<DateTime<Utc>>,
    at: DateTime<Utc>,
) -> (String, String) {
    let opens_in = next_open.map(|open| (open - at).num_minutes().max(0));
    let until = |minutes: Option<i64>| match minutes {
        Some(value) if value < 60 => format!("{value} min"),
        Some(value) if value < 60 * 24 => format!("{}h {}m", value / 60, value % 60),
        Some(value) => format!("{} days", value / (60 * 24)),
        None => "unknown".to_string(),
    };
    let until_ja = |minutes: Option<i64>| match minutes {
        Some(value) if value < 60 => format!("約{value}分後"),
        Some(value) if value < 60 * 24 => format!("約{}時間{}分後", value / 60, value % 60),
        Some(value) => format!("約{}日後", value / (60 * 24)),
        None => "未定".to_string(),
    };

    match phase {
        MarketPhase::Open => {
            if is_early_close {
                (
                    "Open — the exchange closes early today.".to_string(),
                    "取引時間中です（本日は短縮取引）。".to_string(),
                )
            } else {
                (
                    "Open for trading.".to_string(),
                    "取引時間中です。".to_string(),
                )
            }
        }
        MarketPhase::Break => (
            format!(
                "Midday break. Trading resumes in {}.",
                until(opens_in)
            ),
            format!("昼休みです。{}に後場が始まります。", until_ja(opens_in)),
        ),
        MarketPhase::Holiday => {
            let name_en = holiday.map(|value| value.name_en).unwrap_or("Exchange holiday");
            let name_ja = holiday.map(|value| value.name_ja).unwrap_or("休場日");
            (
                format!("Closed for {name_en}. Opens in {}.", until(opens_in)),
                format!("{name_ja}のため休場です。{}に開きます。", until_ja(opens_in)),
            )
        }
        MarketPhase::Weekend => (
            format!("Closed for the weekend. Opens in {}.", until(opens_in)),
            format!("週末のため休場です。{}に開きます。", until_ja(opens_in)),
        ),
        MarketPhase::Closed => (
            format!(
                "{} is closed. Opens in {}.",
                calendar.display_name(),
                until(opens_in)
            ),
            format!("時間外です。{}に開きます。", until_ja(opens_in)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, 0)
            .single()
            .expect("valid timestamp")
    }

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("valid date")
    }

    // ------------------------------------------------------- calendar choice

    #[test]
    fn calendar_is_chosen_from_asset_class_and_exchange() {
        assert_eq!(
            MarketCalendar::for_instrument(AssetClass::Stock, Some("TSE")),
            MarketCalendar::Tokyo
        );
        assert_eq!(
            MarketCalendar::for_instrument(AssetClass::Stock, Some("NASDAQ")),
            MarketCalendar::UnitedStates
        );
        assert_eq!(
            MarketCalendar::for_instrument(AssetClass::Crypto, None),
            MarketCalendar::Continuous
        );
        assert_eq!(
            MarketCalendar::for_instrument(AssetClass::Forex, None),
            MarketCalendar::Forex
        );
        assert_eq!(
            MarketCalendar::for_instrument(AssetClass::Commodity, None),
            MarketCalendar::Futures
        );
    }

    #[test]
    fn the_same_asset_class_gets_different_calendars_by_venue() {
        // An ETF on the TSE and an ETF on NYSE Arca are the same asset class
        // with entirely different hours.
        assert_eq!(
            MarketCalendar::for_instrument(AssetClass::Etf, Some("TSE")),
            MarketCalendar::Tokyo
        );
        assert_eq!(
            MarketCalendar::for_instrument(AssetClass::Etf, Some("NYSEARCA")),
            MarketCalendar::UnitedStates
        );
    }

    // ---------------------------------------------------------- US sessions

    #[test]
    fn us_regular_session_is_nine_thirty_to_four_eastern() {
        // 2026-08-24 is a Monday on daylight time: 09:30 ET = 13:30 UTC.
        let sessions = MarketCalendar::UnitedStates.sessions_on(date(2026, 8, 24));
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].open, utc(2026, 8, 24, 13, 30));
        assert_eq!(sessions[0].close, utc(2026, 8, 24, 20, 0));
    }

    #[test]
    fn us_session_shifts_with_daylight_saving() {
        // Standard time in January: 09:30 ET = 14:30 UTC.
        let winter = MarketCalendar::UnitedStates.sessions_on(date(2026, 1, 20));
        assert_eq!(winter[0].open, utc(2026, 1, 20, 14, 30));
        assert_eq!(winter[0].close, utc(2026, 1, 20, 21, 0));

        // Daylight time in July: 09:30 ET = 13:30 UTC.
        let summer = MarketCalendar::UnitedStates.sessions_on(date(2026, 7, 20));
        assert_eq!(summer[0].open, utc(2026, 7, 20, 13, 30));
    }

    #[test]
    fn us_market_is_shut_on_weekends_and_holidays() {
        // Saturday.
        assert!(MarketCalendar::UnitedStates
            .sessions_on(date(2026, 8, 22))
            .is_empty());
        // Thanksgiving 2026.
        assert!(MarketCalendar::UnitedStates
            .sessions_on(date(2026, 11, 26))
            .is_empty());
        // Observed Independence Day 2026 (July 4 is a Saturday).
        assert!(MarketCalendar::UnitedStates
            .sessions_on(date(2026, 7, 3))
            .is_empty());
    }

    #[test]
    fn us_early_close_shortens_the_session() {
        // The Friday after Thanksgiving 2026 closes at 13:00 ET.
        let sessions = MarketCalendar::UnitedStates.sessions_on(date(2026, 11, 27));
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].is_early_close);
        assert_eq!(sessions[0].close, utc(2026, 11, 27, 18, 0)); // 13:00 EST
    }

    #[test]
    fn us_open_and_closed_instants_are_classified() {
        let calendar = MarketCalendar::UnitedStates;
        assert!(!calendar.is_open(utc(2026, 8, 24, 13, 29)));
        assert!(calendar.is_open(utc(2026, 8, 24, 13, 30)));
        assert!(calendar.is_open(utc(2026, 8, 24, 19, 59)));
        // Half-open: the closing instant is not open.
        assert!(!calendar.is_open(utc(2026, 8, 24, 20, 0)));
    }

    // ------------------------------------------------------- Tokyo sessions

    #[test]
    fn tokyo_has_a_morning_and_an_afternoon_session() {
        // 2026-08-24 Monday. JST is UTC+9 year round.
        let sessions = MarketCalendar::Tokyo.sessions_on(date(2026, 8, 24));
        assert_eq!(sessions.len(), 2);

        assert_eq!(sessions[0].label, SessionLabel::Morning);
        assert_eq!(sessions[0].open, utc(2026, 8, 24, 0, 0)); // 09:00 JST
        assert_eq!(sessions[0].close, utc(2026, 8, 24, 2, 30)); // 11:30 JST

        assert_eq!(sessions[1].label, SessionLabel::Afternoon);
        assert_eq!(sessions[1].open, utc(2026, 8, 24, 3, 30)); // 12:30 JST
        assert_eq!(sessions[1].close, utc(2026, 8, 24, 6, 30)); // 15:30 JST
    }

    #[test]
    fn tokyo_lunch_break_is_not_trading() {
        let calendar = MarketCalendar::Tokyo;
        // 11:45 JST sits in the break.
        assert!(!calendar.is_open(utc(2026, 8, 24, 2, 45)));
        assert!(calendar.is_open(utc(2026, 8, 24, 2, 29)));
        assert!(calendar.is_open(utc(2026, 8, 24, 3, 30)));
    }

    #[test]
    fn tokyo_uses_the_old_close_before_the_2024_extension() {
        // Before 2024-11-05 the afternoon session ended at 15:00 JST.
        let before = MarketCalendar::Tokyo.sessions_on(date(2024, 10, 1));
        assert_eq!(before[1].close, utc(2024, 10, 1, 6, 0)); // 15:00 JST

        let after = MarketCalendar::Tokyo.sessions_on(date(2024, 11, 5));
        assert_eq!(after[1].close, utc(2024, 11, 5, 6, 30)); // 15:30 JST
    }

    #[test]
    fn tokyo_is_shut_on_japanese_holidays() {
        // 山の日 2026-08-11.
        assert!(MarketCalendar::Tokyo
            .sessions_on(date(2026, 8, 11))
            .is_empty());
        // Year-end closure.
        assert!(MarketCalendar::Tokyo
            .sessions_on(date(2026, 12, 31))
            .is_empty());
        // 大発会: January 4 2027 is a Monday, and the exchange reopens.
        assert!(MarketCalendar::Tokyo.is_trading_day(date(2027, 1, 4)));
    }

    #[test]
    fn tokyo_trades_on_a_us_holiday() {
        // Thanksgiving is not a Japanese holiday; 2026-11-26 is a Thursday.
        assert!(MarketCalendar::Tokyo.is_trading_day(date(2026, 11, 26)));
        assert!(!MarketCalendar::UnitedStates.is_trading_day(date(2026, 11, 26)));
    }

    // ------------------------------------------------------ other calendars

    #[test]
    fn crypto_never_closes() {
        let calendar = MarketCalendar::Continuous;
        // A Sunday, a Christmas, and the middle of the night.
        assert!(calendar.is_open(utc(2026, 8, 23, 3, 0)));
        assert!(calendar.is_open(utc(2026, 12, 25, 12, 0)));
        assert!(calendar.is_trading_day(date(2026, 1, 1)));
    }

    #[test]
    fn forex_opens_sunday_evening_and_closes_friday_evening() {
        let calendar = MarketCalendar::Forex;
        // Sunday 2026-08-23. 17:00 ET = 21:00 UTC on daylight time.
        assert!(!calendar.is_open(utc(2026, 8, 23, 20, 59)));
        assert!(calendar.is_open(utc(2026, 8, 23, 21, 0)));
        // Friday 2026-08-28: 17:00 ET = 21:00 UTC.
        assert!(calendar.is_open(utc(2026, 8, 28, 20, 59)));
        assert!(!calendar.is_open(utc(2026, 8, 28, 21, 0)));
        // Saturday is entirely closed.
        assert!(!calendar.is_open(utc(2026, 8, 29, 12, 0)));
    }

    #[test]
    fn futures_take_a_daily_settlement_break() {
        let calendar = MarketCalendar::Futures;
        // Tuesday 17:00–18:00 ET = 21:00–22:00 UTC on daylight time.
        assert!(calendar.is_open(utc(2026, 8, 25, 20, 59)));
        assert!(!calendar.is_open(utc(2026, 8, 25, 21, 30)));
        assert!(calendar.is_open(utc(2026, 8, 25, 22, 0)));
    }

    // -------------------------------------------------------- bar placement

    #[test]
    fn daily_us_bars_skip_the_weekend() {
        let calendar = MarketCalendar::UnitedStates;
        // Friday 2026-08-21 09:30 ET.
        let friday = utc(2026, 8, 21, 13, 30);
        let next = calendar.next_bar_time(friday, 86_400);
        assert_eq!(next, utc(2026, 8, 24, 13, 30));
        assert_eq!(calendar.local_date(next).weekday(), Weekday::Mon);
    }

    #[test]
    fn daily_us_bars_skip_holidays() {
        let calendar = MarketCalendar::UnitedStates;
        // Wednesday before Thanksgiving 2026.
        let wednesday = utc(2026, 11, 25, 14, 30);
        let next = calendar.next_bar_time(wednesday, 86_400);
        // Thanksgiving is closed, so the next bar is Friday the 27th.
        assert_eq!(calendar.local_date(next), date(2026, 11, 27));
    }

    #[test]
    fn daily_bars_absorb_the_daylight_saving_change() {
        let calendar = MarketCalendar::UnitedStates;
        // Friday 2026-10-30 09:30 EDT = 13:30 UTC. Clocks go back Nov 1.
        let before = utc(2026, 10, 30, 13, 30);
        let monday = calendar.next_bar_time(before, 86_400 * 3);

        // Naively that lands on 13:30 UTC = 08:30 EST, before the open. The
        // calendar pushes it to the real 09:30 EST open.
        assert_eq!(monday, utc(2026, 11, 2, 14, 30));
        assert!(calendar.is_open(monday));
    }

    #[test]
    fn intraday_tokyo_bars_skip_the_lunch_break() {
        let calendar = MarketCalendar::Tokyo;
        // 11:25 JST, five-minute bars. The next bar would open at 11:30,
        // which is the morning close.
        let last_morning_bar = utc(2026, 8, 24, 2, 25);
        let next = calendar.next_bar_time(last_morning_bar, 300);
        assert_eq!(next, utc(2026, 8, 24, 3, 30)); // 12:30 JST
    }

    #[test]
    fn intraday_us_bars_jump_to_the_next_session() {
        let calendar = MarketCalendar::UnitedStates;
        // 15:55 ET on a Friday, five-minute bars.
        let last_bar = utc(2026, 8, 21, 19, 55);
        let next = calendar.next_bar_time(last_bar, 300);
        assert_eq!(next, utc(2026, 8, 24, 13, 30)); // Monday open
    }

    #[test]
    fn crypto_bars_step_without_interruption() {
        let calendar = MarketCalendar::Continuous;
        let saturday = utc(2026, 8, 22, 23, 55);
        assert_eq!(
            calendar.next_bar_time(saturday, 300),
            utc(2026, 8, 23, 0, 0)
        );
    }

    #[test]
    fn every_projected_bar_lands_inside_a_session() {
        // Walk a month of five-minute bars and assert the invariant that
        // matters: the forecast never places a bar the market was shut for.
        for calendar in [
            MarketCalendar::UnitedStates,
            MarketCalendar::Tokyo,
            MarketCalendar::Forex,
            MarketCalendar::Futures,
        ] {
            let mut cursor = utc(2026, 8, 24, 13, 30);
            // Start from a genuinely open instant for this calendar.
            if !calendar.is_open(cursor) {
                cursor = calendar
                    .next_open_after(cursor)
                    .expect("a session should exist");
            }

            for step in 0..600 {
                cursor = calendar.next_bar_time(cursor, 300);
                assert!(
                    calendar.is_open(cursor),
                    "{calendar:?} placed bar {step} at {cursor}, when it is shut"
                );
            }
        }
    }

    // --------------------------------------------------------------- status

    #[test]
    fn status_reports_an_open_market() {
        let status = MarketCalendar::UnitedStates.status_at(utc(2026, 8, 24, 15, 0));
        assert_eq!(status.phase, MarketPhase::Open);
        assert!(status.is_open);
        assert!(status.seconds_until_close.unwrap() > 0);
        assert!(status.seconds_until_open.is_none());
        assert_eq!(status.timezone, "America/New_York");
    }

    #[test]
    fn status_reports_the_tokyo_lunch_break() {
        let status = MarketCalendar::Tokyo.status_at(utc(2026, 8, 24, 2, 45));
        assert_eq!(status.phase, MarketPhase::Break);
        assert!(!status.is_open);
        assert_eq!(status.next_open, Some(utc(2026, 8, 24, 3, 30)));
        assert!(status.reason_ja.contains("昼休み"));
    }

    #[test]
    fn status_names_the_holiday() {
        // 山の日 2026-08-11.
        let status = MarketCalendar::Tokyo.status_at(utc(2026, 8, 11, 2, 0));
        assert_eq!(status.phase, MarketPhase::Holiday);
        assert_eq!(status.holiday_name_ja.as_deref(), Some("山の日"));
        assert!(status.reason_ja.contains("山の日"));
    }

    #[test]
    fn status_reports_the_weekend() {
        let status = MarketCalendar::UnitedStates.status_at(utc(2026, 8, 22, 15, 0));
        assert_eq!(status.phase, MarketPhase::Weekend);
        assert!(status.next_open.is_some());
    }

    #[test]
    fn status_flags_an_early_close() {
        let status = MarketCalendar::UnitedStates.status_at(utc(2026, 11, 27, 15, 0));
        assert!(status.is_early_close);
        assert!(status.reason_en.contains("early"));
    }

    #[test]
    fn status_serializes_and_round_trips() {
        let status = MarketCalendar::Tokyo.status_at(utc(2026, 8, 24, 1, 0));
        let json = serde_json::to_string(&status).expect("status should serialize");
        let restored: MarketStatus =
            serde_json::from_str(&json).expect("status should deserialize");
        assert_eq!(status, restored);
    }

    #[test]
    fn calendar_parses_from_its_aliases() {
        assert_eq!(
            "tse".parse::<MarketCalendar>().unwrap(),
            MarketCalendar::Tokyo
        );
        assert_eq!(
            "NASDAQ".parse::<MarketCalendar>().unwrap(),
            MarketCalendar::UnitedStates
        );
        assert!("moon".parse::<MarketCalendar>().is_err());
    }
}
