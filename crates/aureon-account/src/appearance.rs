//! How the workspace looks, and which panels it shows.
//!
//! Kept on the account rather than in browser storage on purpose: the point of
//! the account system is that a layout arranged on a desktop is the layout
//! that greets you on a phone. `localStorage` would make each device its own
//! island.
//!
//! Everything here is presentation. Nothing in this module can change what a
//! bot does, what an order costs, or what the risk engine allows — a panel a
//! user has hidden is still evaluated, it is simply not drawn. That separation
//! is what makes it safe to let the layout be fully user-controlled.

use serde::{Deserialize, Serialize};

use crate::error::{AccountError, Result};

/// Panels the workspace can show, by stable id.
///
/// The ids are the contract with the frontend. Adding one here without the
/// frontend knowing it is harmless — an unknown panel is skipped — but
/// renaming one would silently drop it from every saved layout, so they do not
/// change.
pub const KNOWN_PANELS: [&str; 18] = [
    "ai",
    "assistant",
    "screener",
    "trade",
    "portfolio",
    "alerts",
    "watchlist",
    "goals",
    "bots",
    "plugins",
    "backtest",
    "wire",
    "news",
    "appearance",
    "tax",
    "cryptoHoldings",
    "cryptoImport",
    "cryptoTransactions",
];

/// The colour scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    Dark,
    Light,
}

/// How tightly the workspace is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Compact,
    #[default]
    Comfortable,
}

/// Which direction green means.
///
/// Not a cosmetic choice. In Japan, Korea and much of East Asia red is the
/// colour of a rising price and blue or green of a falling one — the opposite
/// of the Western convention. Showing a Japanese trader a red candle for a
/// gain is not a theme preference, it is a misread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceColors {
    /// Green up, red down.
    #[default]
    GreenUp,
    /// Red up, blue down.
    RedUp,
    /// Blue up, orange down, for red/green colour blindness.
    Colorblind,
}

/// Everything about how the workspace is drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Appearance {
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub density: Density,
    #[serde(default)]
    pub price_colors: PriceColors,
    /// Accent colour as `#rrggbb`.
    #[serde(default = "default_accent")]
    pub accent: String,
    /// Panels to draw, in order. Unknown ids are ignored by the client.
    #[serde(default = "default_panel_order")]
    pub panel_order: Vec<String>,
    /// Panels the user has hidden. Still evaluated, simply not drawn.
    #[serde(default)]
    pub hidden_panels: Vec<String>,
    /// Base font size in pixels.
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    /// Show the AI forecast cone on the chart by default.
    #[serde(default = "default_true")]
    pub show_forecast: bool,
    /// Show volume bars by default.
    #[serde(default = "default_true")]
    pub show_volume: bool,
    /// How the price series is drawn.
    #[serde(default)]
    pub chart_style: ChartStyle,
}

/// How the price series is drawn.
///
/// Candles are the default because they carry four numbers per bar and this
/// is a trading app. The others are here because they are genuinely better
/// for different questions: a line is easier to read a long trend from, and
/// an area suits a glance at a portfolio's shape more than an OHLC bar does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChartStyle {
    #[default]
    Candles,
    /// Open-high-low-close bars: the same four numbers, less ink.
    Bars,
    /// Candles drawn as outlines, so a dense chart stays legible.
    HollowCandles,
    /// Candles averaged with the previous bar, which smooths single-bar noise
    /// at the cost of the open and close no longer being traded prices.
    HeikinAshi,
    /// Fixed-size bricks emitted on movement rather than on time, so the
    /// horizontal axis stops measuring anything.
    Renko,
    /// Close only.
    Line,
    /// Close, with the area beneath it filled.
    Area,
    /// Close, coloured by whether it is above or below the first value.
    Baseline,
}

impl ChartStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candles => "candles",
            Self::Bars => "bars",
            Self::HollowCandles => "hollow_candles",
            Self::HeikinAshi => "heikin_ashi",
            Self::Renko => "renko",
            Self::Line => "line",
            Self::Area => "area",
            Self::Baseline => "baseline",
        }
    }

    /// Whether the style shows more than the close.
    ///
    /// A line chart cannot show a wick, so anything that depends on the high
    /// and low of a bar — a candle-pattern annotation, say — has nothing to
    /// attach to and should say so rather than drawing on the close.
    pub fn shows_ohlc(self) -> bool {
        matches!(
            self,
            Self::Candles | Self::Bars | Self::HollowCandles | Self::HeikinAshi | Self::Renko
        )
    }

    /// Whether the style rewrites the horizontal axis.
    ///
    /// Renko bricks are emitted on movement, not on time, so anything indexed
    /// by bar — volume, trade markers, an indicator series — would land on the
    /// wrong brick and must be suppressed rather than drawn approximately.
    pub fn rewrites_time_axis(self) -> bool {
        matches!(self, Self::Renko)
    }

    pub fn all() -> [Self; 8] {
        [
            Self::Candles,
            Self::Bars,
            Self::HollowCandles,
            Self::HeikinAshi,
            Self::Renko,
            Self::Line,
            Self::Area,
            Self::Baseline,
        ]
    }
}

impl std::str::FromStr for ChartStyle {
    type Err = String;

    // Fully qualified: the crate has its own `Result` alias in scope, and the
    // trait wants the std one.
    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value.trim().to_lowercase().replace('-', "_").as_str() {
            "candles" | "candlestick" => Ok(Self::Candles),
            "bars" | "ohlc" => Ok(Self::Bars),
            "hollow_candles" | "hollow" => Ok(Self::HollowCandles),
            "heikin_ashi" | "heikinashi" | "ha" => Ok(Self::HeikinAshi),
            "renko" => Ok(Self::Renko),
            "line" => Ok(Self::Line),
            "area" => Ok(Self::Area),
            "baseline" => Ok(Self::Baseline),
            other => Err(format!("'{other}' is not a chart style")),
        }
    }
}

fn default_accent() -> String {
    "#4c8dff".to_string()
}

fn default_panel_order() -> Vec<String> {
    KNOWN_PANELS.iter().map(|id| id.to_string()).collect()
}

fn default_font_size() -> u32 {
    14
}

fn default_true() -> bool {
    true
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            density: Density::default(),
            price_colors: PriceColors::default(),
            accent: default_accent(),
            panel_order: default_panel_order(),
            hidden_panels: Vec::new(),
            font_size: default_font_size(),
            show_forecast: true,
            show_volume: true,
            chart_style: ChartStyle::default(),
        }
    }
}

/// Smallest and largest font size offered.
///
/// Bounded because the layout stops being usable outside this range, and a
/// value that arrives from a stale client should not be able to make the app
/// unreadable until the user finds a settings screen they can no longer see.
pub const MIN_FONT_SIZE: u32 = 11;
pub const MAX_FONT_SIZE: u32 = 22;

impl Appearance {
    pub fn validate(&self) -> Result<()> {
        if !is_hex_color(&self.accent) {
            return Err(AccountError::Invalid(format!(
                "accent must be a colour like #4c8dff, not '{}'",
                self.accent
            )));
        }
        if !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&self.font_size) {
            return Err(AccountError::Invalid(format!(
                "font_size must be between {MIN_FONT_SIZE} and {MAX_FONT_SIZE}"
            )));
        }
        // Hiding every panel leaves a workspace with nothing in it and no
        // obvious way back, so at least one has to stay.
        let visible = self
            .panel_order
            .iter()
            .filter(|id| !self.hidden_panels.contains(id))
            .count();
        if visible == 0 && !self.panel_order.is_empty() {
            return Err(AccountError::Invalid(
                "at least one panel must stay visible".to_string(),
            ));
        }
        Ok(())
    }

    /// The panels to draw, in order.
    ///
    /// A panel this build knows about but the saved order does not mention is
    /// appended rather than dropped: a user who saved a layout before a
    /// feature shipped should still see the new feature, not silently lose it.
    pub fn resolved_panels(&self) -> Vec<String> {
        let mut resolved: Vec<String> = self
            .panel_order
            .iter()
            .filter(|id| KNOWN_PANELS.contains(&id.as_str()))
            .filter(|id| !self.hidden_panels.contains(id))
            .cloned()
            .collect();

        for known in KNOWN_PANELS {
            let known = known.to_string();
            if !self.panel_order.contains(&known) && !self.hidden_panels.contains(&known) {
                resolved.push(known);
            }
        }

        resolved
    }
}

/// `#rrggbb`, case-insensitive.
fn is_hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_appearance_is_valid() {
        assert!(Appearance::default().validate().is_ok());
    }

    #[test]
    fn every_known_panel_is_shown_by_default() {
        let resolved = Appearance::default().resolved_panels();
        assert_eq!(resolved.len(), KNOWN_PANELS.len());
    }

    #[test]
    fn a_hidden_panel_is_not_drawn() {
        let appearance = Appearance {
            hidden_panels: vec!["backtest".to_string()],
            ..Appearance::default()
        };
        assert!(!appearance
            .resolved_panels()
            .contains(&"backtest".to_string()));
    }

    #[test]
    fn a_reordered_layout_keeps_its_order() {
        let appearance = Appearance {
            panel_order: vec!["bots".to_string(), "ai".to_string()],
            ..Appearance::default()
        };
        let resolved = appearance.resolved_panels();
        assert_eq!(resolved[0], "bots");
        assert_eq!(resolved[1], "ai");
    }

    #[test]
    fn a_panel_added_after_the_layout_was_saved_still_appears() {
        // Someone who arranged their workspace before plugins shipped should
        // find the plugins panel afterwards, not silently lose it.
        let appearance = Appearance {
            panel_order: vec!["ai".to_string(), "trade".to_string()],
            ..Appearance::default()
        };
        let resolved = appearance.resolved_panels();
        assert_eq!(&resolved[..2], &["ai".to_string(), "trade".to_string()]);
        assert!(resolved.contains(&"plugins".to_string()));
    }

    #[test]
    fn a_panel_this_build_does_not_know_is_skipped_rather_than_drawn() {
        // A layout saved by a newer build, opened by an older one.
        let appearance = Appearance {
            panel_order: vec!["ai".to_string(), "from-the-future".to_string()],
            ..Appearance::default()
        };
        assert!(!appearance
            .resolved_panels()
            .contains(&"from-the-future".to_string()));
    }

    #[test]
    fn hiding_a_panel_the_order_does_not_mention_still_hides_it() {
        let appearance = Appearance {
            panel_order: vec!["ai".to_string()],
            hidden_panels: vec!["news".to_string()],
            ..Appearance::default()
        };
        assert!(!appearance.resolved_panels().contains(&"news".to_string()));
    }

    #[test]
    fn hiding_everything_is_refused() {
        // There would be no way back: the settings screen lives in a panel.
        let appearance = Appearance {
            panel_order: KNOWN_PANELS.iter().map(|s| s.to_string()).collect(),
            hidden_panels: KNOWN_PANELS.iter().map(|s| s.to_string()).collect(),
            ..Appearance::default()
        };
        assert!(appearance.validate().is_err());
    }

    #[test]
    fn a_malformed_accent_is_refused() {
        for bad in ["blue", "#fff", "4c8dff", "#gggggg", "#4c8dff00"] {
            let appearance = Appearance {
                accent: bad.to_string(),
                ..Appearance::default()
            };
            assert!(appearance.validate().is_err(), "'{bad}' should be refused");
        }
        assert!(Appearance {
            accent: "#ABCDEF".to_string(),
            ..Appearance::default()
        }
        .validate()
        .is_ok());
    }

    #[test]
    fn an_unreadable_font_size_is_refused() {
        // A stale client must not be able to shrink the app past the point
        // where the settings screen can be found again.
        for bad in [0, 4, 60] {
            let appearance = Appearance {
                font_size: bad,
                ..Appearance::default()
            };
            assert!(appearance.validate().is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn red_up_is_available_because_it_is_the_convention_in_japan() {
        // Not a theme: showing a Japanese trader a red candle for a gain is a
        // misread, not a preference.
        let appearance = Appearance {
            price_colors: PriceColors::RedUp,
            ..Appearance::default()
        };
        assert!(appearance.validate().is_ok());
        let json = serde_json::to_string(&appearance).unwrap();
        assert!(json.contains("\"red_up\""));
    }

    #[test]
    fn an_older_stored_appearance_loads_with_the_new_fields_defaulted() {
        let appearance: Appearance = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(appearance.theme, Theme::Dark);
        assert_eq!(appearance.font_size, default_font_size());
        assert_eq!(appearance.price_colors, PriceColors::GreenUp);
        assert!(appearance.show_forecast);
        assert!(appearance.validate().is_ok());
    }

    #[test]
    fn an_empty_object_is_the_default_appearance() {
        // What an account written before this feature existed deserializes to.
        let appearance: Appearance = serde_json::from_str("{}").unwrap();
        assert_eq!(appearance, Appearance::default());
    }

    #[test]
    fn appearance_survives_a_json_round_trip() {
        let appearance = Appearance {
            theme: Theme::Light,
            density: Density::Compact,
            price_colors: PriceColors::Colorblind,
            accent: "#ff8800".to_string(),
            panel_order: vec!["bots".to_string(), "ai".to_string()],
            hidden_panels: vec!["backtest".to_string()],
            font_size: 16,
            show_forecast: false,
            show_volume: false,
            chart_style: ChartStyle::Line,
        };
        let json = serde_json::to_string(&appearance).unwrap();
        assert_eq!(
            serde_json::from_str::<Appearance>(&json).unwrap(),
            appearance
        );
    }
}

#[cfg(test)]
mod chart_style_tests {
    use super::*;

    #[test]
    fn candles_are_the_default() {
        // Four numbers per bar, in a trading app.
        assert_eq!(ChartStyle::default(), ChartStyle::Candles);
        assert_eq!(Appearance::default().chart_style, ChartStyle::Candles);
    }

    #[test]
    fn settings_saved_before_this_existed_still_load() {
        // An older row has no `chart_style`. Failing to parse it would lock a
        // user out of their own appearance settings entirely.
        let restored: Appearance = serde_json::from_str("{}").unwrap();
        assert_eq!(restored.chart_style, ChartStyle::Candles);
    }

    #[test]
    fn every_style_round_trips_through_its_name() {
        for style in ChartStyle::all() {
            assert_eq!(style.as_str().parse::<ChartStyle>(), Ok(style));
        }
    }

    #[test]
    fn the_names_a_client_might_send_are_accepted() {
        assert_eq!("candlestick".parse::<ChartStyle>(), Ok(ChartStyle::Candles));
        assert_eq!("OHLC".parse::<ChartStyle>(), Ok(ChartStyle::Bars));
        assert_eq!(
            "hollow-candles".parse::<ChartStyle>(),
            Ok(ChartStyle::HollowCandles)
        );
        assert!("pie".parse::<ChartStyle>().is_err());
    }

    #[test]
    fn only_the_bar_styles_carry_a_high_and_a_low() {
        // A line has no wick, so anything anchored to a bar's extremes has
        // nothing to attach to and must say so rather than using the close.
        for style in [
            ChartStyle::Candles,
            ChartStyle::Bars,
            ChartStyle::HollowCandles,
            ChartStyle::HeikinAshi,
            ChartStyle::Renko,
        ] {
            assert!(style.shows_ohlc(), "{style:?}");
        }
        for style in [ChartStyle::Line, ChartStyle::Area, ChartStyle::Baseline] {
            assert!(!style.shows_ohlc(), "{style:?}");
        }
    }

    #[test]
    fn a_style_serialises_in_snake_case() {
        assert_eq!(
            serde_json::to_string(&ChartStyle::HollowCandles).unwrap(),
            "\"hollow_candles\""
        );
    }

    #[test]
    fn the_derived_styles_are_accepted_under_the_names_a_client_may_use() {
        assert_eq!(
            "heikin-ashi".parse::<ChartStyle>(),
            Ok(ChartStyle::HeikinAshi)
        );
        assert_eq!(
            "HeikinAshi".parse::<ChartStyle>(),
            Ok(ChartStyle::HeikinAshi)
        );
        assert_eq!("ha".parse::<ChartStyle>(), Ok(ChartStyle::HeikinAshi));
        assert_eq!("Renko".parse::<ChartStyle>(), Ok(ChartStyle::Renko));
    }

    #[test]
    fn only_renko_rewrites_the_time_axis() {
        // Volume, trade markers and indicator series are all indexed by bar.
        // Anything that rewrites the axis has to suppress them rather than
        // draw them against bricks they do not correspond to.
        assert!(ChartStyle::Renko.rewrites_time_axis());
        for style in ChartStyle::all() {
            if style != ChartStyle::Renko {
                assert!(!style.rewrites_time_axis(), "{style:?}");
            }
        }
    }
}
