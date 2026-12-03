import { authHeaderValue } from './jmap';

export type ScheduledStatus = 'pending' | 'sent' | 'failed' | 'cancelled';

export interface ScheduledMessage {
  id: string;
  accountEmail: string;
  sender: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  body: string;
  htmlBody?: string | null;
  sendAt: string;
  status: ScheduledStatus;
  lastError?: string | null;
  sentAt?: string | null;
  createdAt: string;
}

export interface NewScheduledMessage {
  to: string[];
  cc?: string[];
  bcc?: string[];
  subject: string;
  body: string;
  htmlBody?: string;
  sendAt: string; // RFC 3339
}

async function call<T>(path: string, init: RequestInit = {}): Promise<T> {
  const res = await fetch(path, {
    ...init,
    headers: {
      Authorization: authHeaderValue(),
      Accept: 'application/json',
      ...(init.body ? { 'Content-Type': 'application/json' } : {}),
      ...(init.headers ?? {}),
    },
  });
  const payload = await res.json().catch(() => ({}));
  if (!res.ok) {
    const message = payload?.error?.message || `Scheduled request failed (${res.status})`;
    throw new Error(message);
  }
  return payload as T;
}

export async function listScheduled(): Promise<ScheduledMessage[]> {
  const data = await call<{ list: ScheduledMessage[] }>('/jmap/scheduled');
  return data.list ?? [];
}

export async function createScheduled(message: NewScheduledMessage): Promise<ScheduledMessage> {
  const data = await call<{ scheduled: ScheduledMessage }>('/jmap/scheduled', {
    method: 'POST',
    body: JSON.stringify(message),
  });
  return data.scheduled;
}

export async function updateScheduled(
  id: string,
  patch: Partial<Pick<NewScheduledMessage, 'sendAt' | 'to' | 'cc' | 'bcc' | 'subject' | 'body' | 'htmlBody'>>
): Promise<ScheduledMessage> {
  const data = await call<{ scheduled: ScheduledMessage }>(`/jmap/scheduled/${encodeURIComponent(id)}`, {
    method: 'PUT',
    body: JSON.stringify(patch),
  });
  return data.scheduled;
}

export async function cancelScheduled(id: string): Promise<void> {
  await call<{ cancelled: boolean }>(`/jmap/scheduled/${encodeURIComponent(id)}`, { method: 'DELETE' });
}
