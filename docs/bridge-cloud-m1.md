# Account-linked Hermes gateways

This milestone runs with the single-process Node account server. The Worker does
not advertise relay support. Its shared account queries require migration 0005
before a future rollout. No remote migration is part of this change.

## Local exercise

1. Set `BRIDGE_ACCOUNTS_INVITE` to a private random string of at least 32 characters.
   Run `node scripts/accounts/start.mjs`. The default listener is 127.0.0.1 on port 9145.
2. Sign in on the host and use **Pair another device** to enroll the second
   app profile with its own keychain. HTTP is limited to loopback. Across machines
   use a trusted HTTPS account origin. Only the account server needs to be
   reachable by both clients.
3. Connect to Hermes normally on the host. Under Settings → Account, select the
   gateway and click **Share selected**. Keep the app open. Direct gateways
   require a saved keychain token. Local discovery uses a fresh bootstrap ticket.
4. On the other device click **Refresh agents**, then **Connect**. Check profiles
   and chat. Click **Revoke host** to end all streams for that registration.
   Revoke the device itself to prevent re-registration with that device token.

## Scope and trust

The Tauri host limits relayed Hermes RPCs to connection setup, profile and
session reads, session creation and resumption, chat, interruption, usage,
model options and approval or clarification replies. Chat can still invoke agent
tools across profiles. Share only with trusted devices. Configuration, command
dispatch, MCP, skills, attachments and display operations are excluded. Choose labels suitable for the account server to see.
The relay sees device and gateway labels, identifiers, traffic sizes and timing.
It receives neither gateway URLs nor gateway authentication material.

Each long poll is authenticated by an enrolled device. The relay binds a random
single-use ticket to that device, host and gateway for 30 seconds. The host
challenges the connecting device before opening Hermes. Both ends derive separate directional
keys using HKDF-SHA256 with a random 256-bit pairing secret and the registration,
agent and channel IDs. AES-GCM authenticates direction and
sequence. This trusts the account service for authorization and all paired
devices with the shared secret. Device revocation does not rotate that secret.

## Security upgrade

Update both apps and the local server before sharing. Restart sharing and pair
again from one trusted device. Each password login and each legacy two-part
keychain session gets a fresh relay key. Restarts retain the upgraded keychain
entry. Only pairing transfers the key, sealed under the random pairing code.
Keep that code private. Password-based settings sync deliberately excludes this
key because the account database holds a password verifier. Independent logins
still sync appearance and see registrations but cannot complete a relay handshake.
Old pairing payloads transfer settings only. Older apps cannot read new pairings.
Password reset invalidates all device sessions. Sign in and pair again afterward.
A stolen key is not erased remotely. The server can still deny service, relabel
registrations or reuse IDs. Endpoints and the installed client must be trusted.

Per second the relay accepts up to 256 authenticated requests per device and
512 per account. A busy listener retries with backoff within the lease. Expired
leases require explicit re-sharing. Channel handling is serial on each host.

Registrations live in memory and expire after 20 seconds without a poll,
checked every five seconds. Revocation and password reset invalidate active
routes immediately. Restarting the server or losing the connector requires
explicit re-sharing. No prompt is retried. The local prototype allows 16
gateways and 16 active channels per host, 1 MiB encoded requests, and 128
queued events or 4 MiB per mailbox. Oversized frames can interrupt a session.
