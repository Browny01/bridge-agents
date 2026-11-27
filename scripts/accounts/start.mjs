import process from 'node:process';
import console from 'node:console';
import { resendMailer } from './mail.mjs';
import { accountServer } from './server.mjs';

process.umask(0o077);
const server = accountServer(
  process.env.BRIDGE_ACCOUNTS_DB ?? 'bridge-accounts.sqlite',
  process.env.BRIDGE_ACCOUNTS_INVITE,
  {
    sendMail: resendMailer(process.env.RESEND_API_KEY, process.env.BRIDGE_ACCOUNTS_FROM),
    registrationLimit: Number(process.env.BRIDGE_ACCOUNTS_MAX ?? 25),
    behindCloudflare: process.env.BRIDGE_ACCOUNTS_CLOUDFLARE === '1',
  },
);
server.listen(Number(process.env.PORT ?? 9145), '127.0.0.1', () =>
  console.log('Bridge Accounts is listening on loopback. Use a TLS reverse proxy for clients.'),
);
