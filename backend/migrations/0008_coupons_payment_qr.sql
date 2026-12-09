-- Coupon codes guests can apply on the payment page, and the host's bKash QR image.

-- ---------------------------------------------------------------- coupons
CREATE TABLE coupons (
  id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  -- stored upper-case; guests can type it in any case
  code       TEXT NOT NULL UNIQUE CHECK (code ~ '^[A-Z0-9_-]{3,30}$'),
  -- PERCENT: value is 1-100 (% of the stay total); AMOUNT: value is whole taka off
  kind       TEXT NOT NULL CHECK (kind IN ('PERCENT', 'AMOUNT')),
  value      BIGINT NOT NULL CHECK (value > 0),
  -- null = unlimited; counts bookings that hold the code and were not rejected or cancelled
  max_uses   INT CHECK (max_uses > 0),
  expires_at TIMESTAMPTZ,
  active     BOOLEAN NOT NULL DEFAULT true,
  note       TEXT NOT NULL DEFAULT '',
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT coupons_percent_range CHECK (kind <> 'PERCENT' OR value <= 100)
);

-- The discount is already taken off total_amount (and so off deposit and balance);
-- total_amount + discount_amount is the price before the coupon.
ALTER TABLE bookings
  ADD COLUMN coupon_id       UUID REFERENCES coupons(id) ON DELETE SET NULL,
  ADD COLUMN coupon_code     TEXT,
  ADD COLUMN discount_amount BIGINT NOT NULL DEFAULT 0 CHECK (discount_amount >= 0);
CREATE INDEX bookings_coupon_idx ON bookings(coupon_id) WHERE coupon_id IS NOT NULL;

-- ---------------------------------------------------------------- bKash QR
ALTER TABLE site_settings
  ADD COLUMN bkash_qr            BYTEA,
  ADD COLUMN bkash_qr_type       TEXT CHECK (bkash_qr_type IN ('image/jpeg', 'image/png', 'image/webp')),
  ADD COLUMN bkash_qr_updated_at TIMESTAMPTZ,
  ADD CONSTRAINT site_settings_bkash_qr_size CHECK (bkash_qr IS NULL OR octet_length(bkash_qr) <= 2097152),
  ADD CONSTRAINT site_settings_bkash_qr_pair CHECK ((bkash_qr IS NULL) = (bkash_qr_type IS NULL));
