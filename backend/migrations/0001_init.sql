-- IslamStay schema (PostgreSQL 14+ / Neon)
--
-- Date conventions:
--   * Stay dates are calendar DATEs in the property's timezone (Asia/Dhaka) and ranges
--     are half-open [start, end): the end date (checkout day) is NOT occupied.
--   * Timestamps are TIMESTAMPTZ (UTC).
-- Double-booking protection: application code serialises writes per property with an
-- advisory lock AND the EXCLUDE constraint "bookings_no_overlap" makes overlapping
-- confirmed/completed bookings impossible at the database level.

CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE OR REPLACE FUNCTION set_updated_at() RETURNS trigger AS $$
BEGIN
  NEW.updated_at = now();
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- ---------------------------------------------------------------- users & sessions
CREATE TABLE users (
  id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  email         TEXT NOT NULL UNIQUE CHECK (email = lower(email)),
  name          TEXT,
  password_hash TEXT NOT NULL,
  role          TEXT NOT NULL DEFAULT 'ADMIN' CHECK (role IN ('ADMIN', 'STAFF')),
  is_active     BOOLEAN NOT NULL DEFAULT TRUE,
  last_login_at TIMESTAMPTZ,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Opaque session tokens; only the SHA-256 hash is stored.
CREATE TABLE sessions (
  token_hash   TEXT PRIMARY KEY,
  user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  expires_at   TIMESTAMPTZ NOT NULL,
  last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  ip           TEXT,
  user_agent   TEXT
);
CREATE INDEX sessions_user_idx ON sessions(user_id);
CREATE INDEX sessions_expires_idx ON sessions(expires_at);

-- ---------------------------------------------------------------- properties
CREATE TABLE properties (
  id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  slug              TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
  name              TEXT NOT NULL,
  is_placeholder    BOOLEAN NOT NULL DEFAULT FALSE,
  status            TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (status IN ('ACTIVE', 'INACTIVE')),
  summary           TEXT NOT NULL DEFAULT '',
  description       TEXT NOT NULL DEFAULT '',
  address_line      TEXT NOT NULL DEFAULT '',
  area              TEXT NOT NULL DEFAULT 'Uttara',
  city              TEXT NOT NULL DEFAULT 'Dhaka',
  country           TEXT NOT NULL DEFAULT 'Bangladesh',
  approx_location   TEXT NOT NULL DEFAULT '',
  latitude          DOUBLE PRECISION CHECK (latitude BETWEEN -90 AND 90),
  longitude         DOUBLE PRECISION CHECK (longitude BETWEEN -180 AND 180),
  bedrooms          INT NOT NULL DEFAULT 1 CHECK (bedrooms >= 0),
  beds              INT NOT NULL DEFAULT 1 CHECK (beds >= 0),
  bathrooms         INT NOT NULL DEFAULT 1 CHECK (bathrooms >= 0),
  max_guests        INT NOT NULL DEFAULT 2 CHECK (max_guests >= 1),
  nightly_price     BIGINT NOT NULL DEFAULT 0 CHECK (nightly_price >= 0), -- whole BDT; 0 = not bookable yet
  cleaning_fee      BIGINT NOT NULL DEFAULT 0 CHECK (cleaning_fee >= 0),
  currency          TEXT NOT NULL DEFAULT 'BDT',
  min_nights        INT NOT NULL DEFAULT 1 CHECK (min_nights >= 1),
  max_nights        INT NOT NULL DEFAULT 90 CHECK (max_nights >= min_nights),
  check_in_time     TEXT NOT NULL DEFAULT '14:00' CHECK (check_in_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
  check_out_time    TEXT NOT NULL DEFAULT '11:00' CHECK (check_out_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
  timezone          TEXT NOT NULL DEFAULT 'Asia/Dhaka',
  house_rules       TEXT[] NOT NULL DEFAULT '{}',
  sort_order        INT NOT NULL DEFAULT 0,
  is_featured       BOOLEAN NOT NULL DEFAULT TRUE,
  ical_export_token TEXT NOT NULL UNIQUE,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX properties_status_sort_idx ON properties(status, sort_order);

CREATE TABLE property_images (
  id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  property_id UUID NOT NULL REFERENCES properties(id) ON DELETE CASCADE,
  url         TEXT NOT NULL,
  storage_key TEXT,
  alt         TEXT NOT NULL DEFAULT '',
  sort_order  INT NOT NULL DEFAULT 0,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX property_images_property_idx ON property_images(property_id, sort_order);

-- Photo bytes live in their own table so listing images never loads blobs.
CREATE TABLE image_blobs (
  image_id     UUID PRIMARY KEY REFERENCES property_images(id) ON DELETE CASCADE,
  content_type TEXT NOT NULL CHECK (content_type IN ('image/jpeg', 'image/png', 'image/webp')),
  byte_size    INT NOT NULL CHECK (byte_size > 0 AND byte_size <= 8388608),
  data         BYTEA NOT NULL
);

CREATE TABLE amenities (
  id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  key        TEXT NOT NULL UNIQUE,
  name       TEXT NOT NULL,
  icon       TEXT NOT NULL DEFAULT 'Check',
  category   TEXT NOT NULL DEFAULT 'General',
  sort_order INT NOT NULL DEFAULT 0,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE property_amenities (
  property_id UUID NOT NULL REFERENCES properties(id) ON DELETE CASCADE,
  amenity_id  UUID NOT NULL REFERENCES amenities(id) ON DELETE CASCADE,
  PRIMARY KEY (property_id, amenity_id)
);
CREATE INDEX property_amenities_amenity_idx ON property_amenities(amenity_id);

-- ---------------------------------------------------------------- bookings
CREATE TABLE bookings (
  id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  reference      TEXT NOT NULL UNIQUE,
  property_id    UUID NOT NULL REFERENCES properties(id) ON DELETE RESTRICT,
  check_in       DATE NOT NULL,
  check_out      DATE NOT NULL,
  nights         INT NOT NULL CHECK (nights > 0),
  guests         INT NOT NULL CHECK (guests > 0),
  guest_name     TEXT NOT NULL,
  guest_email    TEXT NOT NULL,
  guest_phone    TEXT NOT NULL,
  guest_message  TEXT,
  nightly_rate   BIGINT NOT NULL CHECK (nightly_rate >= 0),
  subtotal       BIGINT NOT NULL CHECK (subtotal >= 0),
  cleaning_fee   BIGINT NOT NULL DEFAULT 0 CHECK (cleaning_fee >= 0),
  total_amount   BIGINT NOT NULL CHECK (total_amount >= 0),
  currency       TEXT NOT NULL DEFAULT 'BDT',
  status         TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING', 'CONFIRMED', 'CANCELLED', 'COMPLETED')),
  payment_status TEXT NOT NULL DEFAULT 'UNPAID' CHECK (payment_status IN ('UNPAID', 'PARTIALLY_PAID', 'PAID', 'REFUNDED')),
  source         TEXT NOT NULL DEFAULT 'WEBSITE' CHECK (source IN ('WEBSITE', 'ADMIN')),
  internal_notes TEXT,
  confirmed_at   TIMESTAMPTZ,
  cancelled_at   TIMESTAMPTZ,
  cancel_reason  TEXT,
  created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT bookings_dates_valid CHECK (check_out > check_in),
  -- THE double-booking backstop.
  CONSTRAINT bookings_no_overlap EXCLUDE USING gist (
    property_id WITH =,
    daterange(check_in, check_out, '[)') WITH &&
  ) WHERE (status IN ('CONFIRMED', 'COMPLETED'))
);
CREATE INDEX bookings_property_dates_idx ON bookings(property_id, status, check_in, check_out);
CREATE INDEX bookings_status_created_idx ON bookings(status, created_at DESC);
CREATE INDEX bookings_email_idx ON bookings(guest_email);

CREATE TABLE payments (
  id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  booking_id   UUID NOT NULL REFERENCES bookings(id) ON DELETE CASCADE,
  amount       BIGINT NOT NULL CHECK (amount <> 0),
  currency     TEXT NOT NULL DEFAULT 'BDT',
  method       TEXT NOT NULL DEFAULT 'CASH' CHECK (method IN ('CASH', 'BANK_TRANSFER', 'BKASH', 'NAGAD', 'CARD', 'OTHER')),
  status       TEXT NOT NULL DEFAULT 'PAID' CHECK (status IN ('UNPAID', 'PARTIALLY_PAID', 'PAID', 'REFUNDED')),
  provider     TEXT,          -- future online gateways (SSLCommerz, bKash, Stripe…)
  provider_ref TEXT UNIQUE,
  paid_at      TIMESTAMPTZ,
  notes        TEXT,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX payments_booking_idx ON payments(booking_id);

-- ---------------------------------------------------------------- calendars
CREATE TABLE external_calendars (
  id               UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  property_id      UUID NOT NULL REFERENCES properties(id) ON DELETE CASCADE,
  provider         TEXT NOT NULL DEFAULT 'AIRBNB' CHECK (provider IN ('AIRBNB', 'BOOKING_COM', 'OTHER')),
  name             TEXT NOT NULL DEFAULT 'Airbnb',
  url              TEXT NOT NULL, -- private; never returned in full by the API
  is_active        BOOLEAN NOT NULL DEFAULT TRUE,
  last_sync_at     TIMESTAMPTZ,
  last_success_at  TIMESTAMPTZ,
  last_error       TEXT,
  last_event_count INT NOT NULL DEFAULT 0,
  created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
  UNIQUE (property_id, url)
);

CREATE TABLE external_calendar_events (
  id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  calendar_id   UUID NOT NULL REFERENCES external_calendars(id) ON DELETE CASCADE,
  property_id   UUID NOT NULL REFERENCES properties(id) ON DELETE CASCADE,
  uid           TEXT NOT NULL,
  summary       TEXT NOT NULL DEFAULT '',
  start_date    DATE NOT NULL,
  end_date      DATE NOT NULL, -- exclusive
  first_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  UNIQUE (calendar_id, uid),
  CHECK (end_date > start_date)
);
CREATE INDEX external_events_property_dates_idx ON external_calendar_events(property_id, start_date, end_date);

CREATE TABLE calendar_sync_logs (
  id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  calendar_id UUID NOT NULL REFERENCES external_calendars(id) ON DELETE CASCADE,
  trigger     TEXT NOT NULL DEFAULT 'scheduled',
  ok          BOOLEAN NOT NULL,
  message     TEXT,
  added       INT NOT NULL DEFAULT 0,
  updated     INT NOT NULL DEFAULT 0,
  removed     INT NOT NULL DEFAULT 0,
  conflicts   INT NOT NULL DEFAULT 0,
  started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  finished_at TIMESTAMPTZ
);
CREATE INDEX calendar_sync_logs_cal_idx ON calendar_sync_logs(calendar_id, started_at DESC);

CREATE TABLE blocked_dates (
  id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  property_id   UUID NOT NULL REFERENCES properties(id) ON DELETE CASCADE,
  start_date    DATE NOT NULL,
  end_date      DATE NOT NULL, -- exclusive
  reason        TEXT,
  created_by_id UUID REFERENCES users(id) ON DELETE SET NULL,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  CHECK (end_date > start_date)
);
CREATE INDEX blocked_dates_property_idx ON blocked_dates(property_id, start_date, end_date);

-- ---------------------------------------------------------------- misc
CREATE TABLE reviews (
  id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  property_id  UUID REFERENCES properties(id) ON DELETE SET NULL,
  booking_id   UUID UNIQUE REFERENCES bookings(id) ON DELETE SET NULL,
  guest_name   TEXT NOT NULL,
  guest_origin TEXT,
  rating       INT NOT NULL CHECK (rating BETWEEN 1 AND 5),
  comment      TEXT NOT NULL,
  is_published BOOLEAN NOT NULL DEFAULT FALSE,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX reviews_published_idx ON reviews(is_published, created_at DESC);

CREATE TABLE audit_logs (
  id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id     UUID REFERENCES users(id) ON DELETE SET NULL,
  action      TEXT NOT NULL,
  entity_type TEXT NOT NULL,
  entity_id   TEXT,
  details     JSONB,
  ip          TEXT,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audit_logs_entity_idx ON audit_logs(entity_type, entity_id);
CREATE INDEX audit_logs_created_idx ON audit_logs(created_at DESC);

CREATE TABLE site_settings (
  id                 INT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
  business_name      TEXT NOT NULL DEFAULT 'IslamStay',
  phone              TEXT NOT NULL DEFAULT '',
  whatsapp           TEXT NOT NULL DEFAULT '',
  email              TEXT NOT NULL DEFAULT '',
  address            TEXT NOT NULL DEFAULT 'Uttara, Dhaka, Bangladesh',
  facebook_url       TEXT NOT NULL DEFAULT '',
  instagram_url      TEXT NOT NULL DEFAULT '',
  notification_email TEXT NOT NULL DEFAULT '',
  updated_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);
INSERT INTO site_settings (id) VALUES (1);

CREATE TABLE rate_limits (
  key          TEXT NOT NULL,
  window_start TIMESTAMPTZ NOT NULL,
  count        INT NOT NULL DEFAULT 0,
  PRIMARY KEY (key, window_start)
);
CREATE INDEX rate_limits_window_idx ON rate_limits(window_start);

-- updated_at triggers
CREATE TRIGGER users_updated BEFORE UPDATE ON users FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TRIGGER properties_updated BEFORE UPDATE ON properties FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TRIGGER amenities_updated BEFORE UPDATE ON amenities FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TRIGGER bookings_updated BEFORE UPDATE ON bookings FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TRIGGER payments_updated BEFORE UPDATE ON payments FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TRIGGER external_calendars_updated BEFORE UPDATE ON external_calendars FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TRIGGER reviews_updated BEFORE UPDATE ON reviews FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE TRIGGER site_settings_updated BEFORE UPDATE ON site_settings FOR EACH ROW EXECUTE FUNCTION set_updated_at();
