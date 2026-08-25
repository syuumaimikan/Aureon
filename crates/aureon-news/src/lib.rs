//! News and social intelligence.
//!
//! Headlines are scored with an explicit lexicon rather than an LLM, so every
//! sentiment number in the UI can be traced back to the words that produced
//! it. The output is *structured context* — a bias, an impact estimate, an
//! event class — that the prediction models consume alongside price. News is
//! never the sole basis for a trading decision.

pub mod article;
pub mod feed;
pub mod filter;
pub mod region;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

pub use feed::{build_pulse, parse_rss, LiveFeedClient, SocialPost, SocialPulse};
pub use filter::{deduplicate, NewsFilter};
pub use region::{region_for_exchange, Region, ALL_REGIONS};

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
    pub url: Option<String>,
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

/// Everything the prediction layer needs to know about a symbol's news flow,
/// collapsed into a few numbers it can actually use as a feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsSignal {
    pub symbol: String,
    /// Blended headline + social sentiment in `[-1, 1]`.
    pub bias: f64,
    /// How much attention this symbol is getting, in `[0, 1]`.
    pub attention: f64,
    /// Confidence in the bias, driven by sample size and source agreement.
    pub confidence: f64,
    pub headline_count: usize,
    pub social_post_count: usize,
    pub dominant_event: EventKind,
    pub label: SentimentLabel,
}

impl NewsSignal {
    pub fn neutral(symbol: &str) -> Self {
        Self {
            symbol: symbol.to_ascii_uppercase(),
            bias: 0.0,
            attention: 0.0,
            confidence: 0.0,
            headline_count: 0,
            social_post_count: 0,
            dominant_event: EventKind::Unknown,
            label: SentimentLabel::Neutral,
        }
    }
}

/// The full picture for one symbol: the articles, the chatter, and the
/// distilled signal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolNewsBriefing {
    pub symbol: String,
    pub generated_at: DateTime<Utc>,
    pub items: Vec<NewsItem>,
    pub social: SocialPulse,
    pub impact: AssetNewsImpact,
    pub signal: NewsSignal,
}

/// Headlines from one region, before they are merged into a single stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionalNews {
    pub region: Region,
    pub items: Vec<NewsItem>,
}

pub trait NewsProvider: Send + Sync {
    fn latest(&self, limit: usize) -> Vec<NewsItem>;
}

/// Offline fallback used by tests and by deployments with no outbound network.
pub struct MockNewsProvider;

impl NewsProvider for MockNewsProvider {
    fn latest(&self, limit: usize) -> Vec<NewsItem> {
        sample_feed().into_iter().take(limit.max(1)).collect()
    }
}

/// Positive tokens and their weights. Japanese entries matter because TSE
/// coverage is overwhelmingly Japanese-language.
const POSITIVE_TOKENS: [(&str, f64); 22] = [
    ("surge", 0.35),
    ("soar", 0.34),
    ("rally", 0.30),
    ("jump", 0.26),
    ("beat", 0.28),
    ("record", 0.22),
    ("approval", 0.20),
    ("growth", 0.18),
    ("upgrade", 0.18),
    ("profit", 0.16),
    ("outperform", 0.22),
    ("buyback", 0.20),
    ("dividend hike", 0.20),
    ("上昇", 0.30),
    ("急騰", 0.35),
    ("最高益", 0.32),
    ("好調", 0.24),
    ("増益", 0.28),
    ("上方修正", 0.32),
    ("増配", 0.22),
    ("黒字", 0.24),
    ("提携", 0.14),
];

/// Negative tokens and their weights.
const NEGATIVE_TOKENS: [(&str, f64); 22] = [
    ("crash", -0.40),
    ("plunge", -0.35),
    ("slump", -0.28),
    ("miss", -0.28),
    ("ban", -0.26),
    ("lawsuit", -0.22),
    ("downgrade", -0.20),
    ("recession", -0.24),
    ("panic", -0.30),
    ("probe", -0.20),
    ("recall", -0.24),
    ("layoff", -0.18),
    ("fraud", -0.34),
    ("下落", -0.30),
    ("急落", -0.35),
    ("赤字", -0.30),
    ("減益", -0.28),
    ("下方修正", -0.32),
    ("不祥事", -0.34),
    ("リコール", -0.24),
    ("提訴", -0.22),
    ("減配", -0.24),
];

pub struct NewsIntelligence;

impl NewsIntelligence {
    /// Score a headline into a sentiment label, a signed score, and an event
    /// class. Matching is case-insensitive for Latin text and literal for
    /// Japanese, which has no case to fold.
    pub fn analyze_headline(
        headline: &str,
        symbols: &[String],
    ) -> (SentimentLabel, f64, EventKind) {
        let text = headline.to_ascii_lowercase();
        let event = classify_event(&text, headline);
        let mut score: f64 = 0.0;

        for (token, weight) in POSITIVE_TOKENS {
            if contains_token(&text, headline, token) {
                score += weight;
            }
        }
        for (token, weight) in NEGATIVE_TOKENS {
            if contains_token(&text, headline, token) {
                score += weight;
            }
        }

        // A headline that names the symbol is more likely to be about it than
        // one that merely mentions the sector, so its score carries more.
        if !symbols.is_empty()
            && symbols
                .iter()
                .any(|symbol| text.contains(&symbol.to_ascii_lowercase()))
        {
            score *= 1.1;
        }

        let score = score.clamp(-1.0, 1.0);
        (label_for(score), score, event)
    }

    /// Fill in the derived fields of a raw feed item.
    pub fn enrich(mut item: NewsItem) -> NewsItem {
        let (sentiment, score, event) =
            Self::analyze_headline(&item.headline, &item.related_symbols);
        item.sentiment = sentiment;
        item.sentiment_score = score;
        item.event = event;
        item.impact_score = score.abs().clamp(0.0, 1.0);
        if item.summary.is_empty() {
            item.summary = format!("{event:?} event with {sentiment:?} sentiment ({score:.2})");
        }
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

        // Recent headlines dominate: a week-old story should not steer a
        // short-horizon forecast as hard as one from an hour ago.
        let now = Utc::now();
        let weight_total: f64 = related
            .iter()
            .map(|item| recency_weight(now, item.published_at))
            .sum::<f64>()
            .max(1e-6);
        let net_sentiment = related
            .iter()
            .map(|item| item.sentiment_score * recency_weight(now, item.published_at))
            .sum::<f64>()
            / weight_total;

        let impact_score = related
            .iter()
            .map(|item| item.impact_score)
            .fold(0.0, f64::max);
        let dominant_event = related
            .iter()
            .max_by(|left, right| {
                left.impact_score
                    .partial_cmp(&right.impact_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|item| item.event)
            .unwrap_or(EventKind::Unknown);

        AssetNewsImpact {
            symbol: symbol_upper,
            net_sentiment,
            impact_score,
            item_count: related.len(),
            dominant_event,
            bias: label_for(net_sentiment),
            rationale: format!(
                "{} related headlines; dominant {:?} with net sentiment {:.2}",
                related.len(),
                dominant_event,
                net_sentiment
            ),
        }
    }

    /// Blend headline impact and social chatter into a single model feature.
    ///
    /// Headlines carry more weight than social posts (0.65 / 0.35) because
    /// retail chatter is noisier and more easily brigaded.
    pub fn build_signal(impact: &AssetNewsImpact, social: &SocialPulse) -> NewsSignal {
        let headline_weight = if impact.item_count == 0 { 0.0 } else { 0.65 };
        let social_weight = if social.post_count == 0 { 0.0 } else { 0.35 };
        let total_weight = headline_weight + social_weight;

        let bias = if total_weight <= f64::EPSILON {
            0.0
        } else {
            (impact.net_sentiment * headline_weight + social.weighted_sentiment * social_weight)
                / total_weight
        };

        // Attention saturates: the difference between 20 and 200 articles
        // matters far less than the difference between 0 and 5.
        let volume = impact.item_count as f64 + social.post_count as f64;
        let attention = (volume / (volume + 12.0)).clamp(0.0, 1.0);

        // Confidence grows with sample size and shrinks when the two sources
        // point in opposite directions.
        let sources_agree = if impact.item_count > 0 && social.post_count > 0 {
            if impact.net_sentiment.signum() == social.weighted_sentiment.signum() {
                1.0
            } else {
                0.55
            }
        } else {
            0.8
        };
        let confidence = if total_weight <= f64::EPSILON {
            0.0
        } else {
            (attention * sources_agree).clamp(0.0, 1.0)
        };

        NewsSignal {
            symbol: impact.symbol.clone(),
            bias: bias.clamp(-1.0, 1.0),
            attention,
            confidence,
            headline_count: impact.item_count,
            social_post_count: social.post_count,
            dominant_event: impact.dominant_event,
            label: label_for(bias),
        }
    }

    /// Offline briefing from the bundled sample feed.
    pub fn briefing(limit: usize) -> Vec<NewsItem> {
        MockNewsProvider
            .latest(limit)
            .into_iter()
            .map(Self::enrich)
            .collect()
    }

    /// Live briefing for one symbol, pulling headlines and social in parallel.
    ///
    /// Every source degrades independently: a dead feed yields an empty list
    /// rather than failing the whole briefing.
    pub async fn live_briefing(
        client: &LiveFeedClient,
        symbol: &str,
        provider_symbol: &str,
        query: &str,
        language: &str,
        limit: usize,
    ) -> SymbolNewsBriefing {
        let limit = limit.clamp(1, 50);
        let (yahoo, google, social) = tokio::join!(
            client.yahoo_headlines(provider_symbol, symbol, limit),
            client.google_news(query, symbol, language, limit),
            client.reddit_pulse(query, symbol, limit),
        );

        let mut items: Vec<NewsItem> = yahoo.into_iter().chain(google).map(Self::enrich).collect();

        // Two feeds routinely carry the same story; keep one copy.
        items.sort_by_key(|item| std::cmp::Reverse(item.published_at));
        items.dedup_by(|left, right| left.headline.eq_ignore_ascii_case(&right.headline));
        items.truncate(limit);

        let impact = Self::impact_for_symbol(&items, symbol);
        let signal = Self::build_signal(&impact, &social);

        SymbolNewsBriefing {
            symbol: symbol.to_ascii_uppercase(),
            generated_at: Utc::now(),
            items,
            social,
            impact,
            signal,
        }
    }

    /// The market wire: business headlines across several regions at once.
    ///
    /// Regions are fetched in parallel and tagged with where they came from,
    /// so a reader can tell a Tokyo story from a Wall Street one without
    /// recognising the outlet. A region whose feed fails contributes nothing
    /// rather than failing the whole request — a wire that shows six regions
    /// when seven were asked for is more useful than an error.
    pub async fn market_wire(
        client: &LiveFeedClient,
        regions: &[Region],
        per_region: usize,
    ) -> Vec<RegionalNews> {
        let per_region = per_region.clamp(1, 50);

        // Spawned rather than joined with a combinator, so this needs no
        // futures crate. The client clones cheaply — it shares one connection
        // pool — which is what makes a task per region reasonable here.
        let handles: Vec<_> = regions
            .iter()
            .map(|region| {
                let client = client.clone();
                let region = *region;
                tokio::spawn(async move {
                    let items = client.regional_headlines(region, per_region).await;
                    RegionalNews {
                        region,
                        items: items.into_iter().map(Self::enrich).collect(),
                    }
                })
            })
            .collect();

        let mut wire = Vec::with_capacity(handles.len());
        for handle in handles {
            // A panicked fetch drops that region rather than the request. The
            // caller asked for a wire; six regions beats an error.
            match handle.await {
                Ok(group) => wire.push(group),
                Err(error) => tracing::warn!(error = %error, "a regional news fetch panicked"),
            }
        }
        wire
    }

    /// Flatten a multi-region wire into one newest-first stream.
    ///
    /// The region is carried on each item as a source suffix so it survives
    /// the merge; without it the origin would be lost the moment the lists
    /// were interleaved.
    pub fn merge_wire(regional: Vec<RegionalNews>) -> Vec<NewsItem> {
        let mut items: Vec<NewsItem> = regional
            .into_iter()
            .flat_map(|group| {
                let region = group.region;
                group.items.into_iter().map(move |mut item| {
                    item.source = format!("{}·{}", item.source, region.as_str());
                    item
                })
            })
            .collect();

        items.sort_by_key(|item| std::cmp::Reverse(item.published_at));
        crate::filter::deduplicate(items)
    }

    /// Offline equivalent of [`Self::live_briefing`], used when the deployment
    /// has no outbound network or the caller explicitly asks for mock data.
    pub fn offline_briefing(symbol: &str, limit: usize) -> SymbolNewsBriefing {
        let items = Self::briefing(limit);
        let impact = Self::impact_for_symbol(&items, symbol);
        let social = SocialPulse::empty(symbol);
        let signal = Self::build_signal(&impact, &social);

        SymbolNewsBriefing {
            symbol: symbol.to_ascii_uppercase(),
            generated_at: Utc::now(),
            items,
            social,
            impact,
            signal,
        }
    }
}

pub fn news_subsystem_ready() -> bool {
    true
}

/// Headlines decay to half weight after roughly a day.
fn recency_weight(now: DateTime<Utc>, published_at: DateTime<Utc>) -> f64 {
    let age_hours = (now - published_at).num_minutes().max(0) as f64 / 60.0;
    0.5f64.powf(age_hours / 24.0).clamp(0.05, 1.0)
}

fn label_for(score: f64) -> SentimentLabel {
    if score > 0.08 {
        SentimentLabel::Positive
    } else if score < -0.08 {
        SentimentLabel::Negative
    } else {
        SentimentLabel::Neutral
    }
}

/// ASCII tokens match against the lowercased text; non-ASCII tokens (Japanese)
/// match against the original, since `to_ascii_lowercase` leaves them alone
/// but the lowercased copy is the wrong thing to reason about.
fn contains_token(lowercased: &str, original: &str, token: &str) -> bool {
    if token.is_ascii() {
        lowercased.contains(token)
    } else {
        original.contains(token)
    }
}

fn classify_event(text: &str, original: &str) -> EventKind {
    let has = |token: &str| contains_token(text, original, token);

    if has("earnings") || has("eps") || has("revenue") || has("決算") || has("業績") {
        EventKind::Earnings
    } else if has("fed") || has("inflation") || has("rate") || has("日銀") || has("金利") {
        EventKind::Macro
    } else if has("sec ") || has("regulation") || has("regulator") || has("規制") || has("当局")
    {
        EventKind::Regulation
    } else if has("war") || has("sanction") || has("geopolit") || has("制裁") || has("紛争") {
        EventKind::Geopolitics
    } else if has("launch") || has("product") || has("upgrade") || has("新製品") || has("発売")
    {
        EventKind::Product
    } else if has("etf") || has("inflow") || has("outflow") || has("資金流入") || has("自社株買い")
    {
        EventKind::Flow
    } else {
        EventKind::Unknown
    }
}

fn sample_feed() -> Vec<NewsItem> {
    let now = Utc::now();
    let make = |id: &str, minutes: i64, headline: &str, symbols: Vec<&str>| NewsItem {
        id: id.to_string(),
        published_at: now - Duration::minutes(minutes),
        source: "mock-wire".to_string(),
        headline: headline.to_string(),
        url: None,
        related_symbols: symbols.into_iter().map(str::to_string).collect(),
        sentiment: SentimentLabel::Neutral,
        sentiment_score: 0.0,
        event: EventKind::Unknown,
        impact_score: 0.0,
        summary: String::new(),
    };

    vec![
        make(
            "n-1",
            18,
            "Bitcoin ETF inflows surge as risk appetite returns",
            vec!["BTCUSD", "BTC-USD"],
        ),
        make(
            "n-2",
            41,
            "Apple beats earnings estimates on services growth",
            vec!["AAPL"],
        ),
        make(
            "n-3",
            120,
            "Toyota faces lawsuit after production miss in Japan",
            vec!["7203"],
        ),
        make(
            "n-4",
            180,
            "Fed officials signal patience as inflation cools",
            vec!["SPY", "QQQ"],
        ),
        make(
            "n-5",
            300,
            "SEC regulation review weighs on crypto risk appetite",
            vec!["BTCUSD", "ETHUSD"],
        ),
    ]
}

#[cfg(test)]
mod wire_tests {
    use super::*;

    fn item(headline: &str, minutes_ago: i64) -> NewsItem {
        NewsItem {
            id: headline.to_string(),
            published_at: Utc::now() - chrono::Duration::minutes(minutes_ago),
            source: "google-news".to_string(),
            headline: headline.to_string(),
            url: None,
            related_symbols: Vec::new(),
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.4,
            summary: String::new(),
        }
    }

    #[test]
    fn merging_orders_every_region_together_by_time() {
        let merged = NewsIntelligence::merge_wire(vec![
            RegionalNews {
                region: Region::UnitedStates,
                items: vec![item("older US story", 60)],
            },
            RegionalNews {
                region: Region::Japan,
                items: vec![item("newer JP story", 5)],
            },
        ]);

        assert_eq!(
            merged
                .iter()
                .map(|i| i.headline.as_str())
                .collect::<Vec<_>>(),
            vec!["newer JP story", "older US story"],
            "a merged wire must be newest-first across regions, not region by region"
        );
    }

    #[test]
    fn the_region_survives_the_merge() {
        // Once the lists are interleaved there is nothing else left to say
        // where a story came from, so it has to be carried on the item.
        let merged = NewsIntelligence::merge_wire(vec![RegionalNews {
            region: Region::Japan,
            items: vec![item("a story", 1)],
        }]);
        assert!(merged[0].source.ends_with("jp"), "{}", merged[0].source);
    }

    #[test]
    fn one_story_carried_by_two_regions_appears_once() {
        let merged = NewsIntelligence::merge_wire(vec![
            RegionalNews {
                region: Region::Global,
                items: vec![item("Fed holds rates", 10)],
            },
            RegionalNews {
                region: Region::UnitedStates,
                items: vec![item("Fed holds rates", 12)],
            },
        ]);
        assert_eq!(merged.len(), 1);
        // The earlier copy wins, which is also the newer one after sorting.
        assert!(merged[0].source.ends_with("global"));
    }

    #[test]
    fn a_region_that_returned_nothing_does_not_break_the_wire() {
        let merged = NewsIntelligence::merge_wire(vec![
            RegionalNews {
                region: Region::China,
                items: Vec::new(),
            },
            RegionalNews {
                region: Region::Japan,
                items: vec![item("a story", 1)],
            },
        ]);
        assert_eq!(merged.len(), 1);
    }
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
    fn scores_japanese_headline() {
        let (sentiment, score, event) =
            NewsIntelligence::analyze_headline("トヨタ、通期決算で最高益　株価は急騰", &[]);
        assert_eq!(sentiment, SentimentLabel::Positive);
        assert!(score > 0.3, "score was {score}");
        assert_eq!(event, EventKind::Earnings);
    }

    #[test]
    fn scores_negative_japanese_headline() {
        let (sentiment, _, _) =
            NewsIntelligence::analyze_headline("業績を下方修正、通期は赤字の見通し", &[]);
        assert_eq!(sentiment, SentimentLabel::Negative);
    }

    #[test]
    fn maps_asset_impact() {
        let items = NewsIntelligence::briefing(5);
        let impact = NewsIntelligence::impact_for_symbol(&items, "AAPL");
        assert!(impact.item_count >= 1);
        assert_eq!(impact.bias, SentimentLabel::Positive);
    }

    #[test]
    fn recent_headlines_outweigh_old_ones() {
        let now = Utc::now();
        let item = |minutes: i64, headline: &str| {
            NewsIntelligence::enrich(NewsItem {
                id: headline.to_string(),
                published_at: now - Duration::minutes(minutes),
                source: "test".to_string(),
                headline: headline.to_string(),
                url: None,
                related_symbols: vec!["AAPL".to_string()],
                sentiment: SentimentLabel::Neutral,
                sentiment_score: 0.0,
                event: EventKind::Unknown,
                impact_score: 0.0,
                summary: String::new(),
            })
        };

        let impact = NewsIntelligence::impact_for_symbol(
            &[
                item(5, "Apple shares surge on record quarter"),
                item(60 * 24 * 7, "Apple shares crash after fraud claim"),
            ],
            "AAPL",
        );

        assert!(
            impact.net_sentiment > 0.0,
            "stale bad news outweighed fresh good news: {}",
            impact.net_sentiment
        );
    }

    #[test]
    fn unknown_symbol_has_no_impact() {
        let items = NewsIntelligence::briefing(5);
        let impact = NewsIntelligence::impact_for_symbol(&items, "NOSUCH");
        assert_eq!(impact.item_count, 0);
        assert_eq!(impact.bias, SentimentLabel::Neutral);
    }

    #[test]
    fn signal_is_neutral_without_any_coverage() {
        let impact = NewsIntelligence::impact_for_symbol(&[], "AAPL");
        let signal = NewsIntelligence::build_signal(&impact, &SocialPulse::empty("AAPL"));

        assert_eq!(signal.bias, 0.0);
        assert_eq!(signal.confidence, 0.0);
        assert_eq!(signal.label, SentimentLabel::Neutral);
    }

    #[test]
    fn disagreeing_sources_lower_confidence() {
        let items = NewsIntelligence::briefing(5);
        let impact = NewsIntelligence::impact_for_symbol(&items, "AAPL");

        let agreeing = SocialPulse {
            weighted_sentiment: 0.5,
            post_count: 10,
            ..SocialPulse::empty("AAPL")
        };
        let disagreeing = SocialPulse {
            weighted_sentiment: -0.5,
            post_count: 10,
            ..SocialPulse::empty("AAPL")
        };

        let confident = NewsIntelligence::build_signal(&impact, &agreeing);
        let conflicted = NewsIntelligence::build_signal(&impact, &disagreeing);

        assert!(confident.confidence > conflicted.confidence);
    }

    #[test]
    fn attention_rises_with_coverage() {
        let items = NewsIntelligence::briefing(5);
        let impact = NewsIntelligence::impact_for_symbol(&items, "AAPL");
        let quiet = NewsIntelligence::build_signal(&impact, &SocialPulse::empty("AAPL"));
        let loud = NewsIntelligence::build_signal(
            &impact,
            &SocialPulse {
                post_count: 40,
                weighted_sentiment: 0.2,
                ..SocialPulse::empty("AAPL")
            },
        );

        assert!(loud.attention > quiet.attention);
    }

    #[test]
    fn offline_briefing_never_fails() {
        let briefing = NewsIntelligence::offline_briefing("AAPL", 5);
        assert!(!briefing.items.is_empty());
        assert_eq!(briefing.social.post_count, 0);
    }
}
