-- Which instruments the built-in AI trades in auto mode.
--
-- Stored on the session rather than derived from the watchlist, because a
-- watchlist is a list of things to look at and this is a list of things to
-- trade with real consequences for the run's target. Conflating them would
-- mean adding a symbol to a watchlist quietly enrolled it for trading.

ALTER TABLE account_demo_sessions
    ADD COLUMN IF NOT EXISTS ai_symbols JSONB NOT NULL DEFAULT '[]'::jsonb;
