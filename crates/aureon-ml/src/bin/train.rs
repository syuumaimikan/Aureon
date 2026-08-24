//! Train Aureon's custom model on real market data.
//!
//! ```text
//! cargo run -p aureon-ml --bin aureon-train -- \
//!     --symbol 7203 --asset-class stock --exchange TSE \
//!     --timeframe d1 --bars 500 --horizon 5
//! ```
//!
//! Candles come from the same provider the API uses, so the model is fitted on
//! exactly the data it will later see at inference time.

use std::{path::PathBuf, sync::Arc};

use aureon_core::{AssetClass, InstrumentId, Timeframe};
use aureon_market::{
    HistoricalBarsRequest, MarketDataService, YahooFinanceMarketDataProvider,
};
use aureon_ml::{
    build_dataset, build_samples,
    features::FEATURE_DIM,
    infer::model_directory,
    model::ForecastNetConfig,
    save, train,
    train::{ModelManifest, TrainingConfig},
    TrainingBackend,
};
use burn::module::AutodiffModule;
use chrono::{Duration, Utc};

struct Args {
    symbol: String,
    asset_class: AssetClass,
    exchange: Option<String>,
    timeframe: Timeframe,
    bars: usize,
    horizon: usize,
    epochs: usize,
    output_root: PathBuf,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut symbol = "AAPL".to_string();
        let mut asset_class = "stock".to_string();
        let mut exchange: Option<String> = None;
        let mut timeframe = "d1".to_string();
        let mut bars = 500usize;
        let mut horizon = 5usize;
        let mut epochs = 200usize;
        let mut output_root = PathBuf::from("ai/models");

        let mut arguments = std::env::args().skip(1);
        while let Some(flag) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("{flag} needs a value"))
            };

            match flag.as_str() {
                "--symbol" => symbol = value()?,
                "--asset-class" => asset_class = value()?,
                "--exchange" => exchange = Some(value()?),
                "--timeframe" => timeframe = value()?,
                "--bars" => {
                    bars = value()?
                        .parse()
                        .map_err(|_| "--bars must be a number".to_string())?
                }
                "--horizon" => {
                    horizon = value()?
                        .parse()
                        .map_err(|_| "--horizon must be a number".to_string())?
                }
                "--epochs" => {
                    epochs = value()?
                        .parse()
                        .map_err(|_| "--epochs must be a number".to_string())?
                }
                "--output" => output_root = PathBuf::from(value()?),
                "--help" | "-h" => {
                    print_usage();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        Ok(Self {
            symbol,
            asset_class: asset_class
                .parse()
                .map_err(|_| format!("unsupported asset class: {asset_class}"))?,
            exchange,
            timeframe: timeframe
                .parse()
                .map_err(|_| format!("unsupported timeframe: {timeframe}"))?,
            bars: bars.clamp(120, 5_000),
            horizon: horizon.clamp(1, 60),
            epochs: epochs.clamp(10, 5_000),
            output_root,
        })
    }
}

fn print_usage() {
    println!(
        "Train Aureon's custom model on real market data.\n\n\
         Options:\n  \
         --symbol <TICKER>        Symbol to train on (default AAPL)\n  \
         --asset-class <CLASS>    stock | crypto | etf | forex | commodity | index\n  \
         --exchange <CODE>        Exchange code, e.g. TSE or NASDAQ\n  \
         --timeframe <TF>         m1 | m5 | m15 | h1 | h4 | d1 | w1 (default d1)\n  \
         --bars <N>               Historical bars to fetch (default 500)\n  \
         --horizon <N>            Bars ahead to predict (default 5)\n  \
         --epochs <N>             Maximum training epochs (default 200)\n  \
         --output <DIR>           Model output root (default ai/models)"
    );
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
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

    let mut instrument = InstrumentId::new(&args.symbol, args.asset_class);
    if let Some(exchange) = args.exchange.as_deref() {
        instrument = instrument.with_exchange(exchange);
    }

    println!(
        "Fetching {} bars of {} for {} ...",
        args.bars, args.timeframe, instrument.symbol
    );

    let market = MarketDataService::new(Arc::new(YahooFinanceMarketDataProvider::default()));
    let end = Utc::now();
    // Ask for extra span: exchanges are closed on weekends and holidays, so a
    // request for N bars of calendar time returns considerably fewer bars.
    let span_multiplier = match args.asset_class {
        AssetClass::Crypto => 1.2,
        _ => 1.8,
    };
    let span_seconds =
        (args.timeframe.bar_duration().num_seconds() as f64 * args.bars as f64 * span_multiplier)
            as i64;
    let start = end - Duration::seconds(span_seconds);

    let response = market
        .fetch_historical_bars(HistoricalBarsRequest {
            instrument: instrument.clone(),
            timeframe: args.timeframe,
            start,
            end,
            limit: Some(args.bars),
        })
        .await?;
    let candles = response.candles;
    println!("Fetched {} candles.", candles.len());

    let samples = build_samples(&candles, args.horizon);
    if samples.is_empty() {
        eprintln!(
            "error: {} candles produced no training samples. \
             Need at least {} bars for a horizon of {}.",
            candles.len(),
            aureon_ml::MIN_HISTORY + args.horizon + 2,
            args.horizon
        );
        std::process::exit(1);
    }
    println!("Built {} samples ({FEATURE_DIM} features each).", samples.len());

    let Some(dataset) = build_dataset(samples, 0.2, args.horizon) else {
        eprintln!("error: not enough samples for a train/validation split.");
        std::process::exit(1);
    };
    println!(
        "Split chronologically: {} train / {} validation.",
        dataset.train_len(),
        dataset.validation_len()
    );

    let config = TrainingConfig {
        epochs: args.epochs,
        ..TrainingConfig::default()
    };
    let device = Default::default();
    println!("Training ...");
    let (model, report) = train::<TrainingBackend>(&dataset, &config, &device)?;

    println!("\n--- Training report ---");
    println!("epochs run          {} (best at {})", report.epochs_run, report.best_epoch);
    println!("validation loss     {:.6}", report.validation_loss);
    println!("validation MSE      {:.8}", report.validation_mse);
    println!("baseline MSE        {:.8}", report.baseline_mse);
    println!("skill score         {:+.4}", report.skill_score);
    println!("directional acc.    {:.2}%", report.directional_accuracy * 100.0);

    if report.skill_score <= 0.0 {
        println!(
            "\nNote: this model does not beat predicting the training mean. \
             That is a common and honest outcome on financial data -- it is \
             saved so you can inspect it, but treat its output as weak."
        );
    }

    let network_config = ForecastNetConfig::for_features()
        .with_hidden_dim(config.hidden_dim)
        .with_second_hidden_dim((config.hidden_dim / 2).max(8))
        .with_dropout(config.dropout);

    let manifest = ModelManifest {
        model_version: format!(
            "aureon-net-{}-{}-h{}",
            instrument.symbol.to_ascii_lowercase(),
            args.timeframe,
            args.horizon
        ),
        symbol: instrument.symbol.clone(),
        asset_class: instrument.asset_class.to_string(),
        timeframe: args.timeframe.to_string(),
        horizon: args.horizon,
        input_dim: FEATURE_DIM,
        hidden_dim: network_config.hidden_dim,
        second_hidden_dim: network_config.second_hidden_dim,
        dropout: network_config.dropout,
        scaler: dataset.scaler.clone(),
        report,
        trained_at: Utc::now(),
        candles_used: candles.len(),
    };

    let directory = model_directory(
        &args.output_root,
        &instrument.symbol,
        &args.timeframe.to_string(),
    );
    save(&model.valid(), &manifest, &directory)?;
    println!("\nSaved model to {}", directory.display());

    Ok(())
}
