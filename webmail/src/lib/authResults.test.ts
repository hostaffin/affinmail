import { describe, expect, it } from 'vitest';
import { authRows } from './authResults';

describe('authRows', () => {
  it('shows pass values with the signing domain and key size', () => {
    const rows = authRows({
      spf: { result: 'pass', domain: 'example.com' },
      dkim: { result: 'pass', domain: 'example.com', keyBits: 2048 },
      dmarc: { result: 'pass', domain: 'example.com' },
    });
    expect(rows.map((r) => [r.key, r.value, r.tone])).toEqual([
      ['spf', 'PASS', 'pass'],
      ['dkim', 'PASS', 'pass'],
      ['dmarc', 'PASS', 'pass'],
    ]);
    expect(rows[1].detail).toBe('example.com · 2048-bit');
  });

  it('marks fail results red', () => {
    const rows = authRows({ spf: { result: 'fail' }, dmarc: { result: 'fail' } });
    expect(rows[0].tone).toBe('fail');
    expect(rows[2].tone).toBe('fail');
  });

  it('treats a missing method as an honest none, not a pass', () => {
    const rows = authRows({ spf: { result: 'pass' } });
    expect(rows[1].value).toBe('N/A');
    expect(rows[1].tone).toBe('none');
    expect(rows[2].tone).toBe('none');
  });

  it('treats no auth results at all as none', () => {
    const rows = authRows(null);
    expect(rows).toHaveLength(3);
    expect(rows.every((r) => r.tone === 'none')).toBe(true);
  });

  it('omits key size when the header did not state one', () => {
    const rows = authRows({ dkim: { result: 'pass', domain: 'd.example' } });
    expect(rows[1].detail).toBe('d.example');
  });
});
