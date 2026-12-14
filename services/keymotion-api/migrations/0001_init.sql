-- Keymotion API, first schema (1.4.0 tracking skeleton).
-- Personal data here: the device number (a one-way value derived from the
-- PC's Windows install id; see PRIVACY.md), report texts and an optional
-- e-mail address. "Delete my data" removes a device's rows from every table.

-- One row per report the app sent ("Send" in the report window).
CREATE TABLE reports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  created_at TEXT NOT NULL,          -- ISO 8601, UTC
  device TEXT NOT NULL,              -- KM-XXXX-XXXX
  inbox_hash TEXT NOT NULL,          -- SHA-256 of the device's inbox key (hex)
  kind TEXT NOT NULL,                -- problem | unsupported | firmware | crash | guide
  locale TEXT NOT NULL,
  app_version TEXT NOT NULL,
  channel TEXT NOT NULL,             -- github | store | dev
  country TEXT,                      -- Cloudflare's guess at the edge; no IP is kept
  model TEXT,
  firmware TEXT,
  fingerprint TEXT,                  -- keyboard type, the same for everyone with it
  error_key TEXT,
  body TEXT NOT NULL,                -- the text the user saw before sending
  body_hash TEXT NOT NULL,           -- SHA-256 of body, for "same report within 24 h"
  email TEXT,                        -- only if the user left one; deleted 90 days after the last message
  notify_supported INTEGER NOT NULL DEFAULT 0,
  issue_number INTEGER,              -- keymotion-inbox issue, once opened
  status TEXT NOT NULL DEFAULT 'received' -- received | read | answered | solved
);
CREATE INDEX reports_device ON reports (device, created_at);
CREATE INDEX reports_body ON reports (body_hash, created_at);
CREATE INDEX reports_issue ON reports (issue_number);

-- Replies written on an issue as "/cevap …", fetched by the hourly cron.
CREATE TABLE replies (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  report_id INTEGER NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  comment_id INTEGER NOT NULL UNIQUE, -- the GitHub comment, so a reply is taken once
  body TEXT NOT NULL,
  solved_in TEXT                      -- "/cozuldu 1.4.1": the version with the fix
);

-- Signed documents everyone downloads (the shared part of the inbox):
-- written by us after signing offline; the Worker only serves them.
CREATE TABLE public_docs (
  name TEXT PRIMARY KEY,             -- e.g. 'inbox'
  body TEXT NOT NULL,                -- JSON, exactly as signed
  sig TEXT NOT NULL,                 -- Ed25519 signature of body, base64
  updated_at TEXT NOT NULL
);

-- Simple counters for limits (reports per device per day, issues per day).
CREATE TABLE counters (
  name TEXT NOT NULL,
  day TEXT NOT NULL,                 -- YYYY-MM-DD, UTC
  value INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (name, day)
);

-- Switches we flip by hand (for example 'reports_paused').
CREATE TABLE switches (
  name TEXT PRIMARY KEY,
  on_since TEXT NOT NULL
);
