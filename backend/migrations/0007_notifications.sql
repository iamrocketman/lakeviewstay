-- Stage 2: reliable notifications (outbox), Web Push subscriptions and host alerts.

-- Every email / push goes through here: written first, then delivered, retried with backoff.
-- dedupe_key names one event, so the same notice is never queued twice.
CREATE TABLE notification_outbox (
  id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  channel         TEXT NOT NULL CHECK (channel IN ('EMAIL', 'PUSH')),
  dedupe_key      TEXT NOT NULL UNIQUE,
  kind            TEXT NOT NULL,
  -- email address, or the push_subscriptions id
  recipient       TEXT NOT NULL,
  subject         TEXT NOT NULL DEFAULT '',
  -- Message content; cleared once the row is SENT / DEAD / SKIPPED (may contain a payment link).
  body_html       TEXT,
  body_text       TEXT,
  reply_to        TEXT,
  push_payload    JSONB,
  booking_id      UUID REFERENCES bookings(id) ON DELETE SET NULL,
  -- Notices about alerts never raise further alerts when they fail.
  is_alert        BOOLEAN NOT NULL DEFAULT false,
  status          TEXT NOT NULL DEFAULT 'PENDING'
                  CHECK (status IN ('PENDING', 'SENDING', 'FAILED', 'SENT', 'DEAD', 'SKIPPED')),
  attempts        INT NOT NULL DEFAULT 0,
  next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  locked_until    TIMESTAMPTZ,
  last_error      TEXT,
  created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  sent_at         TIMESTAMPTZ
);
CREATE INDEX notification_outbox_due_idx ON notification_outbox (next_attempt_at)
  WHERE status IN ('PENDING', 'FAILED', 'SENDING');
CREATE INDEX notification_outbox_booking_idx ON notification_outbox (booking_id);

-- Browser push subscriptions of admin users (one per device/browser).
CREATE TABLE push_subscriptions (
  id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  endpoint     TEXT NOT NULL UNIQUE,
  p256dh       TEXT NOT NULL,
  auth         TEXT NOT NULL,
  device       TEXT NOT NULL DEFAULT '',
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_used_at TIMESTAMPTZ
);
CREATE INDEX push_subscriptions_user_idx ON push_subscriptions (user_id);

-- Things a host must look at (shown on /admin/alerts until resolved).
CREATE TABLE admin_alerts (
  id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  kind        TEXT NOT NULL,
  title       TEXT NOT NULL,
  message     TEXT NOT NULL DEFAULT '',
  booking_id  UUID REFERENCES bookings(id) ON DELETE SET NULL,
  dedupe_key  TEXT NOT NULL UNIQUE,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  resolved_at TIMESTAMPTZ,
  resolved_by UUID REFERENCES users(id) ON DELETE SET NULL
);
CREATE INDEX admin_alerts_open_idx ON admin_alerts (created_at DESC) WHERE resolved_at IS NULL;
