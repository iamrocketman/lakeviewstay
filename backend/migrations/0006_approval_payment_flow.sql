-- Approval + payment flow:
--   PENDING_APPROVAL -> AWAITING_PAYMENT -> PAYMENT_SUBMITTED -> CONFIRMED -> COMPLETED
--   (or REJECTED / CANCELLED)
-- Dates are held from AWAITING_PAYMENT onwards, so two approved guests can never both pay
-- for the same nights.

-- ---------------------------------------------------------------- statuses
ALTER TABLE bookings DROP CONSTRAINT bookings_status_check;
ALTER TABLE bookings DROP CONSTRAINT bookings_no_overlap;
UPDATE bookings SET status = 'PENDING_APPROVAL' WHERE status = 'PENDING';
ALTER TABLE bookings ADD CONSTRAINT bookings_status_check CHECK (status IN
  ('PENDING_APPROVAL', 'AWAITING_PAYMENT', 'PAYMENT_SUBMITTED', 'CONFIRMED', 'REJECTED', 'CANCELLED', 'COMPLETED'));
ALTER TABLE bookings ALTER COLUMN status SET DEFAULT 'PENDING_APPROVAL';
ALTER TABLE bookings ADD CONSTRAINT bookings_no_overlap EXCLUDE USING gist (
  property_id WITH =,
  daterange(check_in, check_out, '[)') WITH &&
) WHERE (status IN ('AWAITING_PAYMENT', 'PAYMENT_SUBMITTED', 'CONFIRMED', 'COMPLETED'));

-- ---------------------------------------------------------------- money and deadlines
-- deposit: stays of 7+ nights pay 20% (rounded up to whole taka) first and the rest at
-- check-in; shorter stays pay everything up front (deposit = total, balance = 0).
ALTER TABLE bookings
  ADD COLUMN deposit_amount      BIGINT NOT NULL DEFAULT 0 CHECK (deposit_amount >= 0),
  ADD COLUMN balance_amount      BIGINT NOT NULL DEFAULT 0 CHECK (balance_amount >= 0),
  ADD COLUMN approval_expires_at TIMESTAMPTZ,
  ADD COLUMN payment_expires_at  TIMESTAMPTZ,
  ADD COLUMN approved_at         TIMESTAMPTZ,
  ADD COLUMN rejected_at         TIMESTAMPTZ,
  -- hash of the secret in the guest's payment link
  ADD COLUMN pay_token_hash      TEXT;
UPDATE bookings SET
  deposit_amount = CASE WHEN nights >= 7 THEN (total_amount * 20 + 99) / 100 ELSE total_amount END,
  balance_amount = total_amount - CASE WHEN nights >= 7 THEN (total_amount * 20 + 99) / 100 ELSE total_amount END,
  approval_expires_at = created_at + interval '24 hours';
ALTER TABLE bookings ADD CONSTRAINT bookings_amounts_add_up CHECK (deposit_amount + balance_amount = total_amount);
CREATE UNIQUE INDEX bookings_pay_token_idx ON bookings(pay_token_hash) WHERE pay_token_hash IS NOT NULL;

-- inbox (by status, newest first) and check-ins (by status and date)
CREATE INDEX bookings_status_checkin_idx ON bookings(status, check_in);

-- ---------------------------------------------------------------- payments
ALTER TABLE payments
  ADD COLUMN kind          TEXT NOT NULL DEFAULT 'DEPOSIT' CHECK (kind IN ('DEPOSIT', 'BALANCE', 'OTHER')),
  -- bKash/Nagad transaction id, stored trimmed and upper-case; unique across all payments
  ADD COLUMN trx_id        TEXT UNIQUE,
  ADD COLUMN sender_number TEXT,
  -- SUBMITTED by a guest -> VERIFIED or REJECTED by the host. Entries the host records
  -- directly are VERIFIED. Only VERIFIED money counts as received.
  ADD COLUMN review        TEXT NOT NULL DEFAULT 'VERIFIED' CHECK (review IN ('SUBMITTED', 'VERIFIED', 'REJECTED')),
  ADD COLUMN verified_at   TIMESTAMPTZ,
  ADD COLUMN verified_by   UUID REFERENCES users(id) ON DELETE SET NULL;
UPDATE payments SET verified_at = COALESCE(paid_at, created_at) WHERE review = 'VERIFIED';
CREATE INDEX payments_review_idx ON payments(review, created_at) WHERE review = 'SUBMITTED';

-- ---------------------------------------------------------------- where guests send money
ALTER TABLE site_settings
  ADD COLUMN bkash_number         TEXT NOT NULL DEFAULT '',
  ADD COLUMN nagad_number         TEXT NOT NULL DEFAULT '',
  ADD COLUMN payment_instructions TEXT NOT NULL DEFAULT '';

-- Set when an unpaid hold is released; a background task emails the guest and clears it.
ALTER TABLE bookings ADD COLUMN expiry_notice_due BOOLEAN NOT NULL DEFAULT false;
