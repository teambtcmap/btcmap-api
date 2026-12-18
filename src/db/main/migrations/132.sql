-- Enforce case-insensitive username uniqueness at the database level. SQLite's
-- built-in NOCASE collation folds ASCII letters only, matching the existing
-- `is_name_taken` check in the user queries. The index covers soft-deleted
-- rows too, just like the original UNIQUE constraint on `name`.
CREATE UNIQUE INDEX user_name_nocase ON "user"(name COLLATE NOCASE);
