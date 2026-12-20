ALTER TABLE accounts ADD COLUMN account_id TEXT;
UPDATE accounts SET account_id = lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) ||
  '-4' || substr(hex(randomblob(2)), 2) || '-' || substr('89ab', 1 + (random() & 3), 1) ||
  substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6)));
CREATE UNIQUE INDEX accounts_id ON accounts(account_id);
CREATE TRIGGER immutable_account_id BEFORE UPDATE OF account_id ON accounts
BEGIN
  SELECT RAISE(ABORT, 'immutable account ID');
END;
CREATE TRIGGER required_account_id BEFORE INSERT ON accounts WHEN NEW.account_id IS NULL
BEGIN
  SELECT RAISE(ABORT, 'missing account ID');
END;
