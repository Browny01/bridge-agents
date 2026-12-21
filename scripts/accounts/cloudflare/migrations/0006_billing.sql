CREATE TABLE IF NOT EXISTS subscriptions (
  account_id TEXT PRIMARY KEY REFERENCES accounts(account_id),
  customer TEXT UNIQUE,
  subscription TEXT UNIQUE,
  price TEXT,
  plan TEXT NOT NULL DEFAULT 'free',
  status TEXT NOT NULL DEFAULT 'none',
  period_start INTEGER,
  period_end INTEGER,
  version INTEGER NOT NULL DEFAULT 0,
  checkout_plan TEXT,
  checkout_until INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE IF NOT EXISTS billing_events (
  id TEXT PRIMARY KEY,
  received INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS billing_usage (
  account_id TEXT REFERENCES accounts(account_id),
  period_start INTEGER NOT NULL,
  agents INTEGER NOT NULL,
  awake INTEGER NOT NULL,
  compute INTEGER NOT NULL,
  storage INTEGER NOT NULL,
  egress INTEGER NOT NULL,
  PRIMARY KEY(account_id, period_start)
) STRICT;
