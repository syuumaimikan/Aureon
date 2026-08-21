# Aureon Database Foundation

Phase 3 introduces PostgreSQL-backed persistence via `sqlx`.

## Initial schema

- `instruments`
  - symbol
  - asset_class
  - exchange
  - display_name
- `candles`
  - instrument identity columns
  - timeframe
  - timestamp
  - OHLCV values

## Design notes

- `exchange` remains nullable because some instruments are synthetic or cross-venue.
- Uniqueness uses `NULLS NOT DISTINCT` so `NULL` exchange values can still be de-duplicated.
- Domain conversion remains in the repository layer so the rest of the system can stay storage-agnostic.
- The `aureon-data` crate includes a `seed_market_universe` bootstrap binary to apply migrations and populate the initial instrument set.
