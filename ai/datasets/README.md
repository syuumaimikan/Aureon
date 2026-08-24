# Datasets

Exported training data, so you can see exactly what a model learned from.

```bash
cargo run -p aureon-ml --bin aureon-dataset -- \
    --symbol 7203 --asset-class stock --exchange TSE \
    --timeframe d1 --bars 700 --horizon 5
```

Produces two files per export:

| File | Contents |
|---|---|
| `<symbol>-<timeframe>-h<horizon>.csv` | One row per sample |
| `<symbol>-<timeframe>-h<horizon>.meta.json` | Provenance and column names |

CSV columns:

| Column | Meaning |
|---|---|
| `bar_index` | Index of the bar the sample ends on |
| `timestamp` | That bar's close time, RFC 3339 |
| `close` | That bar's close price |
| `target_log_return` | Log return from this bar to `bar_index + horizon` |
| `log_return_t-23` … `log_return_t-0` | The trailing return window, oldest first |
| `return_volatility` | Standard deviation of that window |
| `rsi_14_centered` | RSI(14) mapped to [-0.5, 0.5] |
| `sma_20_distance` | Distance from the 20-bar mean, as a fraction |
| `sma_5_distance` | Distance from the 5-bar mean, as a fraction |
| `volume_ratio_5_20` | Recent volume against its baseline, centred on zero |
| `range_position_14` | Where the close sits in the 14-bar range, -0.5 to +0.5 |

## The features are deliberately unscaled

The CSV holds raw values. Aureon fits its scaler on the **training split
alone**, because standardizing across the whole file before splitting leaks the
validation period's distribution into training.

If you load one of these into pandas or scikit-learn, split chronologically
first and fit your scaler after. Do not `StandardScaler().fit_transform()` the
whole frame — it will give you a validation score that cannot be reproduced
live.

## Everything here is scale-free

No feature is an absolute price. That is what lets one feature pipeline serve a
3,000 yen Japanese stock and an 80,000 dollar coin without either dominating.

Exported files are gitignored; regenerate them from the command above.
