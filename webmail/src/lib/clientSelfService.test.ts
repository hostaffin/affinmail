import { describe, expect, it } from 'vitest';
import {
  generateMobileConfig,
  getDefaultDnsRecords,
  normalizeAppPassword,
  normalizeForwarding,
  normalizeMcpToken,
} from './clientSelfService';

describe('clientSelfService', () => {
  it('normalizes an app password row without any secret', () => {
    const entry = normalizeAppPassword({
      id: 'ap_1',
      label: 'Thunderbird',
      preview: 'abcd-****-****-wxyz',
      created_at: '2027-01-02T00:00:00Z',
      last_used_at: null,
    });
    expect(entry).toEqual({
      id: 'ap_1',
      label: 'Thunderbird',
      preview: 'abcd-****-****-wxyz',
      createdAt: '2027-01-02T00:00:00Z',
      lastUsedAt: null,
    });
    expect(JSON.stringify(entry)).not.toContain('password_hash');
  });

  it('normalizes an MCP token and drops unknown scopes', () => {
    const token = normalizeMcpToken({
      id: 'tid_1',
      name: 'Claude',
      token_prefix: 'aff_mcp_ab12',
      scopes: ['mcp:read', 'mcp:send', 'admin'],
      created_at: '2027-01-02T00:00:00Z',
      last_used_at: null,
    });
    expect(token.tokenPrefix).toBe('aff_mcp_ab12');
    expect(token.scopes).toEqual(['mcp:read', 'mcp:send']);
  });

  it('normalizes forwarding on and off', () => {
    expect(normalizeForwarding({ forward_to: 'b@demo.local', keep_copy: false })).toEqual({
      isEnabled: true,
      destination: 'b@demo.local',
      keepCopy: false,
    });
    expect(normalizeForwarding({ forward_to: null, keep_copy: true })).toEqual({
      isEnabled: false,
      destination: '',
      keepCopy: true,
    });
  });

  it('generates a mobileconfig for the mailbox', () => {
    const xml = generateMobileConfig('user@demo.local');
    expect(xml).toContain('user@demo.local');
    expect(xml).toContain('EmailAccountTypeIMAP');
  });

  it('lists default DNS records for a domain', () => {
    const records = getDefaultDnsRecords('demo.local');
    expect(records.some((r) => r.type === 'MX')).toBe(true);
  });
});
