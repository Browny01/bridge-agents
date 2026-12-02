import type { UiNode } from '@bridge/core';

// Pure helpers for generative UI (kept apart from components so they test without a DOM).

export function str(v: unknown) {
  return typeof v === 'string' ? v : v == null ? '' : String(v);
}

export const numberFormat = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });

/** Rounded steps for an axis: about `count` ticks covering min..max. */
export function niceTicks(min: number, max: number, count = 5): number[] {
  if (!Number.isFinite(min) || !Number.isFinite(max)) return [0];
  if (min === max) {
    const pad = Math.abs(min) || 1;
    min -= pad;
    max += pad;
  }
  const raw = (max - min) / Math.max(1, count);
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw) ?? raw;
  const out: number[] = [];
  for (let v = Math.floor(min / step) * step; v <= max + step * 1e-9; v += step)
    out.push(+v.toFixed(10));
  if (out[out.length - 1] < max) out.push(out[out.length - 1] + step);
  return out;
}

/** A metric's number as currency, percent (0.42 → 42%) or a plain number. */
export function metricValue(node: UiNode) {
  const v = node.value;
  if (typeof v !== 'number') return str(v);
  try {
    if (node.format === 'currency')
      return new Intl.NumberFormat(undefined, {
        style: 'currency',
        currency: str(node.currency) || 'USD',
        maximumFractionDigits: Math.abs(v) >= 1000 ? 0 : 2,
      }).format(v);
    if (node.format === 'percent')
      return new Intl.NumberFormat(undefined, {
        style: 'percent',
        maximumFractionDigits: 1,
      }).format(v);
  } catch {
    // An unknown currency code falls through to a plain number.
  }
  return numberFormat.format(v);
}
