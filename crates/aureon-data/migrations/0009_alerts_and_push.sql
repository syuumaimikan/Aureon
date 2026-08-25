-- The alert inbox, and where to push it.
--
-- Alerts lived in a process-local map, which made them the one part of the
-- account that did not survive a restart. "I got a notification but the app
-- shows nothing" is the worst version of that: the push arrives, the user
-- opens the app, and the alert it referred to is gone.

CREATE TABLE IF NOT EXISTS account_alerts (
    id           UUID PRIMARY KEY,
    account_id   UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- Lifted out of the document so the unread badge is a COUNT rather than a
    -- full scan and parse.
    kind         TEXT NOT NULL,
    severity     TEXT NOT NULL,
    symbol       TEXT NOT NULL,
    read         BOOLEAN NOT NULL DEFAULT FALSE,
    raised_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    -- The whole alert, including its explanation in both languages.
    document     JSONB NOT NULL
);

-- The inbox is always read newest-first for one account.
CREATE INDEX IF NOT EXISTS account_alerts_inbox_idx
    ON account_alerts (account_id, raised_at DESC);

-- The cooldown check asks "did we already raise this kind for this symbol
-- recently?" on every scan, for every watched instrument.
CREATE INDEX IF NOT EXISTS account_alerts_cooldown_idx
    ON account_alerts (account_id, symbol, kind, raised_at DESC);

CREATE TABLE IF NOT EXISTS account_push_subscriptions (
    id           UUID PRIMARY KEY,
    account_id   UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- A browser issues a new endpoint rather than reusing one, so this is the
    -- natural identity of a device's subscription.
    endpoint     TEXT NOT NULL,
    -- The device's public key and 16-byte auth secret, base64url. These are
    -- the browser's, not ours: they only decrypt messages we send to that one
    -- device, so a leak exposes future notifications to that device rather
    -- than anything about the account.
    p256dh       TEXT NOT NULL,
    auth         TEXT NOT NULL,
    device_label TEXT NOT NULL DEFAULT '',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    -- Set when the push service last accepted a message, so a stale device can
    -- be recognised without waiting for a 410.
    last_sent_at TIMESTAMPTZ
);

-- Re-subscribing with the same endpoint replaces rather than duplicates: a
-- browser hands back the same endpoint on every page load, and without this
-- one device would collect a row per visit and get a notification per row.
CREATE UNIQUE INDEX IF NOT EXISTS account_push_endpoint_key
    ON account_push_subscriptions (endpoint);
CREATE INDEX IF NOT EXISTS account_push_account_idx
    ON account_push_subscriptions (account_id);
