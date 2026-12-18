export const queries = {
  create:
    'INSERT OR IGNORE INTO accounts (credential, email_hash, account_id) SELECT ?1, ?2, ?4 WHERE (SELECT COUNT(*) FROM accounts) < ?3',
  emailOwner: 'SELECT credential FROM accounts WHERE email_hash = ?',
  owner: 'SELECT 1 FROM accounts WHERE credential = ?',
  lookup: `SELECT revision, snapshot FROM accounts WHERE
    (credential = ?1 AND device_required = 0)
    OR credential = (SELECT owner FROM account_devices WHERE token = ?1 AND expires > ?2)`,
  update: `UPDATE accounts SET revision = revision + 1, snapshot = ?1 WHERE revision = ?3 AND (
    (credential = ?2 AND device_required = 0)
    OR credential = (SELECT owner FROM account_devices WHERE token = ?2 AND expires > ?4)
  )`,
  enroll: `INSERT INTO account_devices(token, owner, id, name, created, expires)
    SELECT ?1, credential, ?3, ?4, ?5, ?6 FROM accounts WHERE credential = ?2
      AND (?7 IS NULL OR EXISTS (SELECT 1 FROM account_devices WHERE owner = ?2 AND token = ?7 AND expires > ?5))
      AND (SELECT COUNT(*) FROM account_devices WHERE owner = ?2 AND expires > ?5) < 32
    RETURNING id`,
  list: `SELECT id, name, created, expires, token = ?1 AS current FROM account_devices
    WHERE expires > ?2 AND owner = (SELECT owner FROM account_devices WHERE token = ?1 AND expires > ?2)
    ORDER BY created DESC`,
  revoke: `DELETE FROM account_devices WHERE id = ?3
    AND owner = (SELECT owner FROM account_devices WHERE token = ?1 AND expires > ?2)
    RETURNING id`,
  security: `SELECT email_verified FROM accounts WHERE credential = (
    SELECT owner FROM account_devices WHERE token = ?1 AND expires > ?2
  )`,
  emailCode: `INSERT INTO account_email_codes(owner, purpose, code, created, expires)
    SELECT credential, ?3, ?4, ?5, ?6 FROM accounts WHERE email_hash = ?1 AND (
      (?3 = 'reset' AND email_verified = 1)
      OR (?3 = 'verify' AND email_verified = 0 AND credential = (
        SELECT owner FROM account_devices WHERE token = ?2 AND expires > ?5
      ))
    )
    ON CONFLICT(owner,purpose) DO UPDATE SET code=excluded.code, created=excluded.created,
      expires=excluded.expires WHERE account_email_codes.created <= ?5 - 60000
    RETURNING owner`,
  clearEmailCode: 'DELETE FROM account_email_codes WHERE owner = ? AND purpose = ? AND code = ?',
  verifyEmail: `UPDATE accounts SET email_verified = 1 WHERE email_hash = ?1 AND email_verified = 0
    AND credential = (SELECT owner FROM account_devices WHERE token = ?2 AND expires > ?4)
    AND EXISTS (SELECT 1 FROM account_email_codes WHERE owner = credential AND purpose = 'verify'
      AND code = ?3 AND expires > ?4) RETURNING email_verified`,
  resetPassword: `UPDATE accounts SET credential = ?2, device_required = 1, revision = revision + 1,
    snapshot = NULL WHERE email_hash = ?1 AND credential <> ?2 AND email_verified = 1
    AND EXISTS (SELECT 1 FROM account_email_codes WHERE owner = credential AND purpose = 'reset'
      AND code = ?3 AND expires > ?4) RETURNING revision`,
  prune: 'DELETE FROM account_devices WHERE owner = ? AND expires <= ?',
  expire: 'DELETE FROM pairing WHERE expires <= ?',
  issue: `INSERT INTO pairing(owner, claim, sealed, expires, issuer)
    SELECT credential, ?2, ?3, ?4, CASE WHEN credential = ?1 THEN NULL ELSE ?1 END
    FROM accounts WHERE
      (credential = ?1 AND device_required = 0)
      OR credential = (SELECT owner FROM account_devices WHERE token = ?1 AND expires > ?5)
    ON CONFLICT(owner) DO UPDATE SET claim=excluded.claim, sealed=excluded.sealed,
      expires=excluded.expires, issuer=excluded.issuer RETURNING expires`,
  redeem: `DELETE FROM pairing WHERE claim = ?1 AND expires > ?2 AND
    (issuer IS NULL OR EXISTS(SELECT 1 FROM account_devices WHERE token = issuer AND expires > ?2))
    RETURNING sealed, owner, issuer`,
};
