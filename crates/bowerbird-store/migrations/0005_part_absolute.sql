-- The episode's number across seasons as the metadata source gives it; NULL where it gives
-- none, and Absolute numbers are counted.
ALTER TABLE part ADD COLUMN absolute INTEGER;
