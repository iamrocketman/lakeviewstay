-- Guest accounts. Deliberately separate from admin `users` / `sessions`: a guest session can
-- never satisfy the admin extractor, whatever role checks exist on admin routes.

CREATE TABLE guests (
  id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  email             TEXT NOT NULL UNIQUE CHECK (email = lower(email)),
  name              TEXT NOT NULL,
  phone             TEXT NOT NULL DEFAULT '',
  password_hash     TEXT NOT NULL,
  email_verified_at TIMESTAMPTZ,
  last_login_at     TIMESTAMPTZ,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Opaque guest session tokens; only the SHA-256 hash is stored.
CREATE TABLE guest_sessions (
  token_hash   TEXT PRIMARY KEY,
  guest_id     UUID NOT NULL REFERENCES guests(id) ON DELETE CASCADE,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  expires_at   TIMESTAMPTZ NOT NULL,
  last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  ip           TEXT,
  user_agent   TEXT
);
CREATE INDEX guest_sessions_guest_idx ON guest_sessions(guest_id);
CREATE INDEX guest_sessions_expires_idx ON guest_sessions(expires_at);

-- Single-use email links (verify address, reset password); only the hash is stored.
CREATE TABLE guest_tokens (
  token_hash TEXT PRIMARY KEY,
  guest_id   UUID NOT NULL REFERENCES guests(id) ON DELETE CASCADE,
  purpose    TEXT NOT NULL CHECK (purpose IN ('VERIFY', 'RESET')),
  expires_at TIMESTAMPTZ NOT NULL,
  used_at    TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX guest_tokens_guest_idx ON guest_tokens(guest_id, purpose);

-- Bookings made while signed in are linked to the account. Bookings made while signed out
-- are matched by (verified) email instead.
ALTER TABLE bookings ADD COLUMN guest_id UUID REFERENCES guests(id) ON DELETE SET NULL;
CREATE INDEX bookings_guest_idx ON bookings(guest_id);
CREATE INDEX bookings_guest_email_idx ON bookings(guest_email);
