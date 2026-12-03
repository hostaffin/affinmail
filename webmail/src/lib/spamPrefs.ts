// Per-mailbox spam preferences client.
// Mirrors server/src/spam_prefs.rs (PG mail_spam_prefs) and the GET/PUT
// /api/v1/client/mailboxes/{id}/spam-prefs handlers.

import { apiFetch } from './adminApi';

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

interface ClientMailboxRow {
  id: string;
  email: string;
}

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

/** Resolve the signed-in address to its mb_<id> client mailbox id. */
export async function resolveMailboxId(email: string): Promise<string> {
  const domain = email.includes('@') ? email.split('@')[1] : '';
  if (!domain) throw new Error('Not signed in');
  const res = await apiFetch<{ mailboxes?: ClientMailboxRow[] }>(
    `/client/domains/${encodeURIComponent(domain)}/mailboxes`
  );
  const match = (res.mailboxes ?? []).find(
    (m) => m.email?.toLowerCase() === email.toLowerCase()
  );
  if (!match) throw new Error('Mailbox not found');
  return match.id;
}

export function getSpamPrefs(mailboxId: string): Promise<SpamPrefs> {
  return apiFetch<SpamPrefs>(`/client/mailboxes/${encodeURIComponent(mailboxId)}/spam-prefs`);
}

export function saveSpamPrefs(mailboxId: string, prefs: SpamPrefsPayload): Promise<SpamPrefs> {
  return apiFetch<SpamPrefs>(`/client/mailboxes/${encodeURIComponent(mailboxId)}/spam-prefs`, {
    method: 'PUT',
    body: prefs,
  });
}
