# Training

## Recipes

A recipe is a JSON file that fully specifies a training run: the instruments,
the timeframe, how much history, and every hyper-parameter. Training from a
recipe rather than a pile of shell flags means a result can be reproduced
months later, and a change in measured skill can be traced to the change that
caused it.

```bash
cargo run -p aureon-ml --bin aureon-train -- \
    --recipe ai/training/recipes/jp-large-cap-daily.json
```

Shipped recipes:

| Recipe | Covers |
|---|---|
| `jp-large-cap-daily.json` | 12 TSE large caps, daily bars, 5-day horizon |
| `us-mega-cap-daily.json` | 12 US mega caps, daily bars, 5-day horizon |
| `crypto-majors-hourly.json` | 6 major pairs, hourly bars, 6-hour horizon |

Each run writes a report to `ai/training/reports/<recipe>-<timestamp>.json`
containing every instrument's outcome plus batch aggregates — mean *and* median
skill, since one outlier can carry a mean on its own.

### Recipe format

```json
{
  "name": "my-recipe",
  "description": "What this run is testing",
  "timeframe": "d1",
  "bars": 700,
  "horizon": 5,
  "validation_fraction": 0.2,
  "training": {
    "epochs": 200,
    "batch_size": 64,
    "learning_rate": 0.001,
    "patience": 20,
    "hidden_dim": 96,
    "dropout": 0.15
  },
  "instruments": [
    { "symbol": "7203", "asset_class": "stock", "exchange": "TSE" },
    { "symbol": "BTCUSD", "asset_class": "crypto" }
  ]
}
```

`training` and `validation_fraction` may be omitted; defaults fill in. A recipe
is validated before any data is fetched, so a typo fails in a second rather
than after ten minutes of downloads.

One instrument failing — a delisting, a data outage — is logged and skipped;
the rest of the batch continues.

## What stops the scores from being fiction

Financial ML makes it very easy to produce a number that looks excellent and
means nothing. Four rules are enforced in code, each with a test:

**Features never see the future.** A sample at bar `t` is built only from bars
`0..=t`. A test mutates bars after `t` and asserts the earlier feature vectors
come out byte-identical.

**Splits are chronological.** The validation set is always the most recent
slice. Shuffling before splitting would let the model train on bars that come
after the ones it is scored on.

**There is an embargo gap.** The last `horizon` training samples are dropped
entirely, because their targets reach into the validation window.

**Scalers are fitted on training data only.** Standardizing over the whole
dataset leaks the validation period's distribution into training. The exported
CSVs are deliberately *unscaled* for the same reason.

## Choosing hyper-parameters

The defaults are conservative on purpose. Financial features have a very low
signal-to-noise ratio, and a larger network left to run will memorise the
training period and score worse out of sample than a constant predictor.

- `patience` matters more than `epochs`. Early stopping usually fires well
  before the cap; the best epoch is frequently in the first few dozen.
- Raising `hidden_dim` rarely helps and often hurts.
- `dropout` around 0.15 is a reasonable brake; 0 is fine for debugging whether
  the model can fit anything at all.

If a change makes the training loss much better and the validation skill worse,
that is overfitting, and the honest response is to revert it.
