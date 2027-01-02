// Mailbox self-service client: app passwords, AI/MCP tokens and forwarding.
// Real API calls to /api/v1/client/mailboxes/{email}/... — the server
// verifies the signed-in mailbox's own Basic/SSO credentials and scopes
// every row to that mailbox. Secrets are shown once by the server and are
// never stored in the browser.

import { getAuth } from './jmap';

export type McpScope = 'mcp:read' | 'mcp:write' | 'mcp:send';

export interface McpToken {
  id: string;
  name: string;
  tokenPrefix: string;
  scopes: McpScope[];
  createdAt: string;
  lastUsedAt: string | null;
}

export interface AppPassword {
  id: string;
  label: string;
  preview: string;
  createdAt: string;
  lastUsedAt: string | null;
}

export interface ForwardingSettings {
  isEnabled: boolean;
  destination: string;
  keepCopy: boolean;
}

export interface DnsRecordItem {
  type: 'MX' | 'TXT';
  name: string;
  value: string;
  priority?: number;
  purpose: string;
  status: 'verified' | 'pending' | 'missing';
}

interface RawAppPassword {
  id: string;
  label: string;
  preview: string;
  created_at: string;
  last_used_at: string | null;
}

interface RawMcpToken {
  id: string;
  name: string;
  token_prefix: string;
  scopes: string[];
  created_at: string;
  last_used_at: string | null;
}

export function normalizeAppPassword(raw: RawAppPassword): AppPassword {
  return {
    id: raw.id,
    label: raw.label,
    preview: raw.preview,
    createdAt: raw.created_at,
    lastUsedAt: raw.last_used_at ?? null,
  };
}

export function normalizeMcpToken(raw: RawMcpToken): McpToken {
  return {
    id: raw.id,
    name: raw.name,
    tokenPrefix: raw.token_prefix,
    scopes: (raw.scopes ?? []).filter(
      (s): s is McpScope => s === 'mcp:read' || s === 'mcp:write' || s === 'mcp:send'
    ),
    createdAt: raw.created_at,
    lastUsedAt: raw.last_used_at ?? null,
  };
}

export function normalizeForwarding(raw: {
  forward_to?: string | null;
  keep_copy?: boolean;
}): ForwardingSettings {
  return {
    isEnabled: Boolean(raw.forward_to),
    destination: raw.forward_to ?? '',
    keepCopy: raw.keep_copy ?? true,
  };
}

async function selfServiceFetch<T>(
  userEmail: string,
  suffix: string,
  init?: RequestInit
): Promise<T> {
  if (!userEmail.includes('@')) throw new Error('Not signed in');
  const auth = getAuth();
  const res = await fetch(
    `/api/v1/client/mailboxes/${encodeURIComponent(userEmail)}${suffix}`,
    {
      ...init,
      headers: {
        ...(auth ? { Authorization: `Basic ${auth.basic}` } : {}),
        ...(init?.body ? { 'Content-Type': 'application/json' } : {}),
      },
    }
  );
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error(
      data?.error?.message || data?.message || 'Request failed. Please try again.'
    );
  }
  return data as T;
}

/* ---------------------------------------------------------------- MCP tokens */

export async function listMcpTokens(userEmail: string): Promise<McpToken[]> {
  const data = await selfServiceFetch<{ tokens: RawMcpToken[] }>(
    userEmail,
    '/mcp/tokens'
  );
  return (data.tokens ?? []).map(normalizeMcpToken);
}

export async function createMcpToken(
  userEmail: string,
  name: string,
  scopes: McpScope[]
): Promise<{ token: McpToken; rawSecret: string }> {
  const data = await selfServiceFetch<{ token: string; token_meta: RawMcpToken }>(
    userEmail,
    '/mcp/tokens',
    { method: 'POST', body: JSON.stringify({ name, scopes }) }
  );
  return { token: normalizeMcpToken(data.token_meta), rawSecret: data.token };
}

export async function revokeMcpToken(userEmail: string, id: string): Promise<void> {
  await selfServiceFetch(userEmail, `/mcp/tokens/${encodeURIComponent(id)}`, {
    method: 'DELETE',
  });
}

/* ------------------------------------------------------------- app passwords */

export async function listAppPasswords(userEmail: string): Promise<AppPassword[]> {
  const data = await selfServiceFetch<{ app_passwords: RawAppPassword[] }>(
    userEmail,
    '/app-passwords'
  );
  return (data.app_passwords ?? []).map(normalizeAppPassword);
}

export async function createAppPassword(
  userEmail: string,
  label: string
): Promise<{ entry: AppPassword; rawPassword: string }> {
  const data = await selfServiceFetch<{ password: string; entry: RawAppPassword }>(
    userEmail,
    '/app-passwords',
    { method: 'POST', body: JSON.stringify({ label }) }
  );
  return { entry: normalizeAppPassword(data.entry), rawPassword: data.password };
}

export async function revokeAppPassword(userEmail: string, id: string): Promise<void> {
  await selfServiceFetch(userEmail, `/app-passwords/${encodeURIComponent(id)}`, {
    method: 'DELETE',
  });
}

/* ---------------------------------------------------------------- forwarding */

export async function getForwardingSettings(
  userEmail: string
): Promise<ForwardingSettings> {
  const data = await selfServiceFetch<{ forward_to: string | null; keep_copy: boolean }>(
    userEmail,
    '/forwarding'
  );
  return normalizeForwarding(data);
}

export async function saveForwardingSettings(
  userEmail: string,
  settings: ForwardingSettings
): Promise<ForwardingSettings> {
  const data = await selfServiceFetch<{ forward_to: string | null; keep_copy: boolean }>(
    userEmail,
    '/forwarding',
    {
      method: 'PUT',
      body: JSON.stringify({
        forward_to: settings.isEnabled ? settings.destination.trim() : null,
        keep_copy: settings.keepCopy,
      }),
    }
  );
  return normalizeForwarding(data);
}

/* ---------------------------------------------------- Apple .mobileconfig Profile */

export function generateMobileConfig(
  userEmail: string,
  displayName?: string,
  serverHost?: string
): string {
  const host = serverHost || (userEmail.includes('@') ? `mail.${userEmail.split('@')[1]}` : 'mail.hostaffin.com');
  const accountName = displayName?.trim() || userEmail;
  const org = 'AffinMail';
  const uuid1 = '3b865584-9a3b-4632-9cb5-9831' + Math.random().toString(16).substring(2, 10);
  const uuid2 = '7f914b10-6819-48fe-a521-4328' + Math.random().toString(16).substring(2, 10);

  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>PayloadDisplayName</key>
    <string>${org} - ${userEmail}</string>
    <key>PayloadIdentifier</key>
    <string>com.affinmail.profile.${userEmail.replace(/[^a-zA-Z0-9]/g, '.')}</string>
    <key>PayloadOrganization</key>
    <string>${org}</string>
    <key>PayloadRemovalDisallowed</key>
    <false/>
    <key>PayloadType</key>
    <string>Configuration</string>
    <key>PayloadUUID</key>
    <string>${uuid1}</string>
    <key>PayloadVersion</key>
    <integer>1</integer>
    <key>PayloadContent</key>
    <array>
        <dict>
            <key>PayloadType</key>
            <string>com.apple.mail.managed</string>
            <key>PayloadVersion</key>
            <integer>1</integer>
            <key>PayloadIdentifier</key>
            <string>com.affinmail.mail.${userEmail.replace(/[^a-zA-Z0-9]/g, '.')}</string>
            <key>PayloadUUID</key>
            <string>${uuid2}</string>
            <key>PayloadDisplayName</key>
            <string>${accountName}</string>
            <key>EmailAccountType</key>
            <string>EmailAccountTypeIMAP</string>
            <key>EmailAccountName</key>
            <string>${accountName}</string>
            <key>EmailAddress</key>
            <string>${userEmail}</string>
            <key>IncomingMailServerHostName</key>
            <string>${host}</string>
            <key>IncomingMailServerPortNumber</key>
            <integer>993</integer>
            <key>IncomingMailServerUseSSL</key>
            <true/>
            <key>IncomingMailServerUsername</key>
            <string>${userEmail}</string>
            <key>OutgoingMailServerHostName</key>
            <string>${host}</string>
            <key>OutgoingMailServerPortNumber</key>
            <integer>465</integer>
            <key>OutgoingMailServerUseSSL</key>
            <true/>
            <key>OutgoingMailServerUsername</key>
            <string>${userEmail}</string>
        </dict>
    </array>
</dict>
</plist>`;
}

export function downloadMobileConfigFile(filename: string, content: string): void {
  const blob = new Blob([content], { type: 'application/x-apple-aspen-config;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename.endsWith('.mobileconfig') ? filename : `${filename}.mobileconfig`;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

/* ------------------------------------------------------------- DNS Verification */

export function getDefaultDnsRecords(domain: string): DnsRecordItem[] {
  return [
    {
      type: 'MX',
      name: '@',
      value: `mail.${domain}`,
      priority: 10,
      purpose: 'Inbound mail routing (handles receiving emails)',
      status: 'pending',
    },
    {
      type: 'TXT',
      name: '@',
      value: 'v=spf1 mx include:_spf.hostaffin.com ~all',
      purpose: 'SPF authentication (prevents spoofing of your sender domain)',
      status: 'pending',
    },
    {
      type: 'TXT',
      name: `affinmail._domainkey.${domain}`,
      value:
        'v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA0X1z5p7...affinmail...AQAB',
      purpose: 'DKIM signature (cryptographically verifies message authenticity)',
      status: 'pending',
    },
    {
      type: 'TXT',
      name: `_dmarc.${domain}`,
      value: `v=DMARC1; p=quarantine; rua=mailto:dmarc@${domain}; adkim=r; aspf=r`,
      purpose: 'DMARC policy (specifies how receivers handle failed checks)',
      status: 'pending',
    },
  ];
}
