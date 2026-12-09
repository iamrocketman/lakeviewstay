-- Apartment floor area, shown to guests (optional).
ALTER TABLE properties ADD COLUMN size_sqft INT CHECK (size_sqft IS NULL OR size_sqft BETWEEN 50 AND 100000);
