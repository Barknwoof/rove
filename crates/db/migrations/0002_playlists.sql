ALTER TABLE playlist ADD COLUMN comment TEXT;
ALTER TABLE playlist ADD COLUMN editable INTEGER NOT NULL DEFAULT 1;
-- As the server counts, which can include songs it does not show. Only for noticing a change.
ALTER TABLE playlist ADD COLUMN remote_count INTEGER;
ALTER TABLE playlist ADD COLUMN artwork_id INTEGER REFERENCES artwork(id) ON DELETE SET NULL;
