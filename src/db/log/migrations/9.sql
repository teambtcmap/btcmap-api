-- Covering index for the dashboard's 24-hour top REST calls. The existing
-- `request_path_date_rest` index has `path` first, so it cannot use the date
-- range; this one keeps the date range as the leading column and carries
-- `path` and `method` so the GROUP BY never touches the table.
CREATE INDEX IF NOT EXISTS request_date_path_method_rest ON request(date, path, method) WHERE path LIKE '/v%' OR path LIKE '/feeds%';
