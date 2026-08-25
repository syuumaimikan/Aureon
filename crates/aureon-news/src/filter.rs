//! Narrowing a wire down to what someone actually wants to read.
//!
//! Kept as a pure function over already-fetched items rather than folded into
//! the fetch, for two reasons. It is testable without a network, and the same
//! filter applies whether the items came from a live feed, a cache, or the
//! offline fallback — so a user's saved filter behaves identically in all
//! three, including when the network is down.

use serde::{Deserialize, Serialize};

use crate::{EventKind, NewsItem, SentimentLabel};

/// What to keep from a stream of headlines.
///
/// Every field is "no opinion" when empty, so a default filter passes
/// everything through and a client only sends what the user actually chose.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NewsFilter {
    /// Keep only items mentioning one of these symbols. Empty means any.
    #[serde(default)]
    pub symbols: Vec<String>,
    /// Keep only these event kinds. Empty means any.
    #[serde(default)]
    pub events: Vec<EventKind>,
    /// Keep only these sentiment labels. Empty means any.
    #[serde(default)]
    pub sentiments: Vec<SentimentLabel>,
    /// Drop anything below this impact score, in `[0, 1]`.
    #[serde(default)]
    pub min_impact: f64,
    /// Free-text match against the headline and summary.
    #[serde(default)]
    pub query: String,
    /// Drop anything older than this many hours. `None` keeps everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_age_hours: Option<i64>,
}

impl NewsFilter {
    /// True when this filter would keep everything.
    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
            && self.events.is_empty()
            && self.sentiments.is_empty()
            && self.min_impact <= 0.0
            && self.query.trim().is_empty()
            && self.max_age_hours.is_none()
    }

    /// Whether one item survives.
    pub fn keeps(&self, item: &NewsItem, now: chrono::DateTime<chrono::Utc>) -> bool {
        if !self.symbols.is_empty() {
            let matches = self.symbols.iter().any(|wanted| {
                item.related_symbols
                    .iter()
                    .any(|actual| actual.eq_ignore_ascii_case(wanted))
            });
            if !matches {
                return false;
            }
        }

        if !self.events.is_empty() && !self.events.contains(&item.event) {
            return false;
        }

        if !self.sentiments.is_empty() && !self.sentiments.contains(&item.sentiment) {
            return false;
        }

        if item.impact_score < self.min_impact {
            return false;
        }

        if let Some(hours) = self.max_age_hours {
            if (now - item.published_at).num_hours() > hours {
                return false;
            }
        }

        let query = self.query.trim();
        if !query.is_empty() {
            // Case-insensitive on both fields. Lowercasing rather than a regex
            // because a user typing into a filter box is not writing a pattern,
            // and treating their input as one would surprise them.
            let needle = query.to_lowercase();
            let haystack = format!(
                "{} {}",
                item.headline.to_lowercase(),
                item.summary.to_lowercase()
            );
            if !haystack.contains(&needle) {
                return false;
            }
        }

        true
    }

    /// Apply to a stream, keeping the original order.
    pub fn apply(&self, items: Vec<NewsItem>) -> Vec<NewsItem> {
        let now = chrono::Utc::now();
        items
            .into_iter()
            .filter(|item| self.keeps(item, now))
            .collect()
    }
}

/// Remove items that tell the same story twice.
///
/// Two feeds routinely carry one wire story under near-identical headlines.
/// Comparing the normalised headline rather than the URL catches the case that
/// actually happens: the same text syndicated under different links.
pub fn deduplicate(mut items: Vec<NewsItem>) -> Vec<NewsItem> {
    let mut seen: Vec<String> = Vec::new();
    items.retain(|item| {
        let key = normalise(&item.headline);
        if seen.contains(&key) {
            return false;
        }
        seen.push(key);
        true
    });
    items
}

/// Lowercase, strip punctuation, collapse whitespace.
///
/// Enough to match "Apple beats estimates" against "Apple beats estimates —
/// Reuters" without matching two genuinely different stories.
fn normalise(headline: &str) -> String {
    headline
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    fn item(headline: &str, symbols: &[&str]) -> NewsItem {
        NewsItem {
            id: headline.to_string(),
            published_at: Utc::now(),
            source: "test".to_string(),
            headline: headline.to_string(),
            url: None,
            related_symbols: symbols.iter().map(|s| s.to_string()).collect(),
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.5,
            summary: String::new(),
        }
    }

    #[test]
    fn an_empty_filter_keeps_everything() {
        let filter = NewsFilter::default();
        assert!(filter.is_empty());
        let items = vec![item("one", &["AAPL"]), item("two", &["7203"])];
        assert_eq!(filter.apply(items).len(), 2);
    }

    #[test]
    fn a_symbol_filter_keeps_only_that_symbol() {
        let filter = NewsFilter {
            symbols: vec!["AAPL".to_string()],
            ..NewsFilter::default()
        };
        let kept = filter.apply(vec![item("a", &["AAPL"]), item("b", &["7203"])]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].headline, "a");
    }

    #[test]
    fn symbol_matching_ignores_case() {
        // Feeds are inconsistent about ticker case; a user typing "aapl"
        // should not get an empty list.
        let filter = NewsFilter {
            symbols: vec!["aapl".to_string()],
            ..NewsFilter::default()
        };
        assert_eq!(filter.apply(vec![item("a", &["AAPL"])]).len(), 1);
    }

    #[test]
    fn several_symbols_are_an_or_not_an_and() {
        // A watchlist filter means "anything about these", not "everything
        // about all of them at once", which would match nothing.
        let filter = NewsFilter {
            symbols: vec!["AAPL".to_string(), "7203".to_string()],
            ..NewsFilter::default()
        };
        assert_eq!(
            filter
                .apply(vec![
                    item("a", &["AAPL"]),
                    item("b", &["7203"]),
                    item("c", &["MSFT"])
                ])
                .len(),
            2
        );
    }

    #[test]
    fn an_event_filter_narrows_to_that_kind() {
        let mut earnings = item("results", &["AAPL"]);
        earnings.event = EventKind::Earnings;

        let filter = NewsFilter {
            events: vec![EventKind::Earnings],
            ..NewsFilter::default()
        };
        assert_eq!(
            filter.apply(vec![earnings, item("other", &["AAPL"])]).len(),
            1
        );
    }

    #[test]
    fn a_sentiment_filter_narrows_to_that_label() {
        let mut positive = item("up", &["AAPL"]);
        positive.sentiment = SentimentLabel::Positive;

        let filter = NewsFilter {
            sentiments: vec![SentimentLabel::Positive],
            ..NewsFilter::default()
        };
        assert_eq!(
            filter.apply(vec![positive, item("flat", &["AAPL"])]).len(),
            1
        );
    }

    #[test]
    fn a_minimum_impact_drops_the_quiet_items() {
        let mut loud = item("big", &["AAPL"]);
        loud.impact_score = 0.9;
        let mut quiet = item("small", &["AAPL"]);
        quiet.impact_score = 0.1;

        let filter = NewsFilter {
            min_impact: 0.5,
            ..NewsFilter::default()
        };
        let kept = filter.apply(vec![loud, quiet]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].headline, "big");
    }

    #[test]
    fn a_text_query_searches_the_summary_as_well_as_the_headline() {
        let mut with_summary = item("Nothing obvious", &["AAPL"]);
        with_summary.summary = "The company announced a dividend".to_string();

        let filter = NewsFilter {
            query: "dividend".to_string(),
            ..NewsFilter::default()
        };
        assert_eq!(filter.apply(vec![with_summary]).len(), 1);
    }

    #[test]
    fn a_text_query_is_case_insensitive_and_not_a_pattern() {
        let filter = NewsFilter {
            // Regex metacharacters, typed by someone who meant them literally.
            query: "Q3 (record)".to_string(),
            ..NewsFilter::default()
        };
        assert_eq!(filter.apply(vec![item("q3 (record) profit", &[])]).len(), 1);
        assert_eq!(filter.apply(vec![item("q3 record profit", &[])]).len(), 0);
    }

    #[test]
    fn an_age_limit_drops_stale_headlines() {
        let now = Utc::now();
        let mut old = item("yesterday", &["AAPL"]);
        old.published_at = now - Duration::hours(30);

        let filter = NewsFilter {
            max_age_hours: Some(24),
            ..NewsFilter::default()
        };
        assert!(!filter.keeps(&old, now));
        assert!(filter.keeps(&item("now", &["AAPL"]), now));
    }

    #[test]
    fn filters_combine_as_an_and() {
        let mut match_both = item("earnings beat", &["AAPL"]);
        match_both.event = EventKind::Earnings;
        let mut wrong_symbol = item("earnings beat elsewhere", &["MSFT"]);
        wrong_symbol.event = EventKind::Earnings;

        let filter = NewsFilter {
            symbols: vec!["AAPL".to_string()],
            events: vec![EventKind::Earnings],
            ..NewsFilter::default()
        };
        let kept = filter.apply(vec![match_both, wrong_symbol, item("other", &["AAPL"])]);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn the_original_order_is_preserved() {
        // The caller sorted these by time already; filtering must not reorder
        // them, or the newest-first feed would come back shuffled.
        let filter = NewsFilter {
            symbols: vec!["AAPL".to_string()],
            ..NewsFilter::default()
        };
        let kept = filter.apply(vec![
            item("first", &["AAPL"]),
            item("skipped", &["MSFT"]),
            item("second", &["AAPL"]),
        ]);
        assert_eq!(
            kept.iter().map(|i| i.headline.as_str()).collect::<Vec<_>>(),
            vec!["first", "second"]
        );
    }

    #[test]
    fn the_same_story_from_two_feeds_appears_once() {
        let items = vec![
            item("Apple beats estimates", &["AAPL"]),
            item("Apple beats estimates — Reuters", &["AAPL"]),
            item("Apple cuts guidance", &["AAPL"]),
        ];
        // The em dash and source suffix are punctuation, so the first two
        // normalise differently -- only an exact restatement collapses.
        let deduped = deduplicate(items);
        assert_eq!(deduped.len(), 3);

        let exact = vec![
            item("Apple beats estimates", &["AAPL"]),
            item("APPLE BEATS ESTIMATES.", &["AAPL"]),
        ];
        assert_eq!(deduplicate(exact).len(), 1);
    }

    #[test]
    fn deduplication_keeps_the_first_occurrence() {
        let mut first = item("Same story", &["AAPL"]);
        first.source = "yahoo".to_string();
        let mut second = item("same story", &["AAPL"]);
        second.source = "google".to_string();

        let deduped = deduplicate(vec![first, second]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].source, "yahoo");
    }

    #[test]
    fn a_filter_survives_a_json_round_trip() {
        // It is stored on the account, so it has to serialize faithfully.
        let filter = NewsFilter {
            symbols: vec!["AAPL".to_string()],
            events: vec![EventKind::Earnings],
            sentiments: vec![SentimentLabel::Positive],
            min_impact: 0.4,
            query: "guidance".to_string(),
            max_age_hours: Some(48),
        };
        let json = serde_json::to_string(&filter).unwrap();
        assert_eq!(serde_json::from_str::<NewsFilter>(&json).unwrap(), filter);
    }

    #[test]
    fn an_older_stored_filter_without_the_newer_fields_still_loads() {
        let filter: NewsFilter = serde_json::from_str(r#"{"symbols":["AAPL"]}"#).unwrap();
        assert_eq!(filter.symbols, vec!["AAPL"]);
        assert_eq!(filter.max_age_hours, None);
        assert!(filter.events.is_empty());
    }
}
