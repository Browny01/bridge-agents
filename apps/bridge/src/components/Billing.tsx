import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button } from '@bridge/ui';
import { billingRequest } from '../lib/account';
import { nativeAvailable } from '../lib/native';
import { Group, Row } from './settings-ui';

const tiers = ['starter', 'pro', 'max'] as const;
type Tier = (typeof tiers)[number];
type Usage = { agents: number; awake: number; compute: number; storage: number; egress: number };
export type Summary = {
  plan: Tier | 'free';
  status: string;
  end: number | null;
  limits: Usage;
  usage: Usage;
  plans: Record<Tier, { usd: number; limits: Usage }>;
  canManage: boolean;
  canSubscribe: boolean;
  pending: Tier | null;
};
const title = (name: string) => name[0].toUpperCase() + name.slice(1);

export function stripeURL(value: string) {
  const url = new URL(value);
  if (
    !['https://checkout.stripe.com', 'https://billing.stripe.com'].includes(url.origin) ||
    url.protocol !== 'https:' ||
    url.username ||
    url.password
  )
    throw new Error('Invalid billing address');
  return url.href;
}

export function PlanRows({
  data,
  busy,
  open,
}: {
  data: Summary;
  busy: boolean;
  open: (plan?: Tier) => void;
}) {
  const { usage: u, limits: l } = data;
  const format = (value: number) => value.toLocaleString(undefined, { maximumFractionDigits: 3 });
  return (
    <>
      <Row
        title={title(data.plan)}
        hint={
          data.plan === 'free'
            ? 'Connect your own locally hosted agents.'
            : data.end
              ? 'Current period ends ' + new Date(data.end * 1000).toLocaleDateString()
              : undefined
        }
      >
        <Badge>
          {data.status === 'none' ? 'No subscription' : data.status.replaceAll('_', ' ')}
        </Badge>
      </Row>
      {data.canManage && (
        <Row title="Subscription and invoices">
          <Button disabled={busy} onClick={() => open()}>
            Manage billing
          </Button>
        </Row>
      )}
      {data.plan !== 'free' && (
        <Row
          title="Shared usage"
          hint={`${u.agents}/${l.agents} hosted · ${u.awake}/${l.awake} awake · ${format(u.compute / 3600)}/${l.compute / 3600} compute hours · ${format(u.storage / 1e9)}/${l.storage / 1e9} GB storage · ${format(u.egress / 1e9)}/${l.egress / 1e9} GB egress`}
        >
          <Badge>All agents</Badge>
        </Row>
      )}
      {tiers.map((name) => {
        const { usd, limits: m } = data.plans[name];
        return (
          <Row
            key={name}
            title={`${title(name)} · $${usd} USD/month`}
            hint={`${m.agents} hosted · ${m.awake} awake · ${m.compute / 3600} compute hours · ${m.storage / 1e9} GB storage · ${m.egress / 1e9} GB egress`}
          >
            {name === data.plan ? (
              <Badge tone="success">Current</Badge>
            ) : data.canSubscribe ? (
              <Button
                disabled={busy || Boolean(data.pending && data.pending !== name)}
                onClick={() => open(name)}
              >
                {data.pending === name ? 'Resume checkout' : 'Subscribe'}
              </Button>
            ) : null}
          </Row>
        );
      })}
    </>
  );
}

export function Billing() {
  const [data, setData] = useState<Summary>();
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);
  const [refresh, reload] = useState(0);
  useEffect(() => {
    let version = 0;
    async function load() {
      const current = ++version;
      try {
        const result = await billingRequest<Summary>('billing');
        // A self-hosted account server may be running an older API.
        if (
          !['free', ...tiers].includes(result.plan) ||
          typeof result.status !== 'string' ||
          (result.pending != null && !tiers.includes(result.pending)) ||
          !result.usage ||
          !result.limits ||
          tiers.some(
            (name) => !result.plans?.[name]?.limits || !Number.isFinite(result.plans[name].usd),
          )
        )
          throw new Error('Invalid billing response');
        if (current === version) {
          setData(result);
          setMessage('');
        }
      } catch (err) {
        if (current === version) {
          setData(undefined);
          setMessage(
            String(err).includes('Billing not configured')
              ? 'Billing isn’t set up on this account server.'
              : 'Couldn’t load billing. Check your account server connection.',
          );
        }
      }
    }
    const visible = () => {
      if (!document.hidden) void load();
    };
    void load();
    window.addEventListener('focus', visible);
    document.addEventListener('visibilitychange', visible);
    return () => {
      version++;
      window.removeEventListener('focus', visible);
      document.removeEventListener('visibilitychange', visible);
    };
  }, [refresh]);
  async function open(plan?: Tier) {
    setBusy(true);
    const tab = nativeAvailable ? null : window.open('about:blank', '_blank');
    try {
      if (!nativeAvailable && !tab) throw new Error('Pop-up blocked');
      if (tab) tab.opener = null;
      const result = await billingRequest<{ url: string }>(plan ? 'checkout' : 'portal', plan);
      const url = stripeURL(result.url);
      if (nativeAvailable) await invoke('open_billing', { url });
      else if (tab) tab.location.replace(url);
      else throw new Error();
    } catch {
      tab?.close();
      setMessage('Couldn’t open Stripe. Allow pop-ups, refresh billing and try again.');
    } finally {
      setBusy(false);
    }
  }
  return (
    <Group
      title="Plan & billing"
      description="Bridge Cloud uses your own model key. Proposed limits are shared across hosted agents, pending hosting benchmarks."
    >
      {data?.pending && (
        <Row
          title="Checkout in progress"
          hint="Resume your checkout or wait up to 32 minutes to choose another plan."
        >
          <Badge>{title(data.pending)}</Badge>
        </Row>
      )}
      {data && <PlanRows data={data} busy={busy} open={open} />}
      <Row title={message || (data ? 'Billing status' : 'Loading billing…')}>
        <Button variant="ghost" disabled={busy} onClick={() => reload(refresh + 1)}>
          Refresh
        </Button>
      </Row>
    </Group>
  );
}
