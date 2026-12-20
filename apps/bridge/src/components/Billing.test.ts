import { createElement } from 'react';
import { expect, it, vi } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';
import { PlanRows, stripeURL, type Summary } from './Billing';
vi.mock('../lib/account', () => ({ billingRequest: vi.fn() }));
vi.mock('../lib/native', () => ({ nativeAvailable: false }));

it('only opens HTTPS Stripe checkout and portal URLs', () => {
  for (const host of ['checkout.stripe.com', 'billing.stripe.com'])
    expect(stripeURL('https://' + host + '/a')).toBe('https://' + host + '/a');
  for (const value of [
    'http://checkout.stripe.com',
    'https://checkout.stripe.com.example.org',
    'https://billing.stripe.com@evil.test',
    'https://a@billing.stripe.com',
    'https://billing.stripe.com:8080',
    'javascript:alert(1)',
    'blob:https://checkout.stripe.com/x',
  ])
    expect(() => stripeURL(value)).toThrow();
});
it('offers checkout on Free and shared usage and management on paid accounts', () => {
  const limits = { agents: 3, awake: 2, compute: 1080000, storage: 5e9, egress: 5e9 };
  const data: Summary = {
    plan: 'free',
    status: 'none',
    pending: null,
    canSubscribe: true,
    canManage: false,
    end: null,
    limits,
    usage: { ...limits, compute: 3600 },
    plans: { starter: { usd: 9, limits }, pro: { usd: 19, limits }, max: { usd: 49, limits } },
  };
  const render = () =>
    renderToStaticMarkup(createElement(PlanRows, { data, busy: false, open: vi.fn() }));
  expect(render().match(/Subscribe/g)).toHaveLength(3);
  Object.assign(data, { plan: 'pro', status: 'active', canSubscribe: false, canManage: true });
  const html = render();
  expect(html).toContain('1/300 compute hours');
  expect(html).toContain('Manage billing');
  expect(html).not.toContain('Subscribe');
});
