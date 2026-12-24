-- Minimum stock level (base units) for shortage alerts; 0 = no alert.
ALTER TABLE items
    ADD COLUMN min_stock NUMERIC(18, 4) NOT NULL DEFAULT 0 CHECK (min_stock >= 0);
