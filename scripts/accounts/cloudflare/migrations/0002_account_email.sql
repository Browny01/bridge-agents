ALTER TABLE accounts ADD COLUMN email_hash TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS accounts_email_hash ON accounts(email_hash);
