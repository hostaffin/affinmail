import { describe, expect, it } from 'vitest';
import { hostnameLabel, parseServerInfo, serverAdminTitle, formatUptime } from './serverInfo';

describe('serverInfo', () => {
  it('labels hostnames WHM-style', () => {
    expect(hostnameLabel('s.dev.com')).toBe('s');
    expect(hostnameLabel('103.161.47.14')).toBe('103.161.47.14');
    expect(serverAdminTitle('s')).toBe('[s] Server Admin \u00b7 AffinMail');
  });
  it('parses the API payload', () => {
    const info = parseServerInfo({
      hostname: 's.dev.com', hostname_label: 's',
      load: { one: 0.42, five: 0.35, fifteen: 0.28 },
      uptime_seconds: 90061, cpu_count: 4,
      memory: { used_bytes: 10, total_bytes: 20 },
      disk: { used_bytes: 30, total_bytes: 40 }, version: '1.0.0',
    });
    expect(info?.hostnameLabel).toBe('s');
    expect(info?.load.one).toBe(0.42);
    expect(formatUptime(90061)).toBe('1d 1h');
    expect(parseServerInfo(null)).toBeNull();
  });
});
