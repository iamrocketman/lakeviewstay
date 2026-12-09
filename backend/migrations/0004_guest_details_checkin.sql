-- Check-in from 1 PM (check-out stays 11 AM).
ALTER TABLE properties ALTER COLUMN check_in_time SET DEFAULT '13:00';
UPDATE properties SET check_in_time = '13:00' WHERE check_in_time = '14:00';

-- Personal details collected with website booking requests, kept apart from `bookings`
-- so they never travel with the many places a booking row is serialised. Admin-only.
CREATE TABLE booking_guest_details (
  booking_id        UUID PRIMARY KEY REFERENCES bookings(id) ON DELETE CASCADE,
  home_address      TEXT NOT NULL,
  emergency_name    TEXT NOT NULL,
  emergency_phone   TEXT NOT NULL,
  -- other adults staying (the person booking is bookings.guest_name)
  other_adults      TEXT[] NOT NULL DEFAULT '{}',
  -- what exactly the guest agreed to, and when (server time)
  terms_text        TEXT NOT NULL,
  terms_accepted_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  -- photo of NID / passport / driving licence; NULL once purged
  id_photo          BYTEA,
  id_photo_type     TEXT,
  id_photo_bytes    INT,
  id_photo_purged_at TIMESTAMPTZ,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
