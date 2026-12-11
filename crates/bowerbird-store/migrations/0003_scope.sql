-- Scope becomes a selection plus `future`; Parts outside it are `skipped`.
-- Old shapes: "all", "future", {"seasons": [..]}, {"parts": [part ids]}.
-- A film takes only "all", whatever it had.

UPDATE part SET state = 'skipped'
WHERE state != 'skipped' AND EXISTS (
    SELECT 1 FROM want JOIN title ON title.id = want.title_id
    WHERE want.title_id = part.title_id AND title.kind != 'film' AND (
        want.scope = '"future"'
        OR (json_type(want.scope, '$.seasons') = 'array' AND (part.season IS NULL
            OR part.season NOT IN (SELECT value FROM json_each(want.scope, '$.seasons'))))
        OR (json_type(want.scope, '$.parts') = 'array'
            AND part.id NOT IN (SELECT value FROM json_each(want.scope, '$.parts')))
    )
);

UPDATE want SET scope = CASE
    WHEN (SELECT kind FROM title WHERE title.id = want.title_id) = 'film'
        THEN '{"selection":"all","future":true}'
    WHEN scope = '"future"' THEN '{"selection":{"seasons":[],"parts":[]},"future":true}'
    WHEN json_type(scope, '$.seasons') = 'array' THEN json_object(
        'selection', json_object('seasons', json_extract(scope, '$.seasons'), 'parts', json_array()),
        'future', json('false'))
    WHEN json_type(scope, '$.parts') = 'array' THEN json_object(
        -- json(): a subquery's result loses its JSON subtype.
        'selection', json_object('seasons', json_array(), 'parts', json((
            SELECT json_group_array(json_object('season', season, 'number', number))
            FROM part
            WHERE part.id IN (SELECT value FROM json_each(want.scope, '$.parts'))
                AND season IS NOT NULL AND number IS NOT NULL))),
        'future', json('false'))
    ELSE '{"selection":"all","future":true}'
END;
