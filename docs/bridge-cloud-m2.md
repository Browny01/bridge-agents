# Sharing OpenClaw and Bridge Native

Use the [local account server and device setup](bridge-cloud-m1.md). Update the server
and both apps for the new provider types. Existing Hermes registrations still work.
In **Settings → Account → Shared agents**, select direct connections on the host.
On the second device, refresh agents and connect. A share covers every profile on
that connection. Only share with devices you trust to operate the agent and its tools.

- **OpenClaw** uses the OpenClaw preset and a saved gateway secret. Enable the
  OpenAI-compatible chat endpoint on the gateway. Bridge lists models and streams
  chat with the same session key across turns. If model discovery returns 404,
  the host supplies its configured fallback model when available. Relayed chat
  history lives in client memory for the connection. OpenClaw may retain its own
  session. Cancelling a turn or revoking the host aborts the HTTP stream.
- **Bridge Native** uses the host's local runtime or saved pairing token. The
  host enforces the remote RPC allowlist even for a local runtime. Agent operations,
  approvals and tools remain available. Provider administration and binary screen
  streams are excluded. Closing the connection does not cancel an admitted turn.
- **Grok Bot and Muse** remain experimental through Agent Link. They are outside
  the sharing picker.

The account server sees the provider type alongside the existing labels.
The encrypted channel binds OpenClaw and Native sessions to that type. The host
constructs OpenClaw requests from its configured path and two fixed operations.
The client cannot select an HTTP origin, arbitrary route or credential.
The [M1 lease and frame limits](bridge-cloud-m1.md#scope-and-trust) still apply,
including to attachments and large runtime responses. This is local sharing.
No hosted agent or subscription is created.
