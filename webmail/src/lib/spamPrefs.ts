// Per-mailbox spam preferences client.
// Mirrors server/src/spam_prefs.rs (PG mail_spam_prefs) and the GET/PUT
// /api/v1/client/mailboxes/{id}/spam-prefs handlers.

import { getAuth } from './jmap';

export interface SpamPrefs {
  email?: string;
  enabled: boolean;
  reject_threshold: number | null;
  header_threshold: number | null;
  greylist_threshold: number | null;
  whitelist: string[];
  blacklist: string[];
}

export type SpamPrefsPayload = Omit<SpamPrefs, 'email'>;

/** Split a textarea into entries; commas and newlines both separate. */
export function parseAddressList(text: string): string[] {
  return text
    .split(/[\n,]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

export function formatAddressList(list: string[]): string {
  return list.join('\n');
}

/** Mirror of spam_prefs::validate — returns an error message or null. */
export function validateSpamPrefs(prefs: SpamPrefsPayload): string | null {
  const thresholds: [string, number | null][] = [
    ['Reject threshold', prefs.reject_threshold],
    ['Header threshold', prefs.header_threshold],
    ['Greylist threshold', prefs.greylist_threshold],
  ];
  for (const [name, value] of thresholds) {
    if (value !== null && (!Number.isFinite(value) || value < 0 || value > 1000)) {
      return `${name} must be between 0 and 1000`;
    }
  }
  const lists: [string, string[]][] = [
    ['Whitelist', prefs.whitelist],
    ['Blacklist', prefs.blacklist],
  ];
  for (const [name, list] of lists) {
    if (list.length > 100) return `${name} is limited to 100 entries`;
    for (const entry of list) {
      if (!entry || entry.length > 254) return `Invalid ${name.toLowerCase()} entry: ${entry || '(empty)'}`;
      if (/[\u0000-\u001f\u007f"\\]/.test(entry)) return `Invalid ${name.toLowerCase()} entry: ${entry}`;
    }
  }
  return null;
}

/** The signed-in mailbox email is the id; the handler verifies the
 *  caller's own Basic/SSO credentials are scoped to that mailbox. */
export async function resolveMailboxId(email: string): Promise<string> {
  if (!email.includes('@')) throw new Error('Not signed in');
  return email;
}

async function spamFetch<T>(mailboxId: string, init?: RequestInit): Promise<T> {
  const auth = getAuth();
  const res = await fetch(`/api/v1/client/mailboxes/${encodeURIComponent(mailboxId)}/spam-prefs`, {
    ...init,
    headers: {
      ...(auth ? { Authorization: `Basic ${auth.basic}` } : {}),
      ...(init?.body ? { 'Content-Type': 'application/json' } : {}),
    },
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data?.message || data?.error?.message || 'Spam settings request failed');
  return data as T;
}

export function getSpamPrefs(mailboxId: string): Promise<SpamPrefs> {
  return spamFetch<SpamPrefs>(mailboxId);
}

export function saveSpamPrefs(mailboxId: string, prefs: SpamPrefsPayload): Promise<SpamPrefs> {
  return spamFetch<SpamPrefs>(mailboxId, { method: 'PUT', body: JSON.stringify(prefs) });
}
