//! Where a headline comes from, and how to ask for more of it.
//!
//! A market news wire is only useful if it can be narrowed. "Everything
//! happening everywhere" is noise; "Japanese business news, plus anything
//! about the four symbols I hold" is a usable feed.
//!
//! Region matters more than it looks. Google News serves genuinely different
//! stories per locale — a TSE ticker's coverage exists almost entirely in
//! Japanese, and asking for it in `en-US` returns a thin, delayed subset. So a
//! region carries a locale, and the locale is what the request is actually
//! built from.

use serde::{Deserialize, Serialize};

/// A news locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    /// English-language wire with no country bias.
    Global,
    UnitedStates,
    Japan,
    Europe,
    UnitedKingdom,
    China,
    Korea,
}

/// The regions offered, in the order a UI should list them.
pub const ALL_REGIONS: [Region; 7] = [
    Region::Global,
    Region::UnitedStates,
    Region::Japan,
    Region::Europe,
    Region::UnitedKingdom,
    Region::China,
    Region::Korea,
];

impl Region {
    /// The identifier used on the wire and in query strings.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::UnitedStates => "us",
            Self::Japan => "jp",
            Self::Europe => "eu",
            Self::UnitedKingdom => "uk",
            Self::China => "cn",
            Self::Korea => "kr",
        }
    }

    /// Google News locale parameters: interface language, country, edition.
    pub fn locale(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Global => ("en-US", "US", "US:en"),
            Self::UnitedStates => ("en-US", "US", "US:en"),
            // Japanese rather than English: most TSE coverage does not exist in
            // English, and what does arrives late and abridged.
            Self::Japan => ("ja", "JP", "JP:ja"),
            Self::Europe => ("en-GB", "DE", "DE:en"),
            Self::UnitedKingdom => ("en-GB", "GB", "GB:en"),
            Self::China => ("zh-CN", "CN", "CN:zh-Hans"),
            Self::Korea => ("ko", "KR", "KR:ko"),
        }
    }

    /// The language headlines from this region arrive in.
    ///
    /// Used to decide which sentiment vocabulary applies: scoring a Japanese
    /// headline with English keywords produces a confident zero, which reads
    /// as "neutral news" rather than "not understood".
    pub fn language(&self) -> &'static str {
        match self {
            Self::Japan => "ja",
            Self::China => "zh",
            Self::Korea => "ko",
            _ => "en",
        }
    }

    /// The search that stands in for "business news here".
    ///
    /// A topic-section feed would be tidier, but Google's topic ids are not
    /// stable across editions, and a query works in every locale.
    pub fn market_query(&self) -> &'static str {
        match self {
            Self::Global => "stock market OR global markets OR central bank",
            Self::UnitedStates => "US stock market OR Federal Reserve OR Wall Street",
            Self::Japan => "日経平均 OR 東京株式市場 OR 日銀",
            Self::Europe => "European markets OR European Central Bank OR euro zone economy",
            Self::UnitedKingdom => "FTSE OR Bank of England OR UK economy",
            Self::China => "中国股市 OR 人民银行 OR 中国经济",
            Self::Korea => "코스피 OR 한국은행 OR 한국 증시",
        }
    }

    /// A human-readable name, for a client with no translation of its own.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::UnitedStates => "United States",
            Self::Japan => "Japan",
            Self::Europe => "Europe",
            Self::UnitedKingdom => "United Kingdom",
            Self::China => "China",
            Self::Korea => "Korea",
        }
    }
}

impl std::str::FromStr for Region {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        // Accepts both the short code and a couple of obvious spellings,
        // because these arrive in a query string written by hand as often as
        // by a client.
        match value.trim().to_ascii_lowercase().as_str() {
            "global" | "world" | "all" => Ok(Self::Global),
            "us" | "usa" | "united_states" => Ok(Self::UnitedStates),
            "jp" | "japan" => Ok(Self::Japan),
            "eu" | "europe" => Ok(Self::Europe),
            "uk" | "gb" | "united_kingdom" => Ok(Self::UnitedKingdom),
            "cn" | "china" => Ok(Self::China),
            "kr" | "korea" | "south_korea" => Ok(Self::Korea),
            _ => Err(()),
        }
    }
}

/// The region an exchange's news belongs to.
///
/// Used to default the feed sensibly: opening a TSE ticker should not show a
/// wire of US headlines just because that is the alphabetical first choice.
pub fn region_for_exchange(exchange: Option<&str>) -> Region {
    match exchange.map(str::to_ascii_uppercase).as_deref() {
        Some("TSE") | Some("TYO") | Some("JPX") => Region::Japan,
        Some("LSE") => Region::UnitedKingdom,
        Some("XETRA") | Some("FWB") | Some("EURONEXT") => Region::Europe,
        Some("SSE") | Some("SZSE") | Some("HKEX") => Region::China,
        Some("KRX") | Some("KOSPI") => Region::Korea,
        Some("NASDAQ") | Some("NYSE") | Some("AMEX") | Some("ARCA") => Region::UnitedStates,
        // Crypto and anything unrecognised: no single country owns the story.
        _ => Region::Global,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_region_parses_back_from_its_own_identifier() {
        for region in ALL_REGIONS {
            assert_eq!(region.as_str().parse::<Region>(), Ok(region));
        }
    }

    #[test]
    fn common_spellings_are_accepted() {
        assert_eq!("Japan".parse(), Ok(Region::Japan));
        assert_eq!("  JP  ".parse(), Ok(Region::Japan));
        assert_eq!("usa".parse(), Ok(Region::UnitedStates));
        assert_eq!("nowhere".parse::<Region>(), Err(()));
    }

    #[test]
    fn japanese_news_is_requested_in_japanese() {
        // Not a preference: TSE coverage in `en-US` is a thin, delayed subset
        // of what exists, so an English request returns worse news.
        let (hl, gl, ceid) = Region::Japan.locale();
        assert_eq!((hl, gl, ceid), ("ja", "JP", "JP:ja"));
        assert_eq!(Region::Japan.language(), "ja");
    }

    #[test]
    fn a_tokyo_listing_defaults_to_japanese_news() {
        assert_eq!(region_for_exchange(Some("TSE")), Region::Japan);
        assert_eq!(region_for_exchange(Some("tse")), Region::Japan);
        assert_eq!(region_for_exchange(Some("NASDAQ")), Region::UnitedStates);
    }

    #[test]
    fn crypto_and_unknown_venues_fall_back_to_the_global_wire() {
        // A crypto story is not a US story, and guessing a country would put
        // the reader in the wrong edition.
        assert_eq!(region_for_exchange(None), Region::Global);
        assert_eq!(region_for_exchange(Some("BINANCE")), Region::Global);
    }

    #[test]
    fn each_regions_query_is_written_in_that_regions_language() {
        // A Japanese-language query against the JP edition is what actually
        // returns Japanese market news; an English one returns very little.
        assert!(Region::Japan.market_query().contains('日'));
        assert!(Region::Korea.market_query().contains('코'));
        assert!(Region::China.market_query().contains('中'));
    }
}
