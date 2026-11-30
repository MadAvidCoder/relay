-- Add migration script here
ALTER TABLE conversations
ADD COLUMN last_read_at TEXT;
ALTER TABLE conversations
ADD COLUMN last_read_id TEXT;
