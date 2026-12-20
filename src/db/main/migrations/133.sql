ALTER TABLE conf DROP COLUMN ppq_key;

UPDATE element
SET tags = json_remove(tags, '$.opening_hours:en:human_readable')
WHERE json_type(tags, '$.opening_hours:en:human_readable') IS NOT NULL;
