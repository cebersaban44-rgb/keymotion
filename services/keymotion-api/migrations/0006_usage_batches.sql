-- Usage data in full. Analytics Engine samples what one index sends in a
-- burst, and a day's events of one device are just that: of the first two
-- weeks' events about one in five was kept. Each batch is now kept here as
-- it came. Personal data: the device number, as in Analytics Engine. The
-- hourly job deletes a batch 90 days after it came (the privacy policy says
-- three months).
CREATE TABLE usage_batches (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  device TEXT NOT NULL,              -- KM-XXXX-XXXX
  day TEXT NOT NULL,                 -- the UTC day it came (it counts a day before)
  hash TEXT NOT NULL,                -- SHA-256 of `events`: the same batch sent again is kept once
  version TEXT NOT NULL,
  channel TEXT NOT NULL,
  locale TEXT NOT NULL,
  country TEXT NOT NULL,             -- from Cloudflare's edge; the IP is never read
  events TEXT NOT NULL,              -- JSON array, only what src/validate.ts lets through
  created_at TEXT NOT NULL,          -- ISO 8601, UTC
  UNIQUE (device, day, hash)
);
CREATE INDEX usage_batches_created ON usage_batches (created_at);
