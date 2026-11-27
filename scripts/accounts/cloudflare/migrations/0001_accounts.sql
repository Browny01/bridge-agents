CREATE TABLE IF NOT EXISTS accounts (
  credential TEXT PRIMARY KEY,
  revision INTEGER NOT NULL DEFAULT 0,
  snapshot TEXT
) STRICT;

CREATE TABLE IF NOT EXISTS pairing (
  owner TEXT PRIMARY KEY,
  claim TEXT UNIQUE NOT NULL,
  sealed TEXT NOT NULL,
  expires INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS pairing_expires ON pairing(expires);
