import { describe, expect, it } from 'vitest';
import {
  formatAddressList,
  parseAddressList,
  validateSpamPrefs,
  type SpamPrefsPayload,
} from './spamPrefs';

const base: SpamPrefsPayload = {
  enabled: true,
  reject_threshold: null,
  header_threshold: null,
  greylist_threshold: null,
  whitelist: [],
  blacklist: [],
};

describe('spamPrefs', () => {
  it('parses lists separated by newlines and commas', () => {
    expect(parseAddressList('a@x.com\nb@y.com, c@z.com\n\n')).toEqual([
      'a@x.com',
      'b@y.com',
      'c@z.com',
    ]);
  });

  it('round-trips a list through format/parse', () => {
    const entries = ['a@x.com', 'b@y.com'];
    expect(parseAddressList(formatAddressList(entries))).toEqual(entries);
  });

  it('accepts defaults', () => {
    expect(validateSpamPrefs(base)).toBeNull();
  });

  it('rejects out-of-range thresholds', () => {
    expect(validateSpamPrefs({ ...base, reject_threshold: -1 })).toMatch(/between 0 and 1000/);
    expect(validateSpamPrefs({ ...base, header_threshold: 1001 })).toMatch(/between 0 and 1000/);
  });

  it('rejects too many entries', () => {
    const list = Array.from({ length: 101 }, (_, i) => `u${i}@x.com`);
    expect(validateSpamPrefs({ ...base, blacklist: list })).toMatch(/limited to 100 entries/);
  });

  it('rejects entries with quotes or control characters', () => {
    expect(validateSpamPrefs({ ...base, whitelist: ['bad"@x.com'] })).toMatch(/Invalid whitelist/);
    expect(validateSpamPrefs({ ...base, whitelist: ['bad\n@x.com'] })).toMatch(/Invalid whitelist/);
  });
});
