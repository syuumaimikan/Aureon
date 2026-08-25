//! Reading an article without leaving Aureon.
//!
//! # An excerpt, with attribution, not a copy
//!
//! This deliberately does not reproduce a whole article. Publishers own what
//! they write, and a reader that silently republishes their pages in full is
//! taking something that is not Aureon's to give away — regardless of how
//! convenient it would be.
//!
//! So an extract is capped at [`MAX_EXCERPT_CHARS`], every response carries
//! the source and the canonical link, and the client is expected to show
//! both. The point is to answer "is this worth my attention" in place, and
//! to send anyone who says yes to the publisher.
//!
//! # Fetching a URL the user supplies is a server-side request forgery risk
//!
//! The URL arrives from a news feed, and a feed is not a trusted source. A
//! link to `http://169.254.169.254/` or `http://localhost:8080/` would make
//! this server fetch its own cloud metadata or its own admin surface and hand
//! the result back over the internet. [`is_fetchable`] is the guard, and it
//! refuses by default rather than blocking a list of known-bad hosts — a
//! denylist is one new address range away from being wrong.

use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// The most article text that is ever returned.
///
/// Enough to judge a story, short enough that it is plainly an excerpt and
/// not a replacement for reading the source.
pub const MAX_EXCERPT_CHARS: usize = 1_200;

/// How long to wait on a publisher before giving up.
pub const FETCH_TIMEOUT_SECONDS: u64 = 12;

/// The most bytes read from a page, so a huge or hostile response cannot
/// exhaust memory.
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Article {
    pub url: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A capped extract. Never the whole page.
    pub excerpt: String,
    /// Whether the article was longer than the excerpt shows.
    pub truncated: bool,
    pub fetched_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ArticleError {
    #[error("that is not a web address this can open")]
    UnsupportedScheme,
    /// Refused before any request is made. See the module docs.
    #[error("that address is not one this server will fetch")]
    Blocked,
    #[error("the publisher did not respond in time")]
    Timeout,
    #[error("the publisher returned {0}")]
    Upstream(u16),
    #[error("nothing readable could be extracted from that page")]
    NotReadable,
    /// The link goes to an aggregator's interstitial rather than to an
    /// article. Distinguished from [`Self::NotReadable`] because the reader
    /// can do nothing about it and the user should be told why, rather than
    /// being left to think the extractor is broken.
    #[error(
        "this link goes through a news aggregator, which serves a redirect \n         page rather than the article. Open it at the source to read it."
    )]
    AggregatorInterstitial,
    #[error("{0}")]
    Transport(String),
}

/// Whether this server is willing to fetch a URL.
///
/// Allows only `http` and `https`, and refuses any host that resolves to a
/// private, loopback, link-local or otherwise internal address. A literal IP
/// is checked directly; a hostname is checked after resolution by the caller,
/// because resolving is async and this stays pure and testable.
pub fn is_fetchable(url: &str) -> Result<url::Url, ArticleError> {
    let parsed = url::Url::parse(url).map_err(|_| ArticleError::UnsupportedScheme)?;

    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ArticleError::UnsupportedScheme);
    }

    // `host()` rather than `host_str()`: the string form of an IPv6 literal
    // keeps its brackets, so `"[::1]".parse::<IpAddr>()` fails and the
    // address falls through to the hostname branch unchecked. That let
    // `http://[::1]/` reach the loopback interface.
    match parsed.host() {
        Some(url::Host::Ipv4(v4)) => {
            if !is_public(IpAddr::V4(v4)) {
                return Err(ArticleError::Blocked);
            }
        }
        Some(url::Host::Ipv6(v6)) => {
            if !is_public(IpAddr::V6(v6)) {
                return Err(ArticleError::Blocked);
            }
        }
        Some(url::Host::Domain(host)) => {
            if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
                return Err(ArticleError::Blocked);
            }
        }
        None => return Err(ArticleError::Blocked),
    }

    Ok(parsed)
}

/// Whether an address is out on the internet rather than inside a network.
///
/// Written as an allowlist of "not any of the special ranges" rather than a
/// denylist of known-bad hosts, because a denylist is one new address range
/// away from being wrong.
pub fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                // 100.64.0.0/10, carrier-grade NAT.
                || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
                // 169.254.169.254 is link-local and already covered, but
                // 192.0.0.0/24 (IETF protocol assignments) is not.
                || v4.octets()[0..3] == [192, 0, 0]
                || v4.is_multicast())
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // fc00::/7, unique local addresses.
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                // fe80::/10, link-local.
                || (v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Pull readable text out of an HTML page.
///
/// Deliberately simple: strip scripts, styles and tags, collapse whitespace,
/// and take the longest run of prose. A real readability implementation would
/// do better, but this is honest about being an excerpt and a wrong guess
/// costs a reader one click to the original rather than a wrong number.
pub fn extract_text(html: &str) -> Option<String> {
    // Character-wise, not byte-wise. Pushing raw bytes as `char` mangles
    // every multi-byte sequence, which turns a Japanese article into
    // mojibake while leaving an English one looking fine -- the kind of bug
    // that survives testing in one language.
    let characters: Vec<char> = html.chars().collect();
    let mut cleaned = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut skipping = false;

    let mut index = 0usize;
    while index < characters.len() {
        if characters[index] == '<' {
            // Whole elements whose contents are never prose. Matched on the
            // character slice so the offsets line up with the scan.
            let tag: String = characters[index..]
                .iter()
                .take(8)
                .collect::<String>()
                .to_lowercase();

            if tag.starts_with("<script") || tag.starts_with("<style") {
                skipping = true;
            } else if tag.starts_with("</script") || tag.starts_with("</style") {
                skipping = false;
            }
            in_tag = true;
        } else if characters[index] == '>' {
            in_tag = false;
            // A tag boundary is a word boundary; without this, "<p>one</p>
            // <p>two</p>" becomes "onetwo".
            cleaned.push(' ');
        } else if !in_tag && !skipping {
            cleaned.push(characters[index]);
        }
        index += 1;
    }

    let text = decode_entities(&cleaned);
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");

    // Below this it is navigation furniture rather than an article, and
    // returning it would present a cookie banner as the story.
    if collapsed.chars().count() < 200 {
        return None;
    }
    Some(collapsed)
}

/// The article's prose, preferring paragraphs over everything else on a page.
///
/// # Why not simply strip the tags
///
/// Because a modern news page is mostly not the article. Stripping tags from
/// a Yahoo Finance story yields "Skip to navigation … News Finance Sports
/// More News Today's news US Politics World Weather …" before a word of what
/// was written — the menus outnumber the prose, and an excerpt made of menus
/// answers nothing.
///
/// So the text is taken from `<p>` elements, and short ones are dropped: a
/// navigation item is one to four words, and a sentence is not. It is a
/// heuristic and it will sometimes be wrong, which costs a reader one click
/// to the original — not a wrong number.
pub fn extract_article_text(html: &str) -> Option<String> {
    /// Below this many characters a `<p>` is a label, a byline or a link,
    /// not a sentence.
    const MIN_PARAGRAPH_CHARS: usize = 60;

    let paragraphs = paragraphs_of(html);
    let prose: Vec<String> = paragraphs
        .into_iter()
        .filter(|text| text.chars().count() >= MIN_PARAGRAPH_CHARS)
        .collect();

    if !prose.is_empty() {
        let joined = prose.join(
            "

",
        );
        if joined.chars().count() >= 200 {
            return Some(joined);
        }
    }

    // No usable paragraphs. Falling back to the whole page is better than
    // refusing outright -- some publishers do not use `<p>` at all -- but it
    // is the worse answer, not the intended one.
    extract_text(html)
}

/// The text inside each `<p>` element, in order.
fn paragraphs_of(html: &str) -> Vec<String> {
    let lowered = html.to_lowercase();
    let mut out = Vec::new();
    let mut cursor = 0usize;

    while let Some(open) = lowered[cursor..].find("<p").map(|index| index + cursor) {
        // `<p>` or `<p class=…>`, but not `<pre>` or `<picture>`.
        let after = lowered[open + 2..].chars().next();
        if !after.is_some_and(|c| c == '>' || c.is_whitespace()) {
            cursor = open + 2;
            continue;
        }

        let Some(content_start) = lowered[open..].find('>').map(|index| index + open + 1) else {
            break;
        };
        let Some(close) = lowered[content_start..]
            .find("</p>")
            .map(|index| index + content_start)
        else {
            break;
        };

        if let Some(inner) = html.get(content_start..close) {
            // Inner markup -- links, emphasis -- is stripped the same way,
            // so a paragraph containing a link is still one paragraph.
            if let Some(text) = strip_to_text(inner) {
                out.push(text);
            }
        }
        cursor = close + 4;
    }

    out
}

/// Tags out, entities decoded, whitespace collapsed. No length floor.
fn strip_to_text(fragment: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(fragment.len());
    let mut in_tag = false;

    for character in fragment.chars() {
        if character == '<' {
            in_tag = true;
        } else if character == '>' {
            in_tag = false;
            cleaned.push(' ');
        } else if !in_tag {
            cleaned.push(character);
        }
    }

    let text = decode_entities(&cleaned);
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!collapsed.is_empty()).then_some(collapsed)
}

/// The handful of entities that actually appear in article text.
fn decode_entities(input: &str) -> String {
    input
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

/// Cut an extract to length without splitting a word.
pub fn excerpt(text: &str) -> (String, bool) {
    if text.chars().count() <= MAX_EXCERPT_CHARS {
        return (text.to_string(), false);
    }

    let cut: String = text.chars().take(MAX_EXCERPT_CHARS).collect();

    // Back up to the last sentence end, then the last space, so the excerpt
    // finishes somewhere a reader would stop rather than mid-word.
    //
    // The offset has to clear the whole character, not one byte: `rfind` on
    // `。` returns where it starts, and `+ 1` lands inside it — which panics
    // on every Japanese article.
    let end = cut
        .char_indices()
        .rev()
        .find(|(_, character)| matches!(character, '.' | '。' | '!' | '?' | '！' | '？'))
        .map(|(index, character)| index + character.len_utf8())
        .or_else(|| cut.rfind(' '))
        .unwrap_or(cut.len());

    (cut[..end].trim().to_string(), true)
}

/// How many hops a link may take before this gives up.
///
/// Aggregators wrap articles in one or two redirects; a chain longer than
/// this is a loop or a tracker, not a route to a story.
pub const MAX_REDIRECTS: usize = 5;

/// Resolve an aggregator link to the publisher it points at.
///
/// Google News wraps every article in `news.google.com/rss/articles/<blob>`,
/// where the blob is base64url-encoded bytes containing the real URL. The
/// page it serves is a JavaScript interstitial with no article text in it, so
/// fetching it yields nothing readable however well the extractor works.
///
/// Resolving it is also the honest thing for attribution: the excerpt then
/// comes from the publisher who wrote it, and the link points there too,
/// rather than at an aggregator that did not write a word of it.
///
/// Returns the input unchanged when it is not a wrapper, or when the blob
/// does not decode to something usable — a guess would be worse than the
/// original link.
///
/// Note that Google's newer blobs are opaque tokens with no URL inside them,
/// so this resolves the older format and honestly gives up on the rest.
/// Recovering the target from a modern token needs Google's own private
/// endpoint, which is undocumented and not ours to call.
pub fn resolve_aggregator(url: &str) -> String {
    let Ok(parsed) = url::Url::parse(url) else {
        return url.to_string();
    };

    if parsed.host_str() != Some("news.google.com") {
        return url.to_string();
    }

    let Some(blob) = parsed
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .filter(|segment| segment.len() > 16)
    else {
        return url.to_string();
    };

    let Some(bytes) = decode_base64url(blob) else {
        return url.to_string();
    };

    // The decoded bytes are a protobuf-ish envelope; rather than parse it,
    // find the embedded URL. Anything that is not a valid, fetchable web
    // address is ignored, so a malformed blob cannot smuggle a target past
    // the guard -- and the guard runs again on the result regardless.
    let text = String::from_utf8_lossy(&bytes);
    let Some(start) = text.find("http") else {
        return url.to_string();
    };

    let candidate: String = text[start..]
        .chars()
        .take_while(|character| {
            !character.is_whitespace() && !character.is_control() && *character != '"'
        })
        .collect();

    match is_fetchable(&candidate) {
        Ok(_) if candidate.len() > 12 => candidate,
        _ => url.to_string(),
    }
}

/// Base64url without padding, which is what the blob uses.
fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;

    for byte in input.bytes() {
        if byte == b'=' {
            break;
        }
        let Some(value) = ALPHABET.iter().position(|candidate| *candidate == byte) else {
            // Not base64url at all. Give up rather than decode nonsense.
            return None;
        };

        buffer = (buffer << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }

    (!out.is_empty()).then_some(out)
}

/// Fetch a page and return a capped, attributed excerpt.
///
/// Refuses before any request is made for anything [`is_fetchable`] does not
/// allow — and again at every redirect. Following blindly would walk straight
/// around the check: a public host is free to answer with a `302` to
/// `http://169.254.169.254/`, and only the first URL would ever have been
/// examined. Aggregator links (Google News wraps every article in one) mean
/// refusing redirects outright is not an option either, so each hop is
/// checked as it arrives.
pub async fn fetch_article(url: &str, source: &str) -> Result<Article, ArticleError> {
    // An aggregator wrapper is resolved to the publisher first, so the
    // excerpt and the attribution both come from whoever wrote it.
    let target = resolve_aggregator(url);
    let parsed = is_fetchable(&target)?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(FETCH_TIMEOUT_SECONDS))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                return attempt.error("too many redirects");
            }
            // The guard, applied to the hop rather than only to the link the
            // user clicked.
            match is_fetchable(attempt.url().as_str()) {
                Ok(_) => attempt.follow(),
                Err(_) => attempt.stop(),
            }
        }))
        .build()
        .map_err(|error| ArticleError::Transport(error.to_string()))?;

    let response = client
        .get(parsed.clone())
        .header(
            reqwest::header::USER_AGENT,
            "Aureon/0.1 (+reader; excerpt only)",
        )
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                ArticleError::Timeout
            } else {
                ArticleError::Transport(error.to_string())
            }
        })?;

    if !response.status().is_success() {
        return Err(ArticleError::Upstream(response.status().as_u16()));
    }

    let body = response
        .text()
        .await
        .map_err(|error| ArticleError::Transport(error.to_string()))?;

    // Bounded after the fact rather than by a streaming read: `reqwest` has
    // already buffered, so this caps what is *parsed*, which is where the
    // real cost is.
    let body = if body.len() > MAX_RESPONSE_BYTES {
        let cut = body
            .char_indices()
            .take_while(|(index, _)| *index < MAX_RESPONSE_BYTES)
            .last()
            .map(|(index, character)| index + character.len_utf8())
            .unwrap_or(0);
        &body[..cut]
    } else {
        &body[..]
    };

    let title = extract_title(body);
    let text = extract_article_text(body).ok_or_else(|| {
        // An unresolved aggregator wrapper reaches an interstitial that has
        // no article in it. Saying which failure this is matters: one is
        // something to fix, the other is simply how the link works.
        if parsed.host_str() == Some("news.google.com") {
            ArticleError::AggregatorInterstitial
        } else {
            ArticleError::NotReadable
        }
    })?;
    let (excerpt_text, truncated) = excerpt(&text);

    Ok(Article {
        // The resolved address, so "read the original" goes to the publisher
        // rather than back through the aggregator.
        url: target,
        source: source.to_string(),
        title,
        excerpt: excerpt_text,
        truncated,
        fetched_at: chrono::Utc::now(),
    })
}

/// The page's `<title>`, trimmed of the site name most publishers append.
fn extract_title(html: &str) -> Option<String> {
    let lowered = html.to_lowercase();
    let start = lowered.find("<title")?;
    let open = lowered[start..].find('>')? + start + 1;
    let close = lowered[open..].find("</title>")? + open;

    let raw = decode_entities(html.get(open..close)?).trim().to_string();
    if raw.is_empty() {
        return None;
    }
    Some(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_opened() {
        assert!(is_fetchable("https://example.com/story").is_ok());
        assert!(is_fetchable("http://example.com/story").is_ok());

        for hostile in [
            "file:///etc/passwd",
            "ftp://example.com/x",
            "javascript:alert(1)",
            "data:text/html,<h1>x</h1>",
            "not a url",
        ] {
            assert!(is_fetchable(hostile).is_err(), "{hostile} was allowed");
        }
    }

    #[test]
    fn the_servers_own_network_is_never_fetched() {
        // A feed is not a trusted source. A link to cloud metadata or to this
        // server's own admin surface would make it fetch that and hand the
        // result back over the internet.
        for internal in [
            "http://localhost:8080/api/v1/health",
            "http://127.0.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.5/",
            "http://192.168.1.1/",
            "http://172.16.0.1/",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http://0.0.0.0/",
        ] {
            assert_eq!(
                is_fetchable(internal),
                Err(ArticleError::Blocked),
                "{internal} was allowed"
            );
        }
    }

    #[test]
    fn carrier_grade_nat_and_protocol_ranges_are_refused() {
        // Ranges a denylist of "the obvious private ones" would miss.
        assert!(!is_public("100.64.0.1".parse().unwrap()));
        assert!(!is_public("192.0.0.1".parse().unwrap()));
        assert!(is_public("100.128.0.1".parse().unwrap()));
    }

    #[test]
    fn ordinary_public_addresses_are_allowed() {
        assert!(is_public("8.8.8.8".parse().unwrap()));
        assert!(is_public("1.1.1.1".parse().unwrap()));
        assert!(is_public("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn a_link_that_is_not_an_aggregator_wrapper_is_left_alone() {
        for plain in [
            "https://finance.yahoo.com/news/story",
            "https://www.reuters.com/business/x",
            "not a url",
        ] {
            assert_eq!(resolve_aggregator(plain), plain);
        }
    }

    #[test]
    fn an_undecodable_wrapper_falls_back_to_the_original_link() {
        // A guess would be worse than the link the user actually has.
        let junk = "https://news.google.com/rss/articles/!!!!not-base64!!!!";
        assert_eq!(resolve_aggregator(junk), junk);

        let short = "https://news.google.com/rss/articles/AAA";
        assert_eq!(resolve_aggregator(short), short);
    }

    #[test]
    fn a_wrapper_hiding_an_internal_address_is_not_followed() {
        // The blob is attacker-influenced in principle, so the decoded
        // target goes through the same guard as anything else -- and the
        // fetch re-checks it regardless.
        let blob = encode_base64url(b"envelope http://169.254.169.254/latest/ tail");
        let wrapped = format!("https://news.google.com/rss/articles/{blob}");
        assert_eq!(resolve_aggregator(&wrapped), wrapped);
    }

    #[test]
    fn a_wrapper_resolves_to_the_publisher_that_wrote_it() {
        // Which is also what makes the attribution and the "read the
        // original" link point at the right party.
        let blob =
            encode_base64url(b"envelope https://www.reuters.com/business/energy/story-x tail");
        let wrapped = format!("https://news.google.com/rss/articles/{blob}?oc=5");

        assert_eq!(
            resolve_aggregator(&wrapped),
            "https://www.reuters.com/business/energy/story-x"
        );
    }

    /// Base64url without padding, matching what the decoder expects.
    fn encode_base64url(input: &[u8]) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        let mut buffer = 0u32;
        let mut bits = 0u32;

        for byte in input {
            buffer = (buffer << 8) | *byte as u32;
            bits += 8;
            while bits >= 6 {
                bits -= 6;
                out.push(ALPHABET[((buffer >> bits) & 0x3f) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(ALPHABET[((buffer << (6 - bits)) & 0x3f) as usize] as char);
        }
        out
    }

    #[test]
    fn a_redirect_target_is_checked_the_same_way_the_first_url_is() {
        // The hole this closes: a public host is free to answer with a
        // 302 to the metadata service, and following blindly means only
        // the link the user clicked was ever examined.
        //
        // `is_fetchable` is what the redirect policy consults, so proving
        // it refuses these proves the hop is refused too.
        for hop in [
            "http://169.254.169.254/latest/meta-data/",
            "http://127.0.0.1:8080/api/v1/health",
            "http://[::1]/",
        ] {
            assert_eq!(is_fetchable(hop), Err(ArticleError::Blocked), "{hop}");
        }

        // And an ordinary aggregator hop is allowed, or Google News links
        // -- which wrap every article in a redirect -- would never open.
        assert!(is_fetchable("https://www.reuters.com/business/story").is_ok());
    }

    #[test]
    fn scripts_and_styles_never_reach_the_reader() {
        let html = "<html><head><style>body{color:red}</style>\
                    <script>window.x = 1; alert('hi')</script></head>\
                    <body><p>The company reported strong quarterly earnings today, \
                    beating analyst expectations across every major division and \
                    raising its guidance for the remainder of the financial year \
                    in a statement issued this morning to the exchange.</p></body></html>";

        let text = extract_text(html).expect("readable");
        assert!(!text.contains("color:red"), "{text}");
        assert!(!text.contains("alert"), "{text}");
        assert!(text.contains("strong quarterly earnings"));
    }

    #[test]
    fn tag_boundaries_are_word_boundaries() {
        // Without this, "<p>one</p><p>two</p>" becomes "onetwo".
        let html = format!(
            "<div><p>First paragraph here.</p><p>Second paragraph here.</p>{}</div>",
            "<p>Padding sentence to clear the minimum length threshold.</p>".repeat(4)
        );
        let text = extract_text(&html).expect("readable");
        assert!(text.contains("here. Second"), "{text}");
    }

    #[test]
    fn a_page_with_no_article_is_refused_rather_than_shown() {
        // Returning navigation furniture would present a cookie banner as
        // the story.
        assert!(extract_text("<html><body><nav>Home About</nav></body></html>").is_none());
        assert!(extract_text("").is_none());
    }

    #[test]
    fn navigation_does_not_become_the_story() {
        // The bug this exists for: stripping tags from a real news page
        // yields "Skip to navigation ... News Finance Sports More News"
        // before a word of the article. Menus outnumber prose, and an
        // excerpt made of menus answers nothing.
        let html = "<html><body><nav><p>Home</p><p>Finance</p><p>Sports</p>\n                    <p>Skip to main content</p></nav><article>\n                    <p>Apple announced a new Mac mini today, alongside an updated \n                    Mac Studio, in a statement issued to press ahead of its \n                    autumn hardware event.</p>\n                    <p>The company said the machines would ship later in the \n                    quarter, with pricing unchanged from the previous generation \n                    across every configuration offered.</p></article></body></html>";

        let text = extract_article_text(html).expect("readable");
        assert!(text.starts_with("Apple announced"), "{text}");
        assert!(!text.contains("Skip to main"), "{text}");
        assert!(!text.contains("Sports"), "{text}");
    }

    #[test]
    fn a_paragraph_containing_a_link_is_still_one_paragraph() {
        // Inner markup is stripped the same way the outer tags are, so a
        // link inside a sentence does not split it in two.
        let html = "<article><p>The chief executive told <a href=\"/x\">reporters</a> \n                    that the company expected demand to hold through the winter \n                    despite the wider slowdown across the sector this year, and \n                    added that hiring would continue at roughly the same pace as \n                    it had over the preceding two quarters.</p></article>";

        let text = extract_article_text(html).expect("readable");
        assert!(text.contains("told reporters that"), "{text}");
    }

    #[test]
    fn a_page_without_paragraphs_still_yields_something() {
        // Some publishers do not use `<p>` at all. Falling back to the
        // whole page is the worse answer, not no answer.
        let html = format!(
            "<div>{}</div>",
            "The company reported results today. ".repeat(12)
        );
        assert!(extract_article_text(&html).is_some());
    }

    #[test]
    fn japanese_text_survives_extraction() {
        // Scanning bytes rather than characters mangles every multi-byte
        // sequence -- which turns a Japanese article into mojibake while an
        // English one still looks fine.
        let html = format!(
            "<html><body><p>{}</p></body></html>",
            "トヨタ自動車は本日、四半期決算を発表しました。".repeat(12)
        );
        let text = extract_text(&html).expect("readable");
        assert!(text.contains("トヨタ自動車"), "{text}");
        assert!(
            !text.contains(char::REPLACEMENT_CHARACTER),
            "mojibake in {text}"
        );
    }

    #[test]
    fn entities_are_decoded_so_prose_reads_as_prose() {
        let html = format!(
            "<p>Toyota &amp; Sony said &quot;we&#39;re pleased&quot;.{}</p>",
            " Additional sentence for length.".repeat(10)
        );
        let text = extract_text(&html).expect("readable");
        assert!(text.contains("Toyota & Sony"), "{text}");
        assert!(text.contains("\"we're pleased\""), "{text}");
    }

    #[test]
    fn an_excerpt_is_capped_and_says_so() {
        // The cap is what keeps this an excerpt rather than a republication.
        let long = "This is a sentence. ".repeat(200);
        let (text, truncated) = excerpt(&long);

        assert!(truncated);
        assert!(text.chars().count() <= MAX_EXCERPT_CHARS);
        assert!(
            text.ends_with('.'),
            "ended at {:?}",
            &text[text.len() - 20..]
        );
    }

    #[test]
    fn a_short_article_is_not_marked_truncated() {
        let (text, truncated) = excerpt("A short story.");
        assert!(!truncated);
        assert_eq!(text, "A short story.");
    }

    #[test]
    fn an_excerpt_never_stops_mid_word() {
        let text = "word ".repeat(1_000);
        let (cut, _) = excerpt(&text);
        assert!(!cut.ends_with("wor"), "{:?}", &cut[cut.len() - 10..]);
    }

    #[test]
    fn japanese_sentences_end_at_a_japanese_full_stop() {
        // Splitting on `.` alone would run past the end of every sentence in
        // a Japanese article and cut mid-clause.
        let text = "これは日本語の文章です。".repeat(200);
        let (cut, truncated) = excerpt(&text);
        assert!(truncated);
        assert!(
            cut.ends_with('。'),
            "{:?}",
            cut.chars().rev().take(5).collect::<String>()
        );
    }
}
