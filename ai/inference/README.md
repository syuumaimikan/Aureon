# Inference

## How a model is served

The API holds a `CustomModelRegistry` pointed at `ai/models`. Models load
lazily on first use and stay cached, because loading is a filesystem read plus
a tensor deserialization — far too slow to repeat on every chart refresh.

Models are keyed by **symbol and timeframe**. A network fitted on daily Toyota
bars has learned nothing transferable about 5-minute Bitcoin, so there is no
fallback between them: ask for a model that does not exist and the API says so
rather than quietly substituting another.

Select one in the workspace's model dropdown, or:

```
GET /api/v1/predictions/forecast?symbol=7203&asset_class=stock&exchange=TSE
      &timeframe=d1&model=aureon-net
```

If no model exists for that symbol and timeframe, the response falls back to
the built-in ensemble and sets `model_note` explaining why — it never pretends
a trained model was used.

`GET /api/v1/predictions/models` lists every trained model with its skill score
and directional accuracy.

## From network output to a prediction

The network emits a mean and a log-variance in **standardized log-return**
space. Turning that into Aureon's prediction contract happens once, in
`infer.rs`:

1. Invert the target scaling to get a log return and a standard deviation.
2. Convert log to simple return.
3. Derive up / flat / down probabilities from the Gaussian, where "flat" is a
   move smaller than half a standard deviation — a continuous distribution
   assigns zero probability to exactly zero.
4. Set confidence from the signal-to-noise ratio `|mu| / sigma`. A large
   predicted move with a large error band is not a confident call.
5. Build the 95% interval from the same distribution.

## Re-scoring a model

A training score ages. `aureon-evaluate` fetches bars **now** and scores the
saved model on them, one bar at a time through the same path the API uses:

```bash
cargo run -p aureon-ml --bin aureon-evaluate -- \
    --symbol 7203 --exchange TSE --timeframe d1 \
    --reports ai/inference/reports
```

The live benchmark is predicting zero return, not the training mean — on fresh
data the training mean is not something a deployed model would know. The report
flags `decayed: true` when the model now scores worse than its manifest claims,
which is the signal to retrain.

Reports are gitignored.
