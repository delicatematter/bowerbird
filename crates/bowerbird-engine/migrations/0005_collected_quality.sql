-- What a Want's page shows of each collected Release: its Quality (size per Part) as JSON,
-- and its bytes per hour, which needs the running time Decide had in hand.
ALTER TABLE collected_release ADD COLUMN quality TEXT;
ALTER TABLE collected_release ADD COLUMN bytes_per_hour INTEGER;
