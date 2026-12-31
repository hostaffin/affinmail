import { describe, expect, it } from 'vitest';
import { apiErrorMessage, normalizeHealth } from './adminApi';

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
