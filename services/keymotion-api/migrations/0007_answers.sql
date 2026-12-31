-- What a user writes back to one of our replies (1.4.2), and replies that
-- ask for it. Personal data here: the text. An answer goes with its report:
-- "Delete my data" and the retention of reports (180 days, or 30 once
-- solved) take both; the hourly job puts it on the report's issue as a
-- comment, and that comment goes with the report's own.
CREATE TABLE answers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  report_id INTEGER NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,          -- ISO 8601, UTC
  body TEXT NOT NULL,                -- at most 1000 characters
  comment_id INTEGER,                -- the GitHub comment, once posted
  attempts INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX answers_report ON answers (report_id);
CREATE INDEX answers_waiting ON answers (comment_id, attempts);

-- "/soru …": a reply that asks something; the app says an answer is awaited.
ALTER TABLE replies ADD COLUMN asks INTEGER NOT NULL DEFAULT 0;
