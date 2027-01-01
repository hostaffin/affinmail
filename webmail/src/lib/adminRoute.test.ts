import { describe, expect, it } from 'vitest';
import { adminPathForTab, adminTabFromPath } from './adminRoute';

describe('adminRoute', () => {
  it('maps tabs to paths and back', () => {
    expect(adminPathForTab('dashboard')).toBe('/overview');
    expect(adminPathForTab('domains')).toBe('/domains');
    expect(adminPathForTab('apikeys')).toBe('/api-keys');
    expect(adminTabFromPath('/overview')).toBe('dashboard');
    expect(adminTabFromPath('/mailboxes')).toBe('mailboxes');
    expect(adminTabFromPath('/rate-limits')).toBe('ratelimits');
  });
  it('falls back to overview', () => {
    expect(adminTabFromPath('/')).toBe('dashboard');
    expect(adminTabFromPath('/nope')).toBe('dashboard');
  });
});
