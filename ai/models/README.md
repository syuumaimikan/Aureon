# Models

Trained weights, written by `aureon-train` and read by the API.

```
ai/models/
└── <symbol>-<timeframe>/
    ├── model.mpk        Burn CompactRecorder weights
    └── manifest.json    Hyper-parameters, scaler, and training report
```

The manifest is what makes a model reusable. It carries the feature scaler
fitted at training time, so inference reproduces the exact preprocessing the
network was fitted with, and the input width, so a model trained against an
older feature set is rejected with a clear error instead of being fed
mismatched inputs.

Weights are gitignored: they are large binaries, and they are reproducible from
`ai/training/recipes/`.

To rebuild everything:

```bash
cargo run -p aureon-ml --bin aureon-train -- --recipe ai/training/recipes/jp-large-cap-daily.json
cargo run -p aureon-ml --bin aureon-train -- --recipe ai/training/recipes/us-mega-cap-daily.json
cargo run -p aureon-ml --bin aureon-train -- --recipe ai/training/recipes/crypto-majors-hourly.json
```

The API picks up new models without a restart.
