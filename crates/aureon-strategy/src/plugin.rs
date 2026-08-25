//! Shareable strategy bundles.
//!
//! A plugin is a JSON document carrying one or more [`Strategy`] values plus
//! the metadata needed to show a user what they are about to install. There is
//! no code in it, by design: a plugin cannot execute anything the strategy
//! engine does not already do, so installing one from a stranger cannot run
//! arbitrary logic on the machine. The cost is that a plugin can only express
//! what the rule language expresses — which is the right trade for something
//! that moves money.
//!
//! Three properties are enforced rather than documented:
//!
//! 1. **Everything arrives switched off.** [`InstallPlan`] disables every
//!    strategy it installs. Installing a bot must never start one.
//! 2. **Ids are namespaced.** An installed strategy's id is prefixed with the
//!    plugin's, so a plugin cannot overwrite a strategy the user wrote, and
//!    two plugins cannot collide with each other.
//! 3. **Guards survive.** [`Capabilities`] reports what the bundle would be
//!    permitted to do, computed from the strategies themselves, so the install
//!    screen shows facts rather than the author's description of them.

use serde::{Deserialize, Serialize};

use crate::rules::{Action, Sizing, Strategy, StrategyIssue};

/// The plugin format this build writes and understands.
///
/// Bumped only for a change that older builds could not read correctly.
pub const PLUGIN_FORMAT_VERSION: u32 = 1;

/// Separates the plugin id from the strategy's own id in an installed id.
///
/// A character that cannot appear in a hand-written id, so splitting an
/// installed id back apart is unambiguous.
pub const ID_SEPARATOR: &str = "::";

/// The most strategies one bundle may carry.
///
/// Not a technical limit — a guard against a document that would take a user
/// past the point of being able to review what they are installing.
pub const MAX_STRATEGIES_PER_PLUGIN: usize = 25;

/// A shareable bundle of strategies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Stable identifier, e.g. `trend-pack`. Lowercase, no spaces.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// The author's version, shown to the user. Free-form on purpose: it is
    /// for humans, and [`format_version`](Self::format_version) is the field
    /// that governs compatibility.
    #[serde(default = "default_version")]
    pub version: String,
    /// Which plugin format this document is written in.
    #[serde(default = "default_format_version")]
    pub format_version: u32,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub strategies: Vec<Strategy>,
}

fn default_version() -> String {
    "1.0.0".to_string()
}

fn default_format_version() -> u32 {
    PLUGIN_FORMAT_VERSION
}

/// What a bundle would be allowed to do, derived from its strategies.
///
/// Shown before installing. Every field is computed from the strategy
/// documents, never from prose the author supplied, so it cannot flatter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Symbols the strategies name.
    pub symbols: Vec<String>,
    /// Asset classes touched, e.g. `stock`, `crypto`.
    pub asset_classes: Vec<String>,
    /// True when any rule can open a position.
    pub can_buy: bool,
    /// True when any rule can close or reduce one.
    pub can_sell: bool,
    /// The largest share of equity any single position could become.
    pub max_position_fraction: f64,
    /// True when every strategy leaves the risk engine's veto in place.
    pub respects_risk_engine: bool,
    /// True when every strategy only trades while the exchange is open.
    pub only_when_market_open: bool,
    /// Strategies with no stop loss configured, by name. Empty is the good case.
    pub without_stop_loss: Vec<String>,
}

/// The result of checking a manifest against this build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginReview {
    pub valid: bool,
    /// Blocking problems. Non-empty means the plugin cannot be installed.
    pub issues: Vec<StrategyIssue>,
    /// Things a user should see but which do not block installation.
    pub warnings: Vec<String>,
    pub capabilities: Capabilities,
}

impl PluginManifest {
    /// Wrap strategies the user already has into a bundle they can share.
    pub fn from_strategies(
        id: impl Into<String>,
        name: impl Into<String>,
        strategies: Vec<Strategy>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            author: String::new(),
            version: default_version(),
            format_version: PLUGIN_FORMAT_VERSION,
            tags: Vec::new(),
            homepage: None,
            strategies,
        }
    }

    /// Everything wrong with this bundle, plus what it would be able to do.
    ///
    /// Returns every problem at once so an import screen can list them rather
    /// than revealing one per attempt.
    pub fn review(&self) -> PluginReview {
        let mut issues = Vec::new();
        let issue = |field: &str, message: &str| StrategyIssue {
            field: field.to_string(),
            message: message.to_string(),
        };

        if !is_valid_id(&self.id) {
            issues.push(issue(
                "id",
                "a plugin id must be 2-64 characters of lowercase letters, digits, '-' or '_'",
            ));
        }
        if self.name.trim().is_empty() {
            issues.push(issue("name", "a plugin needs a name"));
        }
        if self.format_version > PLUGIN_FORMAT_VERSION {
            issues.push(issue(
                "format_version",
                &format!(
                    "this plugin needs format version {}, but this build understands {}",
                    self.format_version, PLUGIN_FORMAT_VERSION
                ),
            ));
        }
        if self.strategies.is_empty() {
            issues.push(issue(
                "strategies",
                "a plugin must carry at least one strategy",
            ));
        }
        if self.strategies.len() > MAX_STRATEGIES_PER_PLUGIN {
            issues.push(issue(
                "strategies",
                &format!(
                    "a plugin may carry at most {MAX_STRATEGIES_PER_PLUGIN} strategies, \
                     and this one carries {}",
                    self.strategies.len()
                ),
            ));
        }

        // A duplicate id inside one bundle would silently install one strategy
        // over another, so it is a hard error rather than a warning.
        let mut seen: Vec<&str> = Vec::new();
        for (index, strategy) in self.strategies.iter().enumerate() {
            if seen.contains(&strategy.id.as_str()) {
                issues.push(issue(
                    &format!("strategies[{index}].id"),
                    &format!("'{}' appears more than once in this plugin", strategy.id),
                ));
            }
            seen.push(&strategy.id);

            if !is_valid_id(&strategy.id) {
                issues.push(issue(
                    &format!("strategies[{index}].id"),
                    "a strategy id must be 2-64 characters of lowercase letters, digits, '-' or '_'",
                ));
            }

            // Each strategy must stand on its own: an invalid one would be
            // installed as un-runnable, which is worse than refusing it.
            for problem in strategy.validate() {
                issues.push(issue(
                    &format!("strategies[{index}].{}", problem.field),
                    &problem.message,
                ));
            }
        }

        let capabilities = self.capabilities();
        let mut warnings = Vec::new();

        if !capabilities.respects_risk_engine {
            warnings.push(
                "A strategy in this plugin turns off the risk engine's veto, so it can open \
                 a position the risk engine would have refused."
                    .to_string(),
            );
        }
        if !capabilities.only_when_market_open {
            warnings.push(
                "A strategy in this plugin trades outside exchange hours, where the last \
                 price is stale and fills are modelled rather than real."
                    .to_string(),
            );
        }
        if !capabilities.without_stop_loss.is_empty() {
            warnings.push(format!(
                "No stop loss is configured for: {}. A losing position in these is closed \
                 only when a rule says so.",
                capabilities.without_stop_loss.join(", ")
            ));
        }
        if capabilities.max_position_fraction > 0.5 {
            warnings.push(format!(
                "A single position may reach {:.0}% of the account.",
                capabilities.max_position_fraction * 100.0
            ));
        }
        if self.author.trim().is_empty() {
            warnings.push("This plugin does not say who wrote it.".to_string());
        }

        PluginReview {
            valid: issues.is_empty(),
            issues,
            warnings,
            capabilities,
        }
    }

    /// What this bundle would be permitted to do.
    pub fn capabilities(&self) -> Capabilities {
        let mut symbols: Vec<String> = Vec::new();
        let mut asset_classes: Vec<String> = Vec::new();
        let mut can_buy = false;
        let mut can_sell = false;
        let mut max_position_fraction: f64 = 0.0;
        let mut respects_risk_engine = true;
        let mut only_when_market_open = true;
        let mut without_stop_loss = Vec::new();

        for strategy in &self.strategies {
            for instrument in &strategy.instruments {
                if !symbols
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&instrument.symbol))
                {
                    symbols.push(instrument.symbol.clone());
                }
                if !asset_classes.contains(&instrument.asset_class) {
                    asset_classes.push(instrument.asset_class.clone());
                }
            }

            for rule in &strategy.rules {
                match rule.action {
                    Action::Buy { .. } => can_buy = true,
                    Action::Sell { .. } | Action::ClosePosition => can_sell = true,
                    Action::Hold => {}
                }
            }

            let guards = &strategy.guards;
            max_position_fraction = max_position_fraction.max(guards.max_position_fraction);
            respects_risk_engine &= guards.respect_risk_engine;
            only_when_market_open &= guards.only_when_market_open;

            // A rule-level `RiskFraction` sizing carries its own stop, so a
            // strategy sized that way is not unprotected even without a guard.
            let sized_with_stop = strategy.rules.iter().any(|rule| {
                matches!(
                    rule.action,
                    Action::Buy {
                        sizing: Sizing::RiskFraction { .. }
                    }
                )
            });
            if guards.stop_loss_pct.is_none() && !sized_with_stop {
                without_stop_loss.push(strategy.name.clone());
            }
        }

        symbols.sort();
        asset_classes.sort();

        Capabilities {
            symbols,
            asset_classes,
            can_buy,
            can_sell,
            max_position_fraction,
            respects_risk_engine,
            only_when_market_open,
            without_stop_loss,
        }
    }

    /// The strategies as they would be stored, or the reason they cannot be.
    ///
    /// The failure carries the whole review rather than a message, because a
    /// caller that cannot install still wants to show the user every problem.
    /// It is boxed only so the success path does not pay for its size.
    pub fn install_plan(&self) -> Result<InstallPlan, Box<PluginReview>> {
        let review = self.review();
        if !review.valid {
            return Err(Box::new(review));
        }

        let strategies = self
            .strategies
            .iter()
            .map(|strategy| {
                let mut installed = strategy.clone();
                installed.id = installed_id(&self.id, &strategy.id);
                // Nothing installed starts running. A user who wants this bot
                // trading has to say so afterwards, having seen what it does.
                installed.enabled = false;
                if installed.author.trim().is_empty() {
                    installed.author = self.author.clone();
                }
                installed
            })
            .collect();

        Ok(InstallPlan {
            plugin_id: self.id.clone(),
            strategies,
            warnings: review.warnings,
            capabilities: review.capabilities,
        })
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

/// Strategies ready to be written, with the warnings the user should see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstallPlan {
    pub plugin_id: String,
    /// Namespaced and disabled, ready to store.
    pub strategies: Vec<Strategy>,
    pub warnings: Vec<String>,
    pub capabilities: Capabilities,
}

/// A plugin that has been installed, without its strategy bodies.
///
/// Kept separately from the strategies so uninstalling knows what to remove
/// and the UI can show provenance for a bot the user did not write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledPlugin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    pub version: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub installed_at: chrono::DateTime<chrono::Utc>,
    /// Ids of the strategies this plugin owns, already namespaced.
    pub strategy_ids: Vec<String>,
    pub capabilities: Capabilities,
}

/// The id a plugin's strategy is stored under.
pub fn installed_id(plugin_id: &str, strategy_id: &str) -> String {
    format!("{plugin_id}{ID_SEPARATOR}{strategy_id}")
}

/// The plugin an installed strategy came from, if any.
pub fn plugin_of(strategy_id: &str) -> Option<&str> {
    strategy_id
        .split_once(ID_SEPARATOR)
        .map(|(plugin, _)| plugin)
}

/// Ids the user may write, and which survive a round trip through a path.
fn is_valid_id(id: &str) -> bool {
    (2..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets;
    use crate::rules::{Condition, Rule, StrategyGuards, StrategyInstrument};

    fn bundle(strategies: Vec<Strategy>) -> PluginManifest {
        let mut manifest = PluginManifest::from_strategies("trend-pack", "Trend Pack", strategies);
        manifest.author = "A Person".to_string();
        manifest
    }

    fn simple_strategy(id: &str) -> Strategy {
        let mut strategy = presets::momentum_breakout();
        strategy.id = id.to_string();
        strategy
    }

    #[test]
    fn a_bundle_of_presets_is_installable() {
        let review = bundle(vec![simple_strategy("momentum")]).review();
        assert!(review.valid, "issues: {:?}", review.issues);
    }

    #[test]
    fn installed_strategies_are_switched_off() {
        // The author shipped it enabled; installing must not honour that.
        let mut strategy = simple_strategy("momentum");
        strategy.enabled = true;

        let plan = bundle(vec![strategy]).install_plan().unwrap();
        assert!(
            !plan.strategies[0].enabled,
            "installing a plugin must never start a bot trading"
        );
    }

    #[test]
    fn installed_ids_are_namespaced_so_a_plugin_cannot_overwrite_your_own_bot() {
        // A plugin naming its strategy the same as one the user wrote.
        let plan = bundle(vec![simple_strategy("my-bot")])
            .install_plan()
            .unwrap();
        assert_eq!(plan.strategies[0].id, "trend-pack::my-bot");
        assert_ne!(plan.strategies[0].id, "my-bot");
        assert_eq!(plugin_of(&plan.strategies[0].id), Some("trend-pack"));
    }

    #[test]
    fn a_strategy_the_user_wrote_belongs_to_no_plugin() {
        assert_eq!(plugin_of("my-bot"), None);
    }

    #[test]
    fn a_duplicate_strategy_id_inside_one_plugin_is_rejected() {
        let review = bundle(vec![simple_strategy("same"), simple_strategy("same")]).review();
        assert!(!review.valid);
        assert!(review
            .issues
            .iter()
            .any(|issue| issue.message.contains("more than once")));
    }

    #[test]
    fn a_newer_format_version_is_refused_rather_than_half_understood() {
        let mut manifest = bundle(vec![simple_strategy("momentum")]);
        manifest.format_version = PLUGIN_FORMAT_VERSION + 1;

        let review = manifest.review();
        assert!(!review.valid);
        assert!(review
            .issues
            .iter()
            .any(|issue| issue.field == "format_version"));
    }

    #[test]
    fn an_invalid_strategy_blocks_the_whole_install() {
        let mut broken = simple_strategy("broken");
        broken.rules.clear();

        let review = bundle(vec![simple_strategy("fine"), broken]).review();
        assert!(!review.valid);
        assert!(review
            .issues
            .iter()
            .any(|issue| issue.field.starts_with("strategies[1]")));
    }

    #[test]
    fn ids_with_path_characters_are_refused() {
        for bad in ["../escape", "has space", "UPPER", "a", "with/slash"] {
            let mut manifest = bundle(vec![simple_strategy("momentum")]);
            manifest.id = bad.to_string();
            assert!(!manifest.review().valid, "'{bad}' should not be a valid id");
        }
    }

    #[test]
    fn capabilities_are_read_from_the_rules_not_the_description() {
        let mut strategy = simple_strategy("momentum");
        strategy.description = "This bot never buys anything, honest.".to_string();

        let capabilities = bundle(vec![strategy]).capabilities();
        assert!(
            capabilities.can_buy,
            "the description claimed otherwise, but a rule buys"
        );
    }

    #[test]
    fn turning_off_the_risk_engine_is_surfaced_as_a_warning() {
        let mut strategy = simple_strategy("momentum");
        strategy.guards.respect_risk_engine = false;

        let review = bundle(vec![strategy]).review();
        // Still installable -- it is the user's account -- but never silent.
        assert!(review.valid);
        assert!(!review.capabilities.respects_risk_engine);
        assert!(review
            .warnings
            .iter()
            .any(|warning| warning.contains("risk engine")));
    }

    #[test]
    fn a_missing_stop_loss_names_the_strategy_it_is_missing_from() {
        let mut strategy = simple_strategy("momentum");
        strategy.name = "Reckless".to_string();
        strategy.guards.stop_loss_pct = None;
        // Plain sizing, so nothing else supplies a stop.
        for rule in &mut strategy.rules {
            if let Action::Buy { sizing } = &mut rule.action {
                *sizing = Sizing::FractionOfCash { fraction: 0.2 };
            }
        }

        let review = bundle(vec![strategy]).review();
        assert_eq!(review.capabilities.without_stop_loss, vec!["Reckless"]);
        assert!(review
            .warnings
            .iter()
            .any(|warning| warning.contains("Reckless")));
    }

    #[test]
    fn risk_sized_entries_count_as_protected_without_a_guard() {
        let mut strategy = simple_strategy("momentum");
        strategy.guards.stop_loss_pct = None;
        for rule in &mut strategy.rules {
            if let Action::Buy { sizing } = &mut rule.action {
                *sizing = Sizing::RiskFraction {
                    risk_fraction: 0.01,
                    stop_loss_pct: 0.05,
                };
            }
        }

        let review = bundle(vec![strategy]).review();
        assert!(
            review.capabilities.without_stop_loss.is_empty(),
            "the sizing carries its own stop"
        );
    }

    #[test]
    fn a_bundle_survives_a_json_round_trip() {
        let manifest = bundle(vec![simple_strategy("momentum"), {
            let mut second = presets::dip_buyer();
            second.id = "reversion".to_string();
            second
        }]);

        let json = manifest.to_json().unwrap();
        let parsed = PluginManifest::from_json(&json).unwrap();
        assert_eq!(parsed, manifest);
    }

    #[test]
    fn an_older_document_without_the_newer_fields_still_loads() {
        // Only what version 1 strictly required.
        let json = r#"{
            "id": "minimal",
            "name": "Minimal",
            "strategies": [{
                "id": "only",
                "name": "Only",
                "instruments": [{"symbol": "AAPL", "asset_class": "stock"}],
                "timeframe": "h1",
                "rules": [{
                    "name": "buy",
                    "when": {"type": "always"},
                    "action": {"type": "buy", "sizing": {"type": "fraction_of_cash", "fraction": 0.1}}
                }]
            }]
        }"#;

        let manifest = PluginManifest::from_json(json).expect("a minimal document should parse");
        assert_eq!(manifest.format_version, PLUGIN_FORMAT_VERSION);
        assert!(manifest.review().valid, "{:?}", manifest.review().issues);
    }

    #[test]
    fn an_empty_bundle_is_refused() {
        assert!(!bundle(Vec::new()).review().valid);
    }

    #[test]
    fn the_author_is_inherited_by_a_strategy_that_names_nobody() {
        let mut strategy = simple_strategy("momentum");
        strategy.author = String::new();

        let plan = bundle(vec![strategy]).install_plan().unwrap();
        assert_eq!(plan.strategies[0].author, "A Person");
    }

    #[test]
    fn an_invalid_bundle_returns_its_review_rather_than_a_plan() {
        let mut manifest = bundle(vec![simple_strategy("momentum")]);
        manifest.name = "  ".to_string();

        let review = manifest
            .install_plan()
            .expect_err("this should not install");
        assert!(review.issues.iter().any(|issue| issue.field == "name"));
    }

    #[test]
    fn a_bundle_larger_than_a_person_can_review_is_refused() {
        let strategies = (0..MAX_STRATEGIES_PER_PLUGIN + 1)
            .map(|index| simple_strategy(&format!("bot-{index}")))
            .collect();

        let review = bundle(strategies).review();
        assert!(!review.valid);
    }

    #[test]
    fn a_sell_only_bundle_reports_that_it_cannot_buy() {
        let strategy = Strategy {
            id: "exit-only".to_string(),
            name: "Exit Only".to_string(),
            description: String::new(),
            author: String::new(),
            version: "1".to_string(),
            instruments: vec![StrategyInstrument {
                symbol: "BTCUSD".to_string(),
                asset_class: "crypto".to_string(),
                exchange: None,
            }],
            timeframe: aureon_core::Timeframe::H1,
            rules: vec![Rule {
                name: "flatten".to_string(),
                description: String::new(),
                when: Condition::HasPosition,
                action: Action::ClosePosition,
                enabled: true,
            }],
            guards: StrategyGuards::default(),
            enabled: false,
        };

        let capabilities = bundle(vec![strategy]).capabilities();
        assert!(!capabilities.can_buy);
        assert!(capabilities.can_sell);
        assert_eq!(capabilities.asset_classes, vec!["crypto"]);
    }
}
