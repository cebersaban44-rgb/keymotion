-- The hourly job's own state (cursor of the last GitHub comments read) and
-- the key that groups reports of the same problem into one issue.

CREATE TABLE meta (
  name TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

-- kind + keyboard fingerprint or error key: the same problem from many
-- PCs lands in one issue, each new report a comment on it.
ALTER TABLE reports ADD COLUMN group_key TEXT;
CREATE INDEX reports_group ON reports (group_key, issue_number);

-- One comment on a grouped issue answers every report in it: a reply is
-- unique per report and comment, not per comment.
CREATE TABLE replies_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  report_id INTEGER NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  comment_id INTEGER NOT NULL,
  body TEXT NOT NULL,
  solved_in TEXT,
  UNIQUE (report_id, comment_id)
);
INSERT INTO replies_new (id, report_id, created_at, comment_id, body, solved_in)
  SELECT id, report_id, created_at, comment_id, body, solved_in FROM replies;
DROP TABLE replies;
ALTER TABLE replies_new RENAME TO replies;
