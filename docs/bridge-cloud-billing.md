# Bridge Cloud billing

This integration is test-only. Free accounts can connect locally hosted agents. Paid plans use the customer's model key. The following account-wide allowances are **proposed pending hosting benchmarks**.

| Plan    | Monthly USD | Hosted | Awake | Standard compute hours | Storage GB | Egress GB |
| ------- | ----------: | -----: | ----: | ---------------------: | ---------: | --------: |
| Starter |           9 |      1 |     1 |                    100 |          2 |         2 |
| Pro     |          19 |      3 |     2 |                    300 |          5 |         5 |
| Max     |          49 |     10 |     4 |                    900 |         15 |        15 |

## Configure a test account

1. Create or connect a dedicated Bridge Stripe sandbox. Keep each sandbox paired with its own account database. Provide a test secret through a secret manager as `STRIPE_SECRET_KEY`. Setup needs product and price read/write access. The server needs customer creation, subscription reads, Checkout and Portal session creation. Never put keys in Vite variables, source control or logs. Both entry points refuse live keys. There is no live override.
2. From the repository root, preview with `node scripts/accounts/stripe-setup.mjs --dry-run`. When ready, run `node scripts/accounts/stripe-setup.mjs` in the sandbox environment. It creates or reuses three products and their monthly prices by stable product ID and lookup key (for example `bridge_starter_monthly`). Copy the printed `STRIPE_PRICE_STARTER`, `STRIPE_PRICE_PRO` and `STRIPE_PRICE_MAX` assignments into the account server environment. Investigate inactive or conflicting catalog entries before retrying.
3. In the sandbox [Customer Portal](https://docs.stripe.com/customer-management), enable invoices, payment method updates, cancellation at renewal and switching between those three prices. Keep quantity fixed at one. Schedule downgrades at renewal and apply upgrades immediately. Set payment methods in Stripe. Checkout leaves automatic tax off.
4. Create a [snapshot webhook destination](https://docs.stripe.com/billing/subscriptions/webhooks) at the account server's public HTTPS origin plus `/v1/billing/webhook`. Subscribe to `checkout.session.completed`, `customer.subscription.created`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid` and `invoice.payment_failed`. Store this destination's signing secret as `STRIPE_WEBHOOK_SECRET`. For local forwarding use the listener's signing secret. Preserve the raw body and Stripe-Signature header. Keep the server clock synchronized within five minutes.
5. Set `BILLING_SUCCESS_URL`, `BILLING_CANCEL_URL` and `BILLING_PORTAL_RETURN_URL` to HTTPS pages you control that direct users back to Settings → Account. A redirect never grants access. The app refreshes on focus or visibility change. Use Refresh if the webhook is still in transit.
6. For Node supply the above environment to the existing accounts service and restart it. SQLite applies migration 0006 on startup. For Workers apply D1 migrations through 0006 before enabling billing, use Worker secrets for both secrets and set the other six variables as shown in [wrangler.example.toml](../scripts/accounts/cloudflare/wrangler.example.toml). The app uses its existing Bridge Accounts origin and device session. Missing configuration disables billing only.
7. In a sandbox build sign in, subscribe using a Stripe test payment method, inspect event deliveries, then verify the plan on a second device. Exercise renewal, payment failure, recovery and cancellation before any production work.

## Entitlements and provisioning

The server links the immutable Bridge account ID to a Stripe customer and subscription. Checkout allows one pending session per account for 32 minutes. Resume the same plan or wait for expiration before switching. The server checks Stripe for existing subscriptions as well. Manage an existing subscription through the portal.

Signed events trigger a fresh subscription read. Processed event IDs are retained for deduplication. Only a recognized price with active or trialing status inside its Stripe period grants hosting. The period is start-inclusive and end-exclusive in Unix seconds. Past due, canceled, unpaid, incomplete, paused, unknown prices and expiry mean Free immediately. An invoice updates access according to the current subscription status. Scheduled cancellations retain access until expiry. Upgrades preserve usage. A lower tier takes effect at the next period.

Future trusted hosting code must call `reserve(first, accountId, delta)` from [plans.mjs](../scripts/accounts/plans.mjs) before allocating or consuming resources. Pass a SQLite or D1 function returning the first row of a parameterized statement, including writes with RETURNING. A false result denies the operation. Concurrent changes can be retried after rereading usage. Reserve hosted and awake counts together when starting an awake agent. Release counts and storage with negative deltas. Compute seconds and egress bytes only increase within a period. These counters reset at renewal while existing agents, awake counts and stored bytes carry over. A GB is one billion bytes. No automatic overage charges.

Hosting, resource reconciliation and shutdown after entitlement loss, benchmark validation, production tax setup, live payments and deployment remain outside this change. No hosted agent is provisioned by subscribing.
