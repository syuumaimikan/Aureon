# `ai/` — Aureon's model workshop

Everything about Aureon's own trained models lives here: the data they were
fitted on, the recipes that produced them, the weights themselves, and the
reports that say how well they actually did.

The code is in [`crates/aureon-ml`](../crates/aureon-ml); this directory is its
working area.

```
ai/
├── datasets/    Exported training data (CSV + provenance)
├── training/    Reproducible recipes and their reports
├── models/      Trained weights, loaded by the API at runtime
└── inference/   How a model is served, and how it is re-scored
```

Data and weights are gitignored — they are large, machine-specific, and
reproducible from the recipes, which are tracked.

## The pipeline in one pass

```bash
# 1. Look at the data a model would learn from.
cargo run -p aureon-ml --bin aureon-dataset -- \
    --symbol 7203 --asset-class stock --exchange TSE --timeframe d1

# 2. Train a batch, reproducibly.
cargo run -p aureon-ml --bin aureon-train -- \
    --recipe ai/training/recipes/jp-large-cap-daily.json

# 3. Re-score a model against data fetched now.
cargo run -p aureon-ml --bin aureon-evaluate -- \
    --symbol 7203 --exchange TSE --timeframe d1 --reports ai/inference/reports
```

Trained models appear in the workspace's model dropdown immediately; the API
loads them lazily and caches them, so no restart is needed.

## Reading the numbers honestly

Every report carries a **skill score**:

```
skill = 1 - (model MSE / baseline MSE)
```

The baseline is predicting the training-set mean for every bar. A skill score
near zero means the model is no better than that; a negative one means it is
worse. **Both are normal.** Daily equity returns are close to unpredictable
from price history alone, and a leak-free pipeline reports that rather than
hiding it.

Treat a large positive skill score with suspicion, not excitement. On this kind
of data it is far more often a leak than a discovery. The guards that make that
unlikely here are described in [`training/README.md`](training/README.md).

`aureon-evaluate` exists because a training score ages. It re-scores a saved
model on bars fetched right now and flags the model as decayed when it does
worse than its manifest claims.

## What the models are, precisely

A small MLP with two output heads — a mean and a log-variance — trained with
Gaussian negative log-likelihood. Predicting a distribution rather than a
number is the point: Aureon's entire output contract is probabilistic, so a
model that emitted only a point estimate would need its uncertainty invented
somewhere downstream.

| | |
|---|---|
| Input | 30 scale-free features (24 log returns + 6 indicators) |
| Output | mean and log-variance of the log return over the horizon |
| Loss | Gaussian NLL |
| Optimiser | Adam with early stopping on the validation split |
| Framework | [Burn](https://burn.dev), CPU (`ndarray`) backend |

Feature definitions are in
[`crates/aureon-ml/src/features.rs`](../crates/aureon-ml/src/features.rs) and
are exported by name into every dataset's `.meta.json`.

## The risk engine still applies

A model trained here gets no special standing. Its prediction goes through the
same risk gate as every built-in model, and the gate can refuse to trade on it.
That is deliberate: a model you trained yourself is not automatically one you
should size positions from.
