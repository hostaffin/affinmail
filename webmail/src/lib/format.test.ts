import { describe, expect, it } from 'vitest';
import { formatBytes, formatMb } from './format';

describe('formatBytes', () => {
  it('formats the same value identically everywhere', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(null)).toBe('0 B');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1536)).toBe('1.5 KB');
    expect(formatBytes(33 * 1024 * 1024)).toBe('33.0 MB');
    expect(formatBytes(116 * 1024 ** 3)).toBe('116.0 GB');
  });

  it('formats MB quotas through the same scale', () => {
    expect(formatMb(10240)).toBe('10.0 GB');
    expect(formatMb(null)).toBe('—');
  });
});
