# Account-linked Hermes gateways

This milestone runs with the single-process Node account server. The Worker does
not advertise relay support. Its shared account queries require migration 0005
before a future rollout. No remote migration is part of this change.

## Local exercise

1. Set `BRIDGE_ACCOUNTS_INVITE` to a private random string of at least 32 characters.
   Run `node scripts/accounts/start.mjs`. The default listener is 127.0.0.1 on port 9145.
2. Use two separate Bridge app profiles with independent keychains. Sign in or
   pair both to the same account. HTTP is limited to loopback. Across machines
   use a trusted HTTPS account origin. Only the account server needs to be
   reachable by both clients.
3. Connect to Hermes normally on the host. Under Settings → Account, select the
   gateway and click **Share selected**. Keep the app open. Direct gateways
   require a saved keychain token. Local discovery uses a fresh bootstrap ticket.
4. On the other device click **Refresh agents**, then **Connect**. Check profiles
   and chat. Click **Revoke host** to end all streams for that registration.
   Revoke the device itself to prevent re-registration with that device token.

## Scope and trust

A share grants the same Hermes JSON-RPC access as the local Bridge gateway,
including all profiles, tools and approvals. The host retains its existing
Tauri frame checks. HTTP management operations and binary screen streams are
outside this transport. Choose labels suitable for the account server to see.
The relay sees device and gateway labels, identifiers, traffic sizes and timing.
It receives neither gateway URLs nor gateway authentication material.

Each long poll is authenticated by an enrolled device. The relay binds a random
single-use ticket to that device, host and gateway for 30 seconds. The host
challenges the connecting device before opening Hermes. Both ends derive a
channel key from the shared account encryption secret using HKDF-SHA256 with
the registration, agent and channel IDs. AES-GCM authenticates direction and
sequence. This trusts the account service for authorization and all paired
devices with the shared secret. Device revocation does not rotate that secret.

Registrations live in memory and expire after 20 seconds without a poll,
checked every five seconds. Revocation and password reset invalidate active
routes immediately. Restarting the server or losing the connector requires
explicit re-sharing. No prompt is retried. The local prototype allows 16
gateways and 16 active channels per host, 1 MiB encoded requests, and 128
queued events or 4 MiB per mailbox. Oversized frames can interrupt a session.
