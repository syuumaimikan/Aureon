//! Heuristic news intelligence: event extraction, sentiment, and asset impact.
//!
//! This is not an LLM. Headlines are scored with explicit rules so the
//! explanation path stays auditable. Swap `NewsProvider` when a licensed
//! vendor feed is connected.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentimentLabel {
    Positive,
    Neutral,
    Negative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Earnings,
    Macro,
    Regulation,
    Geopolitics,
    Product,
    Flow,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsItem {
    pub id: String,
    pub published_at: DateTime<Utc>,
    pub source: String,
    pub headline: String,
    pub related_symbols: Vec<String>,
    pub sentiment: SentimentLabel,
    pub sentiment_score: f64,
    pub event: EventKind,
    pub impact_score: f64,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetNewsImpact {
    pub symbol: String,
    pub net_sentiment: f64,
    pub impact_score: f64,
    pub item_count: usize,
    pub dominant_event: EventKind,
    pub bias: SentimentLabel,
    pub rationale: String,
}

pub trait NewsProvider: Send + Sync {
    fn latest(&self, limit: usize) -> Vec<NewsItem>;
}

pub struct MockNewsProvider;

impl NewsProvider for MockNewsProvider {
    fn latest(&self, limit: usize) -> Vec<NewsItem> {
        sample_feed().into_iter().take(limit.max(1)).collect()
    }
}

pub struct NewsIntelligence;

impl NewsIntelligence {
    pub fn analyze_headline(headline: &str, symbols: &[String]) -> (SentimentLabel, f64, EventKind) {
        let text = headline.to_ascii_lowercase();
        let event = classify_event(&text);
        let mut score: f64 = 0.0;

        for token in [
            ("surge", 0.35),
            ("rally", 0.30),
            ("beat", 0.28),
            ("record", 0.22),
            ("approval", 0.20),
            ("growth", 0.18),
            ("upgrade", 0.18),
        ] {
            if text.contains(token.0) {
                score += token.1;
            }
        }
        for token in [
            ("crash", -0.40),
            ("plunge", -0.35),
            ("miss", -0.28),
            ("ban", -0.26),
            ("lawsuit", -0.22),
            ("downgrade", -0.20),
            ("recession", -0.24),
            ("panic", -0.30),
        ] {
            if text.contains(token.0) {
                score += token.1;
            }
        }

        if !symbols.is_empty() && symbols.iter().any(|symbol| {
            text.contains(&symbol.to_ascii_lowercase())
        }) {
            score *= 1.1;
        }

        let score = score.clamp(-1.0, 1.0);
        let sentiment = if score > 0.08 {
            SentimentLabel::Positive
        } else if score < -0.08 {
            SentimentLabel::Negative
        } else {
            SentimentLabel::Neutral
        };

        (sentiment, score, event)
    }

    pub fn enrich(mut item: NewsItem) -> NewsItem {
        let (sentiment, score, event) = Self::analyze_headline(&item.headline, &item.related_symbols);
        item.sentiment = sentiment;
        item.sentiment_score = score;
        item.event = event;
        item.impact_score = score.abs().clamp(0.0, 1.0);
        item.summary = format!(
            "{:?} event with {sentiment:?} sentiment ({score:.2})",
            item.event
        );
        item
    }

    pub fn impact_for_symbol(items: &[NewsItem], symbol: &str) -> AssetNewsImpact {
        let symbol_upper = symbol.to_ascii_uppercase();
        let related: Vec<&NewsItem> = items
            .iter()
            .filter(|item| {
                item.related_symbols
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(&symbol_upper))
            })
            .collect();

        if related.is_empty() {
            return AssetNewsImpact {
                symbol: symbol_upper,
                net_sentiment: 0.0,
                impact_score: 0.0,
                item_count: 0,
                dominant_event: EventKind::Unknown,
                bias: SentimentLabel::Neutral,
                rationale: "no recent news mapped to this asset".to_string(),
            };
        }

        let net_sentiment = related.iter().map(|item| item.sentiment_score).sum::<f64>()
            / related.len() as f64;
        let impact_score = related
            .iter()
            .map(|item| item.impact_score)
            .fold(0.0, f64::max);
        let dominant_event = related
            .iter()
            .max_by(|a, b| {
                a.impact_score
                    .partial_cmp(&b.impact_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|item| item.event)
            .unwrap_or(EventKind::Unknown);
        let bias = if net_sentiment > 0.08 {
            SentimentLabel::Positive
        } else if net_sentiment < -0.08 {
            SentimentLabel::Negative
        } else {
            SentimentLabel::Neutral
        };

        AssetNewsImpact {
            symbol: symbol_upper,
            net_sentiment,
            impact_score,
            item_count: related.len(),
            dominant_event,
            bias,
            rationale: format!(
                "{} related headlines; dominant {:?} with net sentiment {:.2}",
                related.len(),
                dominant_event,
                net_sentiment
            ),
        }
    }

    pub fn briefing(limit: usize) -> Vec<NewsItem> {
        MockNewsProvider
            .latest(limit)
            .into_iter()
            .map(Self::enrich)
            .collect()
    }
}

pub fn news_subsystem_ready() -> bool {
    true
}

fn classify_event(text: &str) -> EventKind {
    if text.contains("earnings") || text.contains("eps") || text.contains("revenue") {
        EventKind::Earnings
    } else if text.contains("fed") || text.contains("inflation") || text.contains("rate") {
        EventKind::Macro
    } else if text.contains("sec") || text.contains("ban") || text.contains("regulation") {
        EventKind::Regulation
    } else if text.contains("war") || text.contains("sanction") || text.contains("geopolit") {
        EventKind::Geopolitics
    } else if text.contains("launch") || text.contains("product") || text.contains("upgrade") {
        EventKind::Product
    } else if text.contains("etf") || text.contains("inflow") || text.contains("outflow") {
        EventKind::Flow
    } else {
        EventKind::Unknown
    }
}

fn sample_feed() -> Vec<NewsItem> {
    let now = Utc::now();
    vec![
        NewsItem {
            id: "n-1".to_string(),
            published_at: now - Duration::minutes(18),
            source: "mock-wire".to_string(),
            headline: "Bitcoin ETF inflows surge as risk appetite returns".to_string(),
            related_symbols: vec!["BTCUSD".to_string(), "BTC-USD".to_string()],
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.0,
            summary: String::new(),
        },
        NewsItem {
            id: "n-2".to_string(),
            published_at: now - Duration::minutes(41),
            source: "mock-wire".to_string(),
            headline: "Apple beats earnings estimates on services growth".to_string(),
            related_symbols: vec!["AAPL".to_string()],
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.0,
            summary: String::new(),
        },
        NewsItem {
            id: "n-3".to_string(),
            published_at: now - Duration::hours(2),
            source: "mock-wire".to_string(),
            headline: "Toyota faces lawsuit after production miss in Japan".to_string(),
            related_symbols: vec!["7203".to_string()],
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.0,
            summary: String::new(),
        },
        NewsItem {
            id: "n-4".to_string(),
            published_at: now - Duration::hours(3),
            source: "mock-wire".to_string(),
            headline: "Fed officials signal patience as inflation cools".to_string(),
            related_symbols: vec!["SPY".to_string(), "QQQ".to_string()],
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.0,
            summary: String::new(),
        },
        NewsItem {
            id: "n-5".to_string(),
            published_at: now - Duration::hours(5),
            source: "mock-wire".to_string(),
            headline: "SEC regulation review weighs on crypto risk appetite".to_string(),
            related_symbols: vec!["BTCUSD".to_string(), "ETHUSD".to_string()],
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.0,
            summary: String::new(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_positive_headline() {
        let (sentiment, score, event) = NewsIntelligence::analyze_headline(
            "Bitcoin ETF inflows surge",
            &["BTCUSD".to_string()],
        );
        assert_eq!(sentiment, SentimentLabel::Positive);
        assert!(score > 0.0);
        assert_eq!(event, EventKind::Flow);
    }

    #[test]
    fn maps_asset_impact() {
        let items = NewsIntelligence::briefing(5);
        let impact = NewsIntelligence::impact_for_symbol(&items, "AAPL");
        assert!(impact.item_count >= 1);
        assert_eq!(impact.bias, SentimentLabel::Positive);
    }
}
