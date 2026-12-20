import process from 'node:process';
import console from 'node:console';
import { paid, plans } from './plans.mjs';
import { stripeClient, testKey } from './stripe.mjs';

async function setup() {
  const dry = process.argv.includes('--dry-run');
  const key = process.env.STRIPE_SECRET_KEY;
  if ((key || !dry) && !testKey(key)) throw new Error();
  const stripe = dry ? null : stripeClient(key);
  for (const name of paid) {
    const product = 'bridge_' + name;
    const lookup = product + '_monthly';
    const amount = plans[name].usd * 100;
    const variable = 'STRIPE_PRICE_' + name.toUpperCase();
    if (dry) {
      console.log(lookup, plans[name].usd, 'USD/month', variable);
      continue;
    }
    const list = await stripe('products?ids[]=' + product);
    if (!list.data.length)
      await stripe(
        'products',
        { id: product, name: 'Bridge Cloud ' + name[0].toUpperCase() + name.slice(1) },
        product,
      );
    else if (!list.data[0].active) throw new Error();
    const prices = await stripe('prices?lookup_keys[]=' + lookup);
    const price =
      prices.data[0] ??
      (await stripe(
        'prices',
        {
          product,
          lookup_key: lookup,
          currency: 'usd',
          unit_amount: amount,
          'recurring[interval]': 'month',
        },
        lookup,
      ));
    if (
      !price.active ||
      price.product !== product ||
      price.unit_amount !== amount ||
      price.currency !== 'usd' ||
      price.recurring?.interval !== 'month' ||
      price.recurring.interval_count !== 1
    )
      throw new Error();
    console.log(variable + '=' + price.id);
  }
}
setup().catch(() => {
  console.error(
    'Setup failed. Check the Stripe test key, permissions and existing products and prices.',
  );
  process.exitCode = 1;
});
