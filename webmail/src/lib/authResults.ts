import type { AuthMethodStatus, EmailAuthResults } from '../types';

export type AuthTone = 'pass' | 'fail' | 'none';

export interface AuthRow {
  key: 'spf' | 'dkim' | 'dmarc';
  label: string;
  value: string;
  tone: AuthTone;
  detail?: string;
}

const LABELS: Record<AuthRow['key'], string> = { spf: 'SPF', dkim: 'DKIM', dmarc: 'DMARC' };

function toneFor(result: string | undefined): AuthTone {
  const r = (result ?? '').toLowerCase();
  if (r === 'pass') return 'pass';
  if (r === '' || r === 'none') return 'none';
  return 'fail';
}

/**
 * Build the three display rows for a message's real Authentication-Results.
 * A missing method is an honest "not available" (none) — never a fake pass.
 */
export function authRows(auth: EmailAuthResults | null | undefined): AuthRow[] {
  const keys: AuthRow['key'][] = ['spf', 'dkim', 'dmarc'];
  return keys.map((key) => {
    const method: AuthMethodStatus | undefined = auth?.[key];
    const parts: string[] = [];
    if (method?.domain) parts.push(method.domain);
    if (key === 'dkim' && typeof method?.keyBits === 'number' && method.keyBits > 0) {
      parts.push(`${method.keyBits}-bit`);
    }
    return {
      key,
      label: LABELS[key],
      value: method?.result ? method.result.toUpperCase() : 'N/A',
      tone: toneFor(method?.result),
      detail: parts.length > 0 ? parts.join(' · ') : undefined,
    };
  });
}
