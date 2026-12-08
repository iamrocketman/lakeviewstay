-- Rebrand: IslamStay -> Lakeview Stay
ALTER TABLE site_settings ALTER COLUMN business_name SET DEFAULT 'Lakeview Stay';
UPDATE site_settings SET business_name = 'Lakeview Stay', updated_at = now() WHERE business_name = 'IslamStay';
