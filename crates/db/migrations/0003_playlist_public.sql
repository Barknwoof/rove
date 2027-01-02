-- Whether others on the server see it. NULL where the server does not say, and until the next read.
ALTER TABLE playlist ADD COLUMN public INTEGER;
