-- How realistically a demo order fills.
--
-- Stored on the session because it is a property of how the user wants to
-- practise, not of any single order. 'instant' is the default so a session
-- restored from before this column behaves exactly as its owner left it --
-- and instant is the mode that cannot surprise anyone with a pending order.

ALTER TABLE account_demo_sessions
    ADD COLUMN IF NOT EXISTS execution_mode TEXT NOT NULL DEFAULT 'instant';

-- How long a realistic order waits, in seconds. Bounded by the application:
-- zero defeats the mode, and an order that waits forever is indistinguishable
-- from one that was lost.
ALTER TABLE account_demo_sessions
    ADD COLUMN IF NOT EXISTS execution_latency_seconds INTEGER NOT NULL DEFAULT 5;
