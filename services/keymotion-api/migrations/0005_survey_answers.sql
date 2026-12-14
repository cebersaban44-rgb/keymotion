-- The inbox's surveys (gelen kutusu plan §4): one answer per device and
-- message, changed in place until the survey closes. Personal data here:
-- the device number and the comment. "Delete my data" removes a device's
-- answers; the hourly job deletes answers 365 days after they were first
-- given (the privacy policy says so).
CREATE TABLE survey_answers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  device TEXT NOT NULL,              -- KM-XXXX-XXXX
  message TEXT NOT NULL,             -- the message's id in the signed messages document
  key_hash TEXT,                     -- SHA-256 of the inbox key it was sent with (hex), if any
  options TEXT NOT NULL,             -- JSON array of the chosen option ids
  comment TEXT,                      -- at most 500 characters, or NULL
  lang TEXT NOT NULL,                -- the app's language
  app TEXT NOT NULL,                 -- the app's version
  created_at TEXT NOT NULL,          -- ISO 8601, UTC: the first answer
  updated_at TEXT NOT NULL,          -- the last change
  UNIQUE (device, message)
);
CREATE INDEX survey_answers_message ON survey_answers (message);
CREATE INDEX survey_answers_created ON survey_answers (created_at);
