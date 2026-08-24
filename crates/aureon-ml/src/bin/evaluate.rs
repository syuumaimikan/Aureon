//! Score a saved model against freshly fetched data.
//!
//! ```text
//! cargo run -p aureon-ml --bin aureon-evaluate -- --symbol AAPL --timeframe d1
//! ```
//!
//! Training reports a validation score from the split it was fitted on. This
//! re-scores the model on data pulled *now*, which is the only way to see
//! whether it has decayed since — a model that scored well in March and is
//! worthless in August looks identical in its manifest.

use std::path::PathBuf;

use aureon_core::{AssetClass, InstrumentId, Timeframe};
use aureon_ml::{
    build_samples,
    infer::model_directory,
    pipeline::{fetch_candles, live_market_service},
    InferenceBackend, TrainedModel,
};
use chrono::Utc;
use serde::Serialize;

struct Args {
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    timeframe: String,
    bars: usize,
    model_root: PathBuf,
    report_dir: Option<PathBuf>,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut args = Self {
            symbol: "AAPL".to_string(),
            asset_class: "stock".to_string(),
            exchange: None,
            timeframe: "d1".to_string(),
            bars: 400,
            model_root: PathBuf::from("ai/models"),
            report_dir: None,
        };

        let mut arguments = std::env::args().skip(1);
        while let Some(flag) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("{flag} needs a value"))
            };

            match flag.as_str() {
                "--symbol" => args.symbol = value()?,
                "--asset-class" => args.asset_class = value()?,
                "--exchange" => args.exchange = Some(value()?),
                "--timeframe" => args.timeframe = value()?,
                "--bars" => {
                    args.bars = value()?
                        .parse()
                        .map_err(|_| "--bars must be a number".to_string())?
                }
                "--models" => args.model_root = PathBuf::from(value()?),
                "--reports" => args.report_dir = Some(PathBuf::from(value()?)),
                "--help" | "-h" => {
                    print_usage();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        args.bars = args.bars.clamp(120, 5_000);
        Ok(args)
    }
}

fn print_usage() {
    println!(
        "Evaluate a trained Aureon model on fresh market data.\n\n\
         Options:\n  \
         --symbol <TICKER>        Symbol to evaluate (default AAPL)\n  \
         --asset-class <CLASS>    stock | crypto | etf | forex | commodity | index\n  \
         --exchange <CODE>        Exchange code, e.g. TSE or NASDAQ\n  \
         --timeframe <TF>         Timeframe the model was trained on (default d1)\n  \
         --bars <N>               Bars of fresh data to score against (default 400)\n  \
         --models <DIR>           Model root (default ai/models)\n  \
         --reports <DIR>          Write a JSON report here as well"
    );
}

#[derive(Debug, Serialize)]
struct EvaluationReport {
    symbol: String,
    timeframe: String,
    model_version: String,
    trained_at: chrono::DateTime<Utc>,
    evaluated_at: chrono::DateTime<Utc>,
    horizon_bars: usize,
    scored_samples: usize,
    /// MSE on the freshly fetched window.
    live_mse: f64,
    /// MSE of predicting zero return, the honest naive benchmark on fresh data
    /// where no training mean is available.
    naive_mse: f64,
    live_skill_score: f64,
    live_directional_accuracy: f64,
    /// What training reported, for comparison.
    training_skill_score: f64,
    training_directional_accuracy: f64,
    /// True when the model scores worse now than it did at training time.
    decayed: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = match Args::parse() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("error: {message}\n");
            print_usage();
            std::process::exit(2);
        }
    };

    let asset_class = args.asset_class.parse::<AssetClass>()?;
    let timeframe = args.timeframe.parse::<Timeframe>()?;

    let mut instrument = InstrumentId::new(&args.symbol, asset_class);
    if let Some(exchange) = args.exchange.as_deref() {
        instrument = instrument.with_exchange(exchange);
    }

    let directory = model_directory(
        &args.model_root,
        &instrument.symbol,
        &timeframe.to_string(),
    );
    let device = Default::default();
    let model = TrainedModel::<InferenceBackend>::load(&directory, &device).map_err(|error| {
        format!(
            "{error}\n\nTrain one first:\n  cargo run -p aureon-ml --bin aureon-train -- \
             --symbol {} --timeframe {}",
            instrument.symbol, timeframe
        )
    })?;

    let horizon = model.manifest.horizon;
    println!(
        "Evaluating {} ({}) on {} fresh bars ...",
        model.manifest.model_version, model.manifest.symbol, args.bars
    );

    let market = live_market_service();
    let candles = fetch_candles(&market, &instrument, timeframe, args.bars).await?;
    let samples = build_samples(&candles, horizon);
    if samples.is_empty() {
        eprintln!("error: not enough fresh data to score against.");
        std::process::exit(1);
    }

    // Score every sample by running the model exactly as the API would, one
    // bar at a time, rather than in a batch the deployed path never uses.
    let mut squared_error = 0.0;
    let mut naive_squared_error = 0.0;
    let mut correct_direction = 0usize;
    let mut counted_direction = 0usize;

    for sample in &samples {
        let scaled = model.manifest.scaler.transform(&sample.features);
        let predicted = model.predict_scaled_features(&scaled, &device)?;

        let error = predicted - sample.target;
        squared_error += error * error;
        naive_squared_error += sample.target * sample.target;

        if predicted.abs() > 1e-9 && sample.target.abs() > 1e-9 {
            counted_direction += 1;
            if predicted.signum() == sample.target.signum() {
                correct_direction += 1;
            }
        }
    }

    let count = samples.len() as f64;
    let live_mse = squared_error / count;
    let naive_mse = naive_squared_error / count;
    let live_skill_score = if naive_mse > 0.0 {
        1.0 - live_mse / naive_mse
    } else {
        0.0
    };
    let live_directional_accuracy = if counted_direction == 0 {
        0.0
    } else {
        correct_direction as f64 / counted_direction as f64
    };

    let training = &model.manifest.report;
    let decayed = live_skill_score < training.skill_score;

    println!("\n--- Evaluation ---");
    println!("model               {}", model.manifest.model_version);
    println!(
        "trained             {}",
        model.manifest.trained_at.format("%Y-%m-%d %H:%M UTC")
    );
    println!("scored samples      {}", samples.len());
    println!("live MSE            {live_mse:.8}");
    println!("naive MSE           {naive_mse:.8}");
    println!(
        "live skill          {live_skill_score:+.4}   (training reported {:+.4})",
        training.skill_score
    );
    println!(
        "live directional    {:.2}%   (training reported {:.2}%)",
        live_directional_accuracy * 100.0,
        training.directional_accuracy * 100.0
    );

    if decayed {
        println!(
            "\nThis model scores worse now than it did at training time. \
             Retrain it before relying on its output."
        );
    }

    let report = EvaluationReport {
        symbol: instrument.symbol.clone(),
        timeframe: timeframe.to_string(),
        model_version: model.manifest.model_version.clone(),
        trained_at: model.manifest.trained_at,
        evaluated_at: Utc::now(),
        horizon_bars: horizon,
        scored_samples: samples.len(),
        live_mse,
        naive_mse,
        live_skill_score,
        live_directional_accuracy,
        training_skill_score: training.skill_score,
        training_directional_accuracy: training.directional_accuracy,
        decayed,
    };

    if let Some(report_dir) = args.report_dir.as_ref() {
        std::fs::create_dir_all(report_dir)?;
        let path = report_dir.join(format!(
            "{}-{}-{}.json",
            instrument.symbol.to_ascii_lowercase(),
            timeframe,
            Utc::now().format("%Y%m%dT%H%M%SZ")
        ));
        std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
        println!("\nWrote report to {}", path.display());
    }

    Ok(())
}
