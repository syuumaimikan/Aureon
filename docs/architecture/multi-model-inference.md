# Aureon Multi-Model Inference

## Current state

Aureon now exposes a multi-model inference layer for market analysis.
The current production-facing default is an ensemble of lightweight models:

- `baseline-v2`
- `momentum-v1`
- `mean-reversion-v1`
- `regime-aware-v1`

The ensemble returns:

- final prediction used by the risk and allocation pipeline
- underlying model outputs
- agreement score
- disagreement score
- dominant consensus signal

## Why this matters

A single model can look good in one regime and fail badly in another.
The comparison layer makes model disagreement visible and lets Aureon reduce
position aggressiveness when inference consensus is weak.

## Current design

```text
Candles
  -> Regime Detection
  -> Multiple Predictors
  -> Weighted Ensemble
  -> Risk Gate
  -> Allocation
```

### Regime-aware weighting

Weights are adjusted by market regime:

- bull / bear: momentum receives more weight
- range: mean reversion receives more weight
- high volatility / panic: regime-aware model receives more weight
- baseline remains part of every ensemble

## Commercial readiness gap

This is a meaningful step toward production, but it is not enough by itself for
commercial-grade model governance.

Still required:

- model version registry with metadata and approval workflow
- walk-forward evaluation across many symbols and horizons
- feature / prediction drift monitoring
- execution-quality monitoring
- audit logs for every persisted signal
- user/account isolation and authenticated watchlists
- provider redundancy and SLA-backed market data
- portfolio and risk limits at account, sector, and region level
- alerting, tracing, and incident response

## Near-term next upgrades

1. Batch walk-forward runner by model and symbol
2. Store comparison snapshots in PostgreSQL
3. Add model leaderboard by symbol, horizon, and regime
4. Add ONNX/PyTorch inference adapters for stronger models
5. Add per-model latency and failure metrics
