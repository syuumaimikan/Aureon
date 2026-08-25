//! Live headline and social ingestion.
//!
//! Three sources, all public and keyless so a fresh checkout works without
//! credentials:
//!
//! * **Yahoo Finance RSS** — per-symbol company headlines.
//! * **Google News RSS** — broader coverage, and the only source that reliably
//!   carries Japanese-language articles for TSE tickers.
//! * **Reddit search JSON** — retail social chatter, scored by engagement.
//!
//! Feeds are parsed with a small purpose-built reader rather than a full XML
//! stack: these are flat RSS 2.0 documents, and the fields Aureon needs are
//! `title`, `link`, `pubDate`, and `description`.

use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::{region::Region, EventKind, NewsItem, SentimentLabel};

const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Aureon/0.1 (news-reader)";
const YAHOO_RSS: &str = "https://feeds.finance.yahoo.com/rss/2.0/headline";
const GOOGLE_NEWS_RSS: &str = "https://news.google.com/rss/search";
const REDDIT_SEARCH: &str = "https://www.reddit.com/search.json";

/// A raw social post before sentiment scoring.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SocialPost {
    pub id: String,
    pub platform: String,
    pub author: Option<String>,
    pub title: String,
    pub url: String,
    pub posted_at: DateTime<Utc>,
    /// Upvotes, likes, or the platform's equivalent.
    pub score: i64,
    pub comment_count: i64,
    pub sentiment: SentimentLabel,
    pub sentiment_score: f64,
}

/// Aggregate retail sentiment for one symbol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SocialPulse {
    pub symbol: String,
    pub post_count: usize,
    /// Engagement-weighted mean sentiment in `[-1, 1]`.
    pub weighted_sentiment: f64,
    /// Total engagement across the sampled posts.
    pub total_engagement: i64,
    pub bias: SentimentLabel,
    pub posts: Vec<SocialPost>,
}

impl SocialPulse {
    pub fn empty(symbol: &str) -> Self {
        Self {
            symbol: symbol.to_ascii_uppercase(),
            post_count: 0,
            weighted_sentiment: 0.0,
            total_engagement: 0,
            bias: SentimentLabel::Neutral,
            posts: Vec::new(),
        }
    }
}

/// Fetches headlines and social posts over the network.
#[derive(Debug, Clone)]
pub struct LiveFeedClient {
    client: Client,
}

impl Default for LiveFeedClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveFeedClient {
    pub fn new() -> Self {
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .expect("news feed client should build");
        Self { client }
    }

    /// Company headlines for one ticker from Yahoo Finance.
    ///
    /// `provider_symbol` is the vendor spelling (`7203.T`, `BTC-USD`), which is
    /// what the feed indexes by — not Aureon's internal symbol.
    pub async fn yahoo_headlines(
        &self,
        provider_symbol: &str,
        aureon_symbol: &str,
        limit: usize,
    ) -> Vec<NewsItem> {
        let url = format!("{YAHOO_RSS}?s={provider_symbol}&region=US&lang=en-US");
        match self.fetch_text(&url).await {
            Ok(body) => parse_rss(&body, "yahoo-finance", aureon_symbol, limit),
            Err(error) => {
                tracing::debug!(error = %error, provider_symbol, "yahoo headline fetch failed");
                Vec::new()
            }
        }
    }

    /// Broader coverage from Google News, in the requested language.
    ///
    /// `language` is `en` or `ja`; JP tickers get materially better coverage in
    /// Japanese, which is why the language is a parameter and not a constant.
    pub async fn google_news(
        &self,
        query: &str,
        aureon_symbol: &str,
        language: &str,
        limit: usize,
    ) -> Vec<NewsItem> {
        let (hl, gl, ceid) = match language {
            "ja" => ("ja", "JP", "JP:ja"),
            _ => ("en-US", "US", "US:en"),
        };
        let encoded = urlencode(query);
        let url = format!("{GOOGLE_NEWS_RSS}?q={encoded}&hl={hl}&gl={gl}&ceid={ceid}");

        match self.fetch_text(&url).await {
            Ok(body) => parse_rss(&body, "google-news", aureon_symbol, limit),
            Err(error) => {
                tracing::debug!(error = %error, query, "google news fetch failed");
                Vec::new()
            }
        }
    }

    /// Market-wide business headlines for one region.
    ///
    /// The locale is the point: Google News serves genuinely different stories
    /// per edition, and requesting Japanese market news in `en-US` returns a
    /// thin, delayed subset of what exists in Japanese.
    ///
    /// Items come back with no `related_symbols`, because a general wire story
    /// is not about a ticker until something matches it to one. Claiming
    /// otherwise would put unrelated headlines under a symbol's tab.
    pub async fn regional_headlines(&self, region: Region, limit: usize) -> Vec<NewsItem> {
        let (hl, gl, ceid) = region.locale();
        let encoded = urlencode(region.market_query());
        let url = format!("{GOOGLE_NEWS_RSS}?q={encoded}&hl={hl}&gl={gl}&ceid={ceid}");

        match self.fetch_text(&url).await {
            Ok(body) => parse_rss(&body, "google-news", "", limit),
            Err(error) => {
                tracing::debug!(error = %error, region = region.as_str(), "regional news fetch failed");
                Vec::new()
            }
        }
    }

    /// Retail chatter from Reddit search, sorted by recent activity.
    pub async fn reddit_pulse(
        &self,
        query: &str,
        aureon_symbol: &str,
        limit: usize,
    ) -> SocialPulse {
        let encoded = urlencode(query);
        let limit = limit.clamp(1, 50);
        let url = format!("{REDDIT_SEARCH}?q={encoded}&sort=new&t=week&limit={limit}&type=link");

        let body = match self.fetch_text(&url).await {
            Ok(body) => body,
            Err(error) => {
                tracing::debug!(error = %error, query, "reddit fetch failed");
                return SocialPulse::empty(aureon_symbol);
            }
        };

        let parsed = match serde_json::from_str::<RedditListing>(&body) {
            Ok(parsed) => parsed,
            Err(error) => {
                tracing::debug!(error = %error, "reddit response was not the expected shape");
                return SocialPulse::empty(aureon_symbol);
            }
        };

        let posts: Vec<SocialPost> = parsed
            .data
            .children
            .into_iter()
            .filter_map(|child| child.data.into_post())
            .take(limit)
            .collect();

        build_pulse(aureon_symbol, posts)
    }

    async fn fetch_text(&self, url: &str) -> Result<String, reqwest::Error> {
        self.client
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await
    }
}

/// Combine posts into an engagement-weighted pulse.
///
/// Weighting by engagement rather than post count keeps a single widely-read
/// post from being drowned out by a dozen ignored ones. The `+1` floor means a
/// zero-score post still counts for something.
pub fn build_pulse(symbol: &str, posts: Vec<SocialPost>) -> SocialPulse {
    if posts.is_empty() {
        return SocialPulse::empty(symbol);
    }

    let total_engagement: i64 = posts
        .iter()
        .map(|post| post.score.max(0) + post.comment_count.max(0))
        .sum();
    let weight_total: f64 = posts
        .iter()
        .map(|post| (post.score.max(0) + post.comment_count.max(0)) as f64 + 1.0)
        .sum();
    let weighted_sentiment = posts
        .iter()
        .map(|post| {
            let weight = (post.score.max(0) + post.comment_count.max(0)) as f64 + 1.0;
            post.sentiment_score * weight
        })
        .sum::<f64>()
        / weight_total.max(1.0);

    let bias = if weighted_sentiment > 0.08 {
        SentimentLabel::Positive
    } else if weighted_sentiment < -0.08 {
        SentimentLabel::Negative
    } else {
        SentimentLabel::Neutral
    };

    SocialPulse {
        symbol: symbol.to_ascii_uppercase(),
        post_count: posts.len(),
        weighted_sentiment: weighted_sentiment.clamp(-1.0, 1.0),
        total_engagement,
        bias,
        posts,
    }
}

/// Extract `NewsItem`s from an RSS 2.0 document.
///
/// Public so it can be tested against fixture documents without a network.
pub fn parse_rss(body: &str, source: &str, symbol: &str, limit: usize) -> Vec<NewsItem> {
    let mut items = Vec::new();

    for raw_item in split_tags(body, "item") {
        if items.len() >= limit {
            break;
        }

        let Some(title) = extract_tag(&raw_item, "title") else {
            continue;
        };
        let title = clean_text(&title);
        if title.is_empty() {
            continue;
        }

        let link = extract_tag(&raw_item, "link")
            .map(|value| clean_text(&value))
            .unwrap_or_default();
        let published_at = extract_tag(&raw_item, "pubDate")
            .and_then(|value| parse_rss_date(&clean_text(&value)))
            .unwrap_or_else(Utc::now);
        // Descriptions arrive as escaped HTML, so they need two decode passes:
        // once to recover the markup, and once more for the entities that were
        // inside it.
        let summary = extract_tag(&raw_item, "description")
            .map(|value| truncate(&decode_entities(&strip_html(&clean_text(&value))), 280))
            .unwrap_or_default();

        items.push(NewsItem {
            id: stable_id(source, &title),
            published_at,
            source: source.to_string(),
            headline: title,
            url: if link.is_empty() { None } else { Some(link) },
            related_symbols: vec![symbol.to_ascii_uppercase()],
            sentiment: SentimentLabel::Neutral,
            sentiment_score: 0.0,
            event: EventKind::Unknown,
            impact_score: 0.0,
            summary,
        });
    }

    items
}

/// Deterministic id so the same headline from the same source dedupes across
/// refreshes instead of piling up as new entries.
fn stable_id(source: &str, headline: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in source
        .bytes()
        .chain(b"|".iter().copied())
        .chain(headline.bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Collect the inner text of every `<tag>...</tag>` occurrence.
fn split_tags(body: &str, tag: &str) -> Vec<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut cursor = 0usize;

    while let Some(start) = body[cursor..].find(&open) {
        let absolute_start = cursor + start;
        let Some(content_start) = body[absolute_start..]
            .find('>')
            .map(|at| absolute_start + at + 1)
        else {
            break;
        };
        let Some(end) = body[content_start..].find(&close) else {
            break;
        };
        let absolute_end = content_start + end;
        blocks.push(body[content_start..absolute_end].to_string());
        cursor = absolute_end + close.len();
    }

    blocks
}

/// Inner text of the first `<tag>` in `block`.
fn extract_tag(block: &str, tag: &str) -> Option<String> {
    split_tags(block, tag).into_iter().next()
}

/// Unwrap CDATA and decode one layer of entities.
fn clean_text(raw: &str) -> String {
    let mut value = raw.trim().to_string();
    if let Some(inner) = value
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
    {
        value = inner.to_string();
    }

    decode_entities(&value)
}

/// Decode the handful of entities RSS actually uses. `&amp;` is decoded last
/// so `&amp;lt;` becomes `&lt;` rather than `<`.
fn decode_entities(raw: &str) -> String {
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

/// Drop markup from an RSS description so the UI never renders vendor HTML.
fn strip_html(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut inside_tag = false;
    for character in raw.chars() {
        match character {
            '<' => inside_tag = true,
            '>' => inside_tag = false,
            _ if !inside_tag => output.push(character),
            _ => {}
        }
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut truncated: String = value.chars().take(max_chars).collect();
    truncated.push('…');
    truncated
}

/// RSS dates are RFC 2822; a few feeds emit RFC 3339 instead.
fn parse_rss_date(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc2822(value)
        .or_else(|_| DateTime::parse_from_rfc3339(value))
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

/// Percent-encode a query string. Only the characters that actually break a
/// URL are escaped, which keeps Japanese queries readable in logs.
fn urlencode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*byte as char)
            }
            b' ' => encoded.push_str("%20"),
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    encoded
}

#[derive(Debug, Deserialize)]
struct RedditListing {
    data: RedditListingData,
}

#[derive(Debug, Deserialize)]
struct RedditListingData {
    #[serde(default)]
    children: Vec<RedditChild>,
}

#[derive(Debug, Deserialize)]
struct RedditChild {
    data: RedditPost,
}

#[derive(Debug, Deserialize)]
struct RedditPost {
    id: Option<String>,
    title: Option<String>,
    author: Option<String>,
    permalink: Option<String>,
    #[serde(default)]
    score: i64,
    #[serde(default)]
    num_comments: i64,
    #[serde(default)]
    created_utc: f64,
    #[serde(default)]
    subreddit: Option<String>,
}

impl RedditPost {
    fn into_post(self) -> Option<SocialPost> {
        let title = self.title?;
        let (sentiment, sentiment_score, _) =
            crate::NewsIntelligence::analyze_headline(&title, &[]);

        Some(SocialPost {
            id: self.id.unwrap_or_else(|| stable_id("reddit", &title)),
            platform: self
                .subreddit
                .map(|name| format!("reddit/r/{name}"))
                .unwrap_or_else(|| "reddit".to_string()),
            author: self.author,
            title,
            url: self
                .permalink
                .map(|path| format!("https://www.reddit.com{path}"))
                .unwrap_or_default(),
            posted_at: DateTime::from_timestamp(self.created_utc as i64, 0)
                .unwrap_or_else(Utc::now),
            score: self.score,
            comment_count: self.num_comments,
            sentiment,
            sentiment_score,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RSS: &str = r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
<title>Feed title</title>
<item>
  <title><![CDATA[Toyota shares surge after record earnings]]></title>
  <link>https://example.com/a</link>
  <pubDate>Tue, 12 Aug 2025 09:30:00 GMT</pubDate>
  <description>&lt;p&gt;Operating profit &amp;amp; margin both beat.&lt;/p&gt;</description>
</item>
<item>
  <title>Regulator opens probe into chip exports</title>
  <link>https://example.com/b</link>
  <pubDate>Tue, 12 Aug 2025 07:00:00 GMT</pubDate>
  <description>Short summary.</description>
</item>
</channel></rss>"#;

    #[test]
    fn parses_rss_items() {
        let items = parse_rss(SAMPLE_RSS, "yahoo-finance", "7203", 10);
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0].headline,
            "Toyota shares surge after record earnings"
        );
        assert_eq!(items[0].url.as_deref(), Some("https://example.com/a"));
        assert_eq!(items[0].related_symbols, vec!["7203".to_string()]);
    }

    #[test]
    fn decodes_entities_and_strips_markup_from_summaries() {
        let items = parse_rss(SAMPLE_RSS, "yahoo-finance", "7203", 10);
        assert_eq!(items[0].summary, "Operating profit & margin both beat.");
    }

    #[test]
    fn parses_publication_dates() {
        let items = parse_rss(SAMPLE_RSS, "yahoo-finance", "7203", 10);
        assert_eq!(
            items[0].published_at.to_rfc3339(),
            "2025-08-12T09:30:00+00:00"
        );
    }

    #[test]
    fn honours_the_limit() {
        assert_eq!(parse_rss(SAMPLE_RSS, "google-news", "7203", 1).len(), 1);
    }

    #[test]
    fn ignores_documents_without_items() {
        assert!(parse_rss("<rss><channel></channel></rss>", "yahoo-finance", "AAPL", 5).is_empty());
    }

    #[test]
    fn identical_headlines_get_identical_ids() {
        let first = parse_rss(SAMPLE_RSS, "yahoo-finance", "7203", 10);
        let second = parse_rss(SAMPLE_RSS, "yahoo-finance", "7203", 10);
        assert_eq!(first[0].id, second[0].id);
        assert_ne!(first[0].id, first[1].id);
    }

    #[test]
    fn encodes_japanese_queries() {
        assert_eq!(
            urlencode("トヨタ 株価"),
            "%E3%83%88%E3%83%A8%E3%82%BF%20%E6%A0%AA%E4%BE%A1"
        );
    }

    #[test]
    fn pulse_weights_by_engagement() {
        let post = |title: &str, score: i64, sentiment_score: f64| SocialPost {
            id: title.to_string(),
            platform: "reddit".to_string(),
            author: None,
            title: title.to_string(),
            url: String::new(),
            posted_at: Utc::now(),
            score,
            comment_count: 0,
            sentiment: SentimentLabel::Neutral,
            sentiment_score,
        };

        let pulse = build_pulse(
            "AAPL",
            vec![post("loud bull", 500, 0.8), post("quiet bear", 0, -0.8)],
        );

        assert_eq!(pulse.post_count, 2);
        assert!(
            pulse.weighted_sentiment > 0.4,
            "engagement weighting did not dominate: {}",
            pulse.weighted_sentiment
        );
        assert_eq!(pulse.bias, SentimentLabel::Positive);
    }

    #[test]
    fn empty_pulse_is_neutral() {
        let pulse = build_pulse("AAPL", Vec::new());
        assert_eq!(pulse.bias, SentimentLabel::Neutral);
        assert_eq!(pulse.weighted_sentiment, 0.0);
    }
}
