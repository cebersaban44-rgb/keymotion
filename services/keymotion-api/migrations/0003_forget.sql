-- "Delete my data": the issues and comments in keymotion-inbox that carried
-- a deleted report's text, cleared by the hourly job (the token can edit,
-- not delete). The device number is kept here only until that is done.
CREATE TABLE forget_queue (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  device TEXT NOT NULL,
  issue_number INTEGER NOT NULL,
  created_at TEXT NOT NULL
);
