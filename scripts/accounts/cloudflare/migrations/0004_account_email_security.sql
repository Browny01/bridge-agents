ALTER TABLE accounts ADD COLUMN email_verified INTEGER NOT NULL DEFAULT 0;

CREATE TABLE account_email_codes (
  owner TEXT NOT NULL REFERENCES accounts(credential) ON DELETE CASCADE,
  purpose TEXT NOT NULL CHECK (purpose IN ('verify', 'reset')),
  code TEXT NOT NULL,
  created INTEGER NOT NULL,
  expires INTEGER NOT NULL,
  PRIMARY KEY (owner, purpose)
) STRICT;

CREATE TRIGGER account_password_reset BEFORE UPDATE OF credential ON accounts
BEGIN
  DELETE FROM account_devices WHERE owner = OLD.credential;
  DELETE FROM pairing WHERE owner = OLD.credential;
  DELETE FROM account_email_codes WHERE owner = OLD.credential;
END;

CREATE TRIGGER account_email_confirmed AFTER UPDATE OF email_verified ON accounts
WHEN NEW.email_verified = 1
BEGIN
  DELETE FROM account_email_codes WHERE owner = NEW.credential AND purpose = 'verify';
END;
