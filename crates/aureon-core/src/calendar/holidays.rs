//! Exchange holiday calendars.
//!
//! Holidays are *computed*, not tabulated, so the calendar stays correct in
//! future years without anyone remembering to extend a list. Everything here
//! is a pure function of the year.
//!
//! The two exchanges Aureon trades have very different rules:
//!
//! * **NYSE / NASDAQ** observe a fixed set of federal holidays, shifted when
//!   they land on a weekend, plus Good Friday — which is tied to Easter and so
//!   needs an actual computus.
//! * **TSE** follows Japan's 国民の祝日, which include two dates fixed by the
//!   equinoxes, a substitute-holiday rule (振替休日), a "sandwiched weekday"
//!   rule (国民の休日), and an exchange-specific year-end closure.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

/// A single non-trading day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holiday {
    pub date: NaiveDate,
    pub name_en: &'static str,
    /// Japanese name. For US holidays this is a translation, not a local name.
    pub name_ja: &'static str,
}

impl Holiday {
    fn new(date: NaiveDate, name_en: &'static str, name_ja: &'static str) -> Self {
        Self {
            date,
            name_en,
            name_ja,
        }
    }
}

/// A day the exchange opens but closes early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlyClose {
    pub date: NaiveDate,
    pub reason_en: &'static str,
    pub reason_ja: &'static str,
}

// ---------------------------------------------------------------- utilities

fn date(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(year, month, day)
}

/// The `nth` occurrence of `weekday` in a month, 1-based.
fn nth_weekday(year: i32, month: u32, weekday: Weekday, nth: u32) -> Option<NaiveDate> {
    let first = date(year, month, 1)?;
    let offset = (7 + weekday.num_days_from_monday() - first.weekday().num_days_from_monday()) % 7;
    first.checked_add_signed(Duration::days(i64::from(offset + (nth - 1) * 7)))
}

/// The last occurrence of `weekday` in a month.
fn last_weekday(year: i32, month: u32, weekday: Weekday) -> Option<NaiveDate> {
    let next_month = if month == 12 {
        date(year + 1, 1, 1)?
    } else {
        date(year, month + 1, 1)?
    };
    let mut candidate = next_month.pred_opt()?;
    while candidate.weekday() != weekday {
        candidate = candidate.pred_opt()?;
    }
    Some(candidate)
}

/// Easter Sunday, by the anonymous Gregorian computus.
///
/// Needed because Good Friday is the one NYSE holiday with no fixed date.
pub fn easter_sunday(year: i32) -> Option<NaiveDate> {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = ((h + l - 7 * m + 114) % 31) + 1;

    date(year, month as u32, day as u32)
}

// ------------------------------------------------------------ United States

/// NYSE observance: a Saturday holiday moves to the preceding Friday and a
/// Sunday holiday to the following Monday.
///
/// New Year's Day is the documented exception — the exchange does not close on
/// December 31 for a Saturday January 1 — and is handled by its caller.
fn observed(day: NaiveDate) -> Option<NaiveDate> {
    match day.weekday() {
        Weekday::Sat => day.pred_opt(),
        Weekday::Sun => day.succ_opt(),
        _ => Some(day),
    }
}

/// Every NYSE / NASDAQ holiday in `year`.
pub fn united_states_holidays(year: i32) -> Vec<Holiday> {
    let mut holidays = Vec::with_capacity(12);
    let mut push = |value: Option<NaiveDate>, en: &'static str, ja: &'static str| {
        if let Some(day) = value {
            holidays.push(Holiday::new(day, en, ja));
        }
    };

    // New Year's Day never shifts backward into the previous year, so a
    // Saturday January 1 simply is not observed.
    let new_year = date(year, 1, 1);
    match new_year.map(|day| day.weekday()) {
        Some(Weekday::Sat) => {}
        Some(Weekday::Sun) => push(
            new_year.and_then(|day| day.succ_opt()),
            "New Year's Day (observed)",
            "元日（振替）",
        ),
        _ => push(new_year, "New Year's Day", "元日"),
    }

    push(
        nth_weekday(year, 1, Weekday::Mon, 3),
        "Martin Luther King Jr. Day",
        "キング牧師記念日",
    );
    push(
        nth_weekday(year, 2, Weekday::Mon, 3),
        "Washington's Birthday",
        "ワシントン誕生日",
    );
    push(
        easter_sunday(year).and_then(|day| day.checked_sub_signed(Duration::days(2))),
        "Good Friday",
        "聖金曜日",
    );
    push(
        last_weekday(year, 5, Weekday::Mon),
        "Memorial Day",
        "戦没者追悼記念日",
    );

    // Juneteenth became a market holiday in 2022.
    if year >= 2022 {
        push(
            date(year, 6, 19).and_then(observed),
            "Juneteenth",
            "ジューンティーンス",
        );
    }

    push(
        date(year, 7, 4).and_then(observed),
        "Independence Day",
        "独立記念日",
    );
    push(
        nth_weekday(year, 9, Weekday::Mon, 1),
        "Labor Day",
        "レイバーデー",
    );
    push(
        nth_weekday(year, 11, Weekday::Thu, 4),
        "Thanksgiving Day",
        "感謝祭",
    );
    push(
        date(year, 12, 25).and_then(observed),
        "Christmas Day",
        "クリスマス",
    );

    holidays.sort_by_key(|holiday| holiday.date);
    holidays
}

/// NYSE early closes (13:00 ET) in `year`.
///
/// The exchange publishes these annually; the rules below reproduce the
/// recurring ones. One-off closures are not modelled.
pub fn united_states_early_closes(year: i32) -> Vec<EarlyClose> {
    let holidays = united_states_holidays(year);
    let is_holiday = |day: NaiveDate| holidays.iter().any(|holiday| holiday.date == day);
    let is_weekday = |day: NaiveDate| !matches!(day.weekday(), Weekday::Sat | Weekday::Sun);

    let mut closes = Vec::new();

    // July 3, when it is itself a trading day.
    if let Some(july_third) = date(year, 7, 3) {
        if is_weekday(july_third) && !is_holiday(july_third) {
            closes.push(EarlyClose {
                date: july_third,
                reason_en: "Day before Independence Day",
                reason_ja: "独立記念日前日",
            });
        }
    }

    // The Friday after Thanksgiving.
    if let Some(friday) = nth_weekday(year, 11, Weekday::Thu, 4).and_then(|day| day.succ_opt()) {
        closes.push(EarlyClose {
            date: friday,
            reason_en: "Day after Thanksgiving",
            reason_ja: "感謝祭翌日",
        });
    }

    // Christmas Eve, when it is a trading day.
    if let Some(christmas_eve) = date(year, 12, 24) {
        if is_weekday(christmas_eve) && !is_holiday(christmas_eve) {
            closes.push(EarlyClose {
                date: christmas_eve,
                reason_en: "Christmas Eve",
                reason_ja: "クリスマスイブ",
            });
        }
    }

    closes.sort_by_key(|close| close.date);
    closes
}

// -------------------------------------------------------------------- Japan

/// 春分の日. Approximation valid for 1980–2099, which is the range the
/// published formula covers.
fn vernal_equinox(year: i32) -> Option<NaiveDate> {
    if !(1980..=2099).contains(&year) {
        return None;
    }
    let day = (20.8431 + 0.242194 * f64::from(year - 1980)).floor() as i32 - (year - 1980) / 4;
    date(year, 3, day as u32)
}

/// 秋分の日. Same validity range as [`vernal_equinox`].
fn autumnal_equinox(year: i32) -> Option<NaiveDate> {
    if !(1980..=2099).contains(&year) {
        return None;
    }
    let day = (23.2488 + 0.242194 * f64::from(year - 1980)).floor() as i32 - (year - 1980) / 4;
    date(year, 9, day as u32)
}

/// The statutory 国民の祝日 for `year`, before substitution rules.
fn japan_statutory_holidays(year: i32) -> Vec<Holiday> {
    let mut holidays = Vec::with_capacity(18);
    let mut push = |value: Option<NaiveDate>, en: &'static str, ja: &'static str| {
        if let Some(day) = value {
            holidays.push(Holiday::new(day, en, ja));
        }
    };

    push(date(year, 1, 1), "New Year's Day", "元日");
    push(
        nth_weekday(year, 1, Weekday::Mon, 2),
        "Coming of Age Day",
        "成人の日",
    );
    push(date(year, 2, 11), "National Foundation Day", "建国記念の日");

    // The Emperor's Birthday moved to February 23 with the 2019 accession.
    if year >= 2020 {
        push(date(year, 2, 23), "Emperor's Birthday", "天皇誕生日");
    }

    push(vernal_equinox(year), "Vernal Equinox Day", "春分の日");
    push(date(year, 4, 29), "Showa Day", "昭和の日");
    push(date(year, 5, 3), "Constitution Memorial Day", "憲法記念日");
    push(date(year, 5, 4), "Greenery Day", "みどりの日");
    push(date(year, 5, 5), "Children's Day", "こどもの日");

    // Marine Day and Sports Day were relocated in 2020 and 2021 for the Tokyo
    // Olympics, so those two years get their actual dates.
    match year {
        2020 => {
            push(date(year, 7, 23), "Marine Day", "海の日");
            push(date(year, 7, 24), "Sports Day", "スポーツの日");
            push(date(year, 8, 10), "Mountain Day", "山の日");
        }
        2021 => {
            push(date(year, 7, 22), "Marine Day", "海の日");
            push(date(year, 7, 23), "Sports Day", "スポーツの日");
            push(date(year, 8, 8), "Mountain Day", "山の日");
        }
        _ => {
            push(
                nth_weekday(year, 7, Weekday::Mon, 3),
                "Marine Day",
                "海の日",
            );
            if year >= 2016 {
                push(date(year, 8, 11), "Mountain Day", "山の日");
            }
            push(
                nth_weekday(year, 10, Weekday::Mon, 2),
                "Sports Day",
                "スポーツの日",
            );
        }
    }

    push(
        nth_weekday(year, 9, Weekday::Mon, 3),
        "Respect for the Aged Day",
        "敬老の日",
    );
    push(autumnal_equinox(year), "Autumnal Equinox Day", "秋分の日");
    push(date(year, 11, 3), "Culture Day", "文化の日");
    push(date(year, 11, 23), "Labor Thanksgiving Day", "勤労感謝の日");

    holidays.sort_by_key(|holiday| holiday.date);
    holidays
}

/// Japan's public holidays including 振替休日 and 国民の休日.
pub fn japan_holidays(year: i32) -> Vec<Holiday> {
    let mut holidays = japan_statutory_holidays(year);

    // 振替休日: a holiday falling on Sunday pushes a substitute onto the next
    // day that is not already a holiday.
    let mut substitutes = Vec::new();
    for holiday in &holidays {
        if holiday.date.weekday() != Weekday::Sun {
            continue;
        }
        let mut candidate = holiday.date.succ_opt();
        while let Some(day) = candidate {
            let taken = holidays.iter().any(|other| other.date == day)
                || substitutes
                    .iter()
                    .any(|other: &Holiday| other.date == day);
            if !taken {
                substitutes.push(Holiday::new(day, "Substitute Holiday", "振替休日"));
                break;
            }
            candidate = day.succ_opt();
        }
    }
    holidays.extend(substitutes);
    holidays.sort_by_key(|holiday| holiday.date);

    // 国民の休日: a single ordinary weekday sandwiched between two holidays
    // becomes a holiday itself. In practice this only fires in September, when
    // Respect for the Aged Day lands two days before the equinox.
    let mut bridges = Vec::new();
    for window in holidays.windows(2) {
        let gap = (window[1].date - window[0].date).num_days();
        if gap != 2 {
            continue;
        }
        let Some(middle) = window[0].date.succ_opt() else {
            continue;
        };
        if !matches!(middle.weekday(), Weekday::Sun) {
            bridges.push(Holiday::new(middle, "Citizens' Holiday", "国民の休日"));
        }
    }
    holidays.extend(bridges);

    holidays.sort_by_key(|holiday| holiday.date);
    holidays.dedup_by_key(|holiday| holiday.date);
    holidays
}

/// TSE non-trading days: the public holidays plus the year-end closure.
///
/// The exchange shuts from December 31 through January 3; January 1 is already
/// a public holiday, so this adds the other three days.
pub fn tokyo_exchange_holidays(year: i32) -> Vec<Holiday> {
    let mut holidays = japan_holidays(year);

    for (month, day) in [(12, 31), (1, 2), (1, 3)] {
        if let Some(closure) = date(year, month, day) {
            if !holidays.iter().any(|holiday| holiday.date == closure) {
                holidays.push(Holiday::new(
                    closure,
                    "Exchange Holiday (year-end)",
                    "年末年始休業",
                ));
            }
        }
    }

    holidays.sort_by_key(|holiday| holiday.date);
    holidays
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("valid date")
    }

    fn contains(holidays: &[Holiday], target: NaiveDate) -> bool {
        holidays.iter().any(|holiday| holiday.date == target)
    }

    // ------------------------------------------------------------- helpers

    #[test]
    fn nth_weekday_finds_the_right_day() {
        // 2026-01-19 is the third Monday of January 2026.
        assert_eq!(
            nth_weekday(2026, 1, Weekday::Mon, 3),
            Some(day(2026, 1, 19))
        );
        // 2026-11-26 is the fourth Thursday of November 2026.
        assert_eq!(
            nth_weekday(2026, 11, Weekday::Thu, 4),
            Some(day(2026, 11, 26))
        );
    }

    #[test]
    fn last_weekday_finds_the_final_occurrence() {
        // Memorial Day 2026 is May 25.
        assert_eq!(last_weekday(2026, 5, Weekday::Mon), Some(day(2026, 5, 25)));
    }

    #[test]
    fn easter_matches_known_dates() {
        // Published Easter Sundays.
        assert_eq!(easter_sunday(2024), Some(day(2024, 3, 31)));
        assert_eq!(easter_sunday(2025), Some(day(2025, 4, 20)));
        assert_eq!(easter_sunday(2026), Some(day(2026, 4, 5)));
        assert_eq!(easter_sunday(2027), Some(day(2027, 3, 28)));
    }

    // ------------------------------------------------------------------ US

    #[test]
    fn us_calendar_has_the_expected_holidays() {
        let holidays = united_states_holidays(2026);
        // Ten holidays since Juneteenth was added.
        assert_eq!(holidays.len(), 10, "{holidays:#?}");

        assert!(contains(&holidays, day(2026, 1, 1))); // New Year's Day
        assert!(contains(&holidays, day(2026, 1, 19))); // MLK Day
        assert!(contains(&holidays, day(2026, 2, 16))); // Washington's Birthday
        assert!(contains(&holidays, day(2026, 4, 3))); // Good Friday
        assert!(contains(&holidays, day(2026, 5, 25))); // Memorial Day
        assert!(contains(&holidays, day(2026, 6, 19))); // Juneteenth
        assert!(contains(&holidays, day(2026, 7, 3))); // July 4 observed (Sat)
        assert!(contains(&holidays, day(2026, 9, 7))); // Labor Day
        assert!(contains(&holidays, day(2026, 11, 26))); // Thanksgiving
        assert!(contains(&holidays, day(2026, 12, 25))); // Christmas
    }

    #[test]
    fn saturday_holidays_are_observed_on_friday() {
        // July 4, 2026 is a Saturday, so the market closes Friday July 3.
        let holidays = united_states_holidays(2026);
        assert!(contains(&holidays, day(2026, 7, 3)));
        assert!(!contains(&holidays, day(2026, 7, 4)));
    }

    #[test]
    fn sunday_holidays_are_observed_on_monday() {
        // Christmas 2022 fell on a Sunday; the market closed Monday the 26th.
        let holidays = united_states_holidays(2022);
        assert!(contains(&holidays, day(2022, 12, 26)));
    }

    #[test]
    fn a_saturday_new_year_is_not_observed() {
        // January 1, 2022 was a Saturday. The NYSE did not close on
        // December 31, 2021 for it, unlike every other holiday.
        let holidays = united_states_holidays(2022);
        assert!(!contains(&holidays, day(2021, 12, 31)));
        assert!(!contains(&holidays, day(2022, 1, 1)));
    }

    #[test]
    fn juneteenth_only_exists_from_2022() {
        assert!(!contains(&united_states_holidays(2021), day(2021, 6, 18)));
        assert!(contains(&united_states_holidays(2023), day(2023, 6, 19)));
    }

    #[test]
    fn early_closes_cover_the_recurring_days() {
        let closes = united_states_early_closes(2025);
        let dates: Vec<NaiveDate> = closes.iter().map(|close| close.date).collect();

        assert!(dates.contains(&day(2025, 7, 3)), "{dates:?}");
        assert!(dates.contains(&day(2025, 11, 28)), "{dates:?}");
        assert!(dates.contains(&day(2025, 12, 24)), "{dates:?}");
    }

    #[test]
    fn no_early_close_when_the_day_is_already_a_holiday() {
        // July 3, 2026 is the observed Independence Day, so it is closed
        // outright rather than closing early.
        let closes = united_states_early_closes(2026);
        assert!(!closes.iter().any(|close| close.date == day(2026, 7, 3)));
    }

    // --------------------------------------------------------------- Japan

    #[test]
    fn equinoxes_match_published_dates() {
        assert_eq!(vernal_equinox(2024), Some(day(2024, 3, 20)));
        assert_eq!(vernal_equinox(2025), Some(day(2025, 3, 20)));
        assert_eq!(vernal_equinox(2026), Some(day(2026, 3, 20)));
        assert_eq!(autumnal_equinox(2024), Some(day(2024, 9, 22)));
        assert_eq!(autumnal_equinox(2025), Some(day(2025, 9, 23)));
        assert_eq!(autumnal_equinox(2026), Some(day(2026, 9, 23)));
    }

    #[test]
    fn equinox_formula_refuses_years_it_cannot_cover() {
        assert_eq!(vernal_equinox(1900), None);
        assert_eq!(autumnal_equinox(2200), None);
    }

    #[test]
    fn japan_has_golden_week() {
        let holidays = japan_holidays(2026);
        for target in [
            day(2026, 4, 29),
            day(2026, 5, 3),
            day(2026, 5, 4),
            day(2026, 5, 5),
        ] {
            assert!(contains(&holidays, target), "missing {target}");
        }
    }

    #[test]
    fn substitute_holiday_follows_a_sunday_holiday() {
        // Constitution Memorial Day 2026 (May 3) is a Sunday. May 4 and 5 are
        // already holidays, so the substitute lands on May 6.
        let holidays = japan_holidays(2026);
        assert_eq!(day(2026, 5, 3).weekday(), Weekday::Sun);
        assert!(contains(&holidays, day(2026, 5, 6)));
        assert_eq!(
            holidays
                .iter()
                .find(|holiday| holiday.date == day(2026, 5, 6))
                .map(|holiday| holiday.name_ja),
            Some("振替休日")
        );
    }

    #[test]
    fn citizens_holiday_bridges_two_september_holidays() {
        // 2026: Respect for the Aged Day is Sept 21 and the equinox Sept 23,
        // so Sept 22 becomes 国民の休日.
        let holidays = japan_holidays(2026);
        assert!(contains(&holidays, day(2026, 9, 21)));
        assert!(contains(&holidays, day(2026, 9, 23)));
        assert!(contains(&holidays, day(2026, 9, 22)));
        assert_eq!(
            holidays
                .iter()
                .find(|holiday| holiday.date == day(2026, 9, 22))
                .map(|holiday| holiday.name_ja),
            Some("国民の休日")
        );
    }

    #[test]
    fn olympic_years_use_their_relocated_holidays() {
        let holidays_2021 = japan_holidays(2021);
        // Marine Day moved to July 22 for the Tokyo Olympics.
        assert!(contains(&holidays_2021, day(2021, 7, 22)));
        // It was not also observed on the usual third Monday.
        assert!(!contains(&holidays_2021, day(2021, 7, 19)));
    }

    #[test]
    fn emperors_birthday_only_exists_from_2020() {
        assert!(!contains(&japan_holidays(2018), day(2018, 2, 23)));
        assert!(contains(&japan_holidays(2026), day(2026, 2, 23)));
    }

    #[test]
    fn tse_closes_over_the_new_year() {
        let holidays = tokyo_exchange_holidays(2026);
        for target in [
            day(2026, 1, 1),
            day(2026, 1, 2),
            day(2026, 1, 3),
            day(2026, 12, 31),
        ] {
            assert!(contains(&holidays, target), "missing {target}");
        }
    }

    #[test]
    fn no_holiday_list_contains_duplicates() {
        for year in 2020..=2035 {
            for holidays in [
                united_states_holidays(year),
                japan_holidays(year),
                tokyo_exchange_holidays(year),
            ] {
                let mut dates: Vec<NaiveDate> =
                    holidays.iter().map(|holiday| holiday.date).collect();
                let before = dates.len();
                dates.dedup();
                assert_eq!(before, dates.len(), "duplicate holiday in {year}");
            }
        }
    }

    #[test]
    fn calendars_stay_sane_across_many_years() {
        for year in 2020..=2050 {
            let us = united_states_holidays(year);
            assert!(
                (9..=11).contains(&us.len()),
                "{year} produced {} US holidays",
                us.len()
            );

            let jp = tokyo_exchange_holidays(year);
            assert!(
                (18..=25).contains(&jp.len()),
                "{year} produced {} TSE holidays",
                jp.len()
            );
        }
    }
}
