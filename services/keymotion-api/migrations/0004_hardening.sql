-- Hardening after review: a report's own comment (deleted, not edited, on
-- "Delete my data"), failed attempts so one bad report can't stop the job,
-- and the forget queue by report.
ALTER TABLE reports ADD COLUMN comment_id INTEGER;
ALTER TABLE reports ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE forget_queue ADD COLUMN report_id INTEGER;
ALTER TABLE forget_queue ADD COLUMN comment_id INTEGER;
ALTER TABLE forget_queue ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
