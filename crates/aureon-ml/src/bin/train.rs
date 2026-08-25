//! Train Aureon's custom models on real market data.
//!
//! One instrument:
//!
//! ```text
//! cargo run -p aureon-ml --bin aureon-train -- \
//!     --symbol 7203 --asset-class stock --exchange TSE \
//!     --timeframe d1 --bars 700 --horizon 5
//! ```
//!
//! Or a whole reproducible batch from a recipe:
//!
//! ```text
//! cargo run -p aureon-ml --bin aureon-train -- \
//!     --recipe ai/training/recipes/jp-large-cap-daily.json
//! ```
//!
//! Candles come from the same provider the API uses, so a model never sees
//! differently-shaped data at inference time than it was fitted on.

use std::path::PathBuf;

use aureon_core::{AssetClass, InstrumentId, Timeframe};
use aureon_ml::{
    infer::model_directory,
    pipeline::{live_market_service, train_instrument},
    recipe::{summarize, RecipeOutcome, RecipeReport, TrainingRecipe},
    save,
    train::TrainingConfig,
    TrainingReport,
};
use chrono::Utc;

struct Args {
    recipe: Option<PathBuf>,
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    timeframe: String,
    bars: usize,
    horizon: usize,
    epochs: Option<usize>,
    output_root: PathBuf,
    report_dir: PathBuf,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut args = Self {
            recipe: None,
            symbol: "AAPL".to_string(),
            asset_class: "stock".to_string(),
            exchange: None,
            timeframe: "d1".to_string(),
            bars: 700,
            horizon: 5,
            epochs: None,
            output_root: PathBuf::from("ai/models"),
            report_dir: PathBuf::from("ai/training/reports"),
        };

        let mut arguments = std::env::args().skip(1);
        while let Some(flag) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("{flag} needs a value"))
            };

            match flag.as_str() {
                "--recipe" => args.recipe = Some(PathBuf::from(value()?)),
                "--symbol" => args.symbol = value()?,
                "--asset-class" => args.asset_class = value()?,
                "--exchange" => args.exchange = Some(value()?),
                "--timeframe" => args.timeframe = value()?,
                "--bars" => {
                    args.bars = value()?
                        .parse()
                        .map_err(|_| "--bars must be a number".to_string())?
                }
                "--horizon" => {
                    args.horizon = value()?
                        .parse()
                        .map_err(|_| "--horizon must be a number".to_string())?
                }
                "--epochs" => {
                    args.epochs = Some(
                        value()?
                            .parse()
                            .map_err(|_| "--epochs must be a number".to_string())?,
                    )
                }
                "--output" => args.output_root = PathBuf::from(value()?),
                "--reports" => args.report_dir = PathBuf::from(value()?),
                "--help" | "-h" => {
                    print_usage();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        args.bars = args.bars.clamp(120, 5_000);
        args.horizon = args.horizon.clamp(1, 60);
        Ok(args)
    }
}

fn print_usage() {
    println!(
        "Train Aureon's custom models on real market data.\n\n\
         Batch mode:\n  \
         --recipe <FILE>          Train every instrument in a recipe\n\n\
         Single mode:\n  \
         --symbol <TICKER>        Symbol to train on (default AAPL)\n  \
         --asset-class <CLASS>    stock | crypto | etf | forex | commodity | index\n  \
         --exchange <CODE>        Exchange code, e.g. TSE or NASDAQ\n  \
         --timeframe <TF>         m1 | m5 | m15 | h1 | h4 | d1 | w1 (default d1)\n  \
         --bars <N>               Historical bars to fetch (default 700)\n  \
         --horizon <N>            Bars ahead to predict (default 5)\n\n\
         Both:\n  \
         --epochs <N>             Override the maximum training epochs\n  \
         --output <DIR>           Model output root (default ai/models)\n  \
         --reports <DIR>          Recipe report directory (default ai/training/reports)"
    );
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();

    let args = match Args::parse() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("error: {message}\n");
            print_usage();
            std::process::exit(2);
        }
    };

    match args.recipe.clone() {
        Some(path) => run_recipe(&args, &path).await,
        None => run_single(&args).await,
    }
}

async fn run_single(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    let asset_class = args.asset_class.parse::<AssetClass>()?;
    let timeframe = args.timeframe.parse::<Timeframe>()?;

    let mut instrument = InstrumentId::new(&args.symbol, asset_class);
    if let Some(exchange) = args.exchange.as_deref() {
        instrument = instrument.with_exchange(exchange);
    }

    let mut config = TrainingConfig::default();
    if let Some(epochs) = args.epochs {
        config.epochs = epochs.clamp(10, 5_000);
    }

    println!(
        "Training {} on {} bars of {} ...",
        instrument.symbol, args.bars, timeframe
    );

    let market = live_market_service();
    let artifacts = train_instrument(
        &market,
        &instrument,
        timeframe,
        args.bars,
        args.horizon,
        0.2,
        &config,
    )
    .await?;

    print_report(
        &instrument.symbol,
        &artifacts.report,
        artifacts.candles_used,
    );

    let directory = model_directory(
        &args.output_root,
        &instrument.symbol,
        &timeframe.to_string(),
    );
    save(&artifacts.model, &artifacts.manifest, &directory)?;
    println!("\nSaved model to {}", directory.display());

    Ok(())
}

async fn run_recipe(args: &Args, path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;

    let recipe = TrainingRecipe::load(path)?;
    let timeframe = recipe.timeframe()?;

    let mut config = recipe.training.clone();
    if let Some(epochs) = args.epochs {
        config.epochs = epochs.clamp(10, 5_000);
    }

    println!(
        "Recipe '{}' — {} instruments, {} bars of {}, horizon {}\n",
        recipe.name,
        recipe.instruments.len(),
        recipe.bars,
        recipe.timeframe,
        recipe.horizon
    );
    if !recipe.description.trim().is_empty() {
        println!("{}\n", recipe.description);
    }

    let market = live_market_service();
    let started_at = Utc::now();
    let mut outcomes = Vec::with_capacity(recipe.instruments.len());

    for (index, entry) in recipe.instruments.iter().enumerate() {
        let instrument = entry.to_instrument()?;
        print!(
            "[{}/{}] {:<10} ",
            index + 1,
            recipe.instruments.len(),
            instrument.symbol
        );
        // Flush so progress appears before the work, not after it finishes.
        let _ = std::io::stdout().flush();

        // One instrument failing -- a delisting, a data outage -- must not
        // abandon the rest of the batch.
        match train_instrument(
            &market,
            &instrument,
            timeframe,
            recipe.bars,
            recipe.horizon,
            recipe.validation_fraction,
            &config,
        )
        .await
        {
            Ok(artifacts) => {
                let directory = model_directory(
                    &args.output_root,
                    &instrument.symbol,
                    &timeframe.to_string(),
                );
                save(&artifacts.model, &artifacts.manifest, &directory)?;

                println!(
                    "skill {:+.4}   directional {:.1}%   ({} candles)",
                    artifacts.report.skill_score,
                    artifacts.report.directional_accuracy * 100.0,
                    artifacts.candles_used
                );

                outcomes.push(RecipeOutcome {
                    symbol: instrument.symbol.clone(),
                    asset_class: instrument.asset_class.to_string(),
                    exchange: instrument.exchange.clone(),
                    succeeded: true,
                    model_version: Some(artifacts.manifest.model_version.clone()),
                    candles_used: Some(artifacts.candles_used),
                    report: Some(artifacts.report),
                    error: None,
                });
            }
            Err(error) => {
                println!("skipped: {error}");
                outcomes.push(RecipeOutcome {
                    symbol: instrument.symbol.clone(),
                    asset_class: instrument.asset_class.to_string(),
                    exchange: instrument.exchange.clone(),
                    succeeded: false,
                    model_version: None,
                    candles_used: None,
                    report: None,
                    error: Some(error.to_string()),
                });
            }
        }
    }

    let summary = summarize(&outcomes);
    println!("\n--- Recipe summary ---");
    println!(
        "trained             {}/{}",
        summary.trained, summary.attempted
    );
    println!("failed              {}", summary.failed);
    println!(
        "beat baseline       {}/{}",
        summary.beat_baseline, summary.trained
    );
    println!("mean skill          {:+.4}", summary.mean_skill_score);
    println!("median skill        {:+.4}", summary.median_skill_score);
    println!(
        "mean directional    {:.2}%",
        summary.mean_directional_accuracy * 100.0
    );
    if let (Some(symbol), Some(score)) = (&summary.best_symbol, summary.best_skill_score) {
        println!("best                {symbol} ({score:+.4})");
    }

    if summary.beat_baseline == 0 && summary.trained > 0 {
        println!(
            "\nNote: no model in this batch beat predicting the training mean. \
             That is a common outcome on financial data, not necessarily a bug."
        );
    }

    let report = RecipeReport {
        recipe_name: recipe.name.clone(),
        timeframe: recipe.timeframe.clone(),
        horizon: recipe.horizon,
        started_at,
        finished_at: Utc::now(),
        outcomes,
        summary,
    };

    std::fs::create_dir_all(&args.report_dir)?;
    let report_path = args.report_dir.join(format!(
        "{}-{}.json",
        recipe.name,
        started_at.format("%Y%m%dT%H%M%SZ")
    ));
    std::fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;
    println!("\nWrote report to {}", report_path.display());

    Ok(())
}

fn print_report(symbol: &str, report: &TrainingReport, candles: usize) {
    println!("\n--- {symbol} ---");
    println!("candles used        {candles}");
    println!(
        "samples             {} train / {} validation",
        report.train_samples, report.validation_samples
    );
    println!(
        "epochs run          {} (best at {})",
        report.epochs_run, report.best_epoch
    );
    println!("validation MSE      {:.8}", report.validation_mse);
    println!("baseline MSE        {:.8}", report.baseline_mse);
    println!("skill score         {:+.4}", report.skill_score);
    println!(
        "directional acc.    {:.2}%",
        report.directional_accuracy * 100.0
    );

    if report.skill_score <= 0.0 {
        println!(
            "\nNote: this model does not beat predicting the training mean. \
             That is a common and honest outcome on financial data -- it is \
             saved so you can inspect it, but treat its output as weak."
        );
    }
}
