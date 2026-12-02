import { describe, expect, it } from 'vitest';
import { metricValue, niceTicks } from '../lib/genui';

describe('generative UI helpers', () => {
  it('picks round axis steps that cover the data', () => {
    expect(niceTicks(0, 97, 5)).toEqual([0, 20, 40, 60, 80, 100]);
    expect(niceTicks(-3, 3, 4)).toEqual([-4, -2, 0, 2, 4]);
    const flat = niceTicks(5, 5);
    expect(flat[0]).toBeLessThan(5);
    expect(flat.at(-1)).toBeGreaterThan(5);
  });

  it('formats metric numbers', () => {
    expect(metricValue({ kind: 'metric', value: 14986003.97, format: 'currency' })).toMatch(
      /14,986,004/,
    );
    expect(metricValue({ kind: 'metric', value: 0.421, format: 'percent' })).toMatch(/42\.1\s?%/);
    expect(metricValue({ kind: 'metric', value: 'n/a' })).toBe('n/a');
    expect(metricValue({ kind: 'metric', value: 5, format: 'currency', currency: 'nope' })).toBe(
      '5',
    );
  });
});
