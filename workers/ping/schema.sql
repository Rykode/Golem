-- Daily totals only: there is no row per user and nothing that identifies one.
CREATE TABLE IF NOT EXISTS pings (
  day TEXT NOT NULL,
  platform TEXT NOT NULL,
  app_version TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 0,
  new INTEGER NOT NULL DEFAULT 0,
  monthly INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (day, platform, app_version)
);
