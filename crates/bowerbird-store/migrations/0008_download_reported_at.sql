-- A Download written before `reported_at` no longer reads; the next poll writes it again.
UPDATE part SET download = NULL
WHERE download IS NOT NULL AND json_extract(download, '$.reported_at') IS NULL;
