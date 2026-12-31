import { describe, expect, it } from 'vitest';
import {
  apiErrorMessage,
  normalizeDeliverability,
  normalizeHealth,
  normalizeSystemLogs,
  normalizeTrackResult,
} from './adminApi';

describe('apiErrorMessage', () => {
  it('reads the Rust API nested error object instead of rendering [object Object]', () => {
    expect(
      apiErrorMessage(
        { error: { code: 401, message: 'Invalid administrator credentials' } },
        401,
      ),
    ).toBe('Invalid administrator credentials');
  });

  it('keeps the login throttle message readable', () => {
    expect(
      apiErrorMessage(
        { error: { code: 429, message: 'Too many failed logins; retry after 60s' } },
        429,
      ),
    ).toBe('Too many failed logins; retry after 60s');
  });

  it('still supports the legacy string error shape', () => {
    expect(apiErrorMessage({ error: 'Legacy failure' }, 400)).toBe('Legacy failure');
  });

  it('falls back to the HTTP status for empty or malformed payloads', () => {
    expect(apiErrorMessage(null, 502)).toBe('HTTP 502');
    expect(apiErrorMessage({ error: { code: 500 } }, 500)).toBe('HTTP 500');
    expect(apiErrorMessage({ error: { message: 42 } }, 500)).toBe('HTTP 500');
  });
});

describe('normalizeHealth', () => {
  it('passes through a healthy authenticated health/detail payload', () => {
    expect(
      normalizeHealth({
        service: 'AffinMail API',
        version: '0.1.0',
        checks: { postgres: true, redis: true, mail: true },
      }),
    ).toEqual({
      service: 'AffinMail API',
      version: '0.1.0',
      checks: { postgres: true, redis: true, mail: true },
    });
  });

  it('treats the public liveness-only payload as no checks, not healthy', () => {
    // Regression: health() used to read /health, which only returns
    // { status: 'ok' }, so the dashboard always showed 0/3 degraded.
    expect(normalizeHealth({ status: 'ok' } as never).checks).toEqual({
      postgres: false,
      redis: false,
      mail: false,
    });
  });

  it('counts missing or non-boolean checks as down', () => {
    expect(
      normalizeHealth({ checks: { postgres: true } as never }).checks,
    ).toEqual({ postgres: true, redis: false, mail: false });
    expect(normalizeHealth(null).checks).toEqual({
      postgres: false,
      redis: false,
      mail: false,
    });
  });
});

describe('normalizeDeliverability', () => {
  it('turns the backend checks object into the array the UI maps over', () => {
    const r = normalizeDeliverability({
      domain: 'affinmail.local',
      deliverability_score: 0,
      checks: {
        mx: { status: 'fail', found: null, expected: 'mail.affinmail.local' },
        spf: { status: 'unknown', record: null, expectedIp: '203.0.113.10' },
        dkim: { status: 'unknown', selector: null, dnsHost: null, source: 'unavailable' },
        dmarc: { status: 'warn', record: 'v=DMARC1; p=none', policy: 'none' },
      },
      catchAllAddress: null,
    });
    expect(r.checks).toHaveLength(4);
    expect(r.checks[0]).toMatchObject({ type: 'MX', published: false, status: 'fail' });
    expect(r.checks[1]).toMatchObject({ type: 'SPF', status: 'unknown' });
    expect(r.checks[3]).toMatchObject({ type: 'DMARC', name: '_dmarc.affinmail.local' });
    expect(r.signatures).toEqual([]);
    expect(r.records).toEqual([]);
    expect(r.catchAllAddress).toBeNull();
  });

  it('derives a signature row from a live DKIM selector', () => {
    const r = normalizeDeliverability({
      domain: 'example.com',
      checks: { dkim: { status: 'pass', selector: 's1', dnsHost: 's1._domainkey.example.com' } },
    });
    expect(r.checks[0]).toMatchObject({ published: true, name: 's1._domainkey.example.com' });
    expect(r.signatures).toEqual([
      { id: null, selector: 's1', algorithm: 'unknown', stage: null },
    ]);
  });

  it('survives empty and malformed payloads', () => {
    expect(normalizeDeliverability(null).checks).toEqual([]);
    expect(normalizeDeliverability({ checks: 'nope' }).signatures).toEqual([]);
  });
});

describe('normalizeTrackResult', () => {
  it('builds lines from backend records when lines is absent', () => {
    const r = normalizeTrackResult(
      {
        records: [
          { line: 'raw log line', queue_id: 'ABC123', status: 'sent' },
          { timestamp: '2026-12-31T00:00:00Z', queue_id: 'DEF456', status: 'bounced', dsn: '5.1.1' },
        ],
        count: 2,
      },
      'alice@affinmail.local',
      24,
    );
    expect(r.lines).toEqual([
      'raw log line',
      '2026-12-31T00:00:00Z DEF456 status=bounced dsn=5.1.1',
    ]);
    expect(r.count).toBe(2);
  });

  it('passes through a lines payload and defaults to empty', () => {
    expect(normalizeTrackResult({ lines: ['a', 42, 'b'] }, 'q', 48).lines).toEqual(['a', 'b']);
    expect(normalizeTrackResult(null, 'q', 24).lines).toEqual([]);
  });
});

describe('normalizeSystemLogs', () => {
  it('maps the backend logs field to the lines the UI renders', () => {
    expect(normalizeSystemLogs({ logs: ['one', 'two'] })).toEqual({
      service: 'mail',
      count: 2,
      lines: ['one', 'two'],
    });
    expect(normalizeSystemLogs({ service: 'mail', lines: ['x'] }).lines).toEqual(['x']);
    expect(normalizeSystemLogs(null).lines).toEqual([]);
  });
});
