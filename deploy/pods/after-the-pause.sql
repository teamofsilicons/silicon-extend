-- Gives every pairing the time back that Extend was away. A pairing ends when nobody used it for the days its
-- owner chose. Nobody could use one while Extend was away, so without this the ones with little time left would end
-- when the server starts, and their people would have to pair again.
--
-- Run it once, on the new database: after `migrate` and after comparing the rows, right before `serve` starts there.
--
--   psql -X -v stopped=2026-12-27T10:00:00Z -f deploy/pods/after-the-pause.sql "$NEW"
--
-- `stopped` is the moment the old server stopped, in UTC. It changes one column, `last_activity_at` of the paired
-- devices, and shows only numbers. It refuses the old server's own database, and a pause of more than three days.
\set ON_ERROR_STOP on
\set QUIET on
BEGIN;
SET LOCAL timezone = 'UTC';
SELECT set_config('extend.stopped', :'stopped', true) \g /dev/null

DO $$
DECLARE
  stopped timestamptz := current_setting('extend.stopped');
BEGIN
  IF to_regclass('extend_global.copies') IS NULL THEN
    RAISE EXCEPTION 'nothing changed: this is the old server''s database, or migrate has not run on it';
  END IF;
  IF stopped > now() OR stopped < now() - interval '3 days' THEN
    RAISE EXCEPTION 'nothing changed: the old server must have stopped within the last three days';
  END IF;
END $$;

SELECT count(*) AS "pairings that would have run out in the pause"
  FROM extend.devices
 WHERE removed_at IS NULL
   AND last_activity_at + make_interval(days => pair_ttl_days) > current_setting('extend.stopped')::timestamptz
   AND last_activity_at + make_interval(days => pair_ttl_days) <= now();

WITH moved AS (
  UPDATE extend.devices
     SET last_activity_at = LEAST(now(), last_activity_at + (now() - current_setting('extend.stopped')::timestamptz))
   WHERE removed_at IS NULL
     AND last_activity_at + make_interval(days => pair_ttl_days) > current_setting('extend.stopped')::timestamptz
  RETURNING 1)
SELECT count(*) AS "pairings that got the time back" FROM moved;
COMMIT;
