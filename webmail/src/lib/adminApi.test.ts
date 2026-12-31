import { describe, expect, it } from 'vitest';
import { apiErrorMessage } from './adminApi';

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
