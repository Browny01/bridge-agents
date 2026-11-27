ALTER TABLE accounts ADD COLUMN device_required INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pairing ADD COLUMN issuer TEXT;

CREATE TABLE account_devices (
  token TEXT PRIMARY KEY,
  owner TEXT NOT NULL REFERENCES accounts(credential) ON DELETE CASCADE,
  id TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  created INTEGER NOT NULL,
  expires INTEGER NOT NULL
) STRICT;
CREATE INDEX account_devices_owner ON account_devices(owner, expires);

CREATE TRIGGER account_devices_enable AFTER INSERT ON account_devices
BEGIN
  UPDATE accounts SET device_required = 1 WHERE credential = NEW.owner AND device_required = 0;
  DELETE FROM pairing WHERE owner = NEW.owner AND issuer IS NULL;
END;

CREATE TRIGGER account_devices_cancel_pairs AFTER DELETE ON account_devices
BEGIN
  DELETE FROM pairing WHERE issuer = OLD.token;
END;
