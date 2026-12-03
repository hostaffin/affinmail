import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createAndSubmit, discardDraft, saveDraft } from './jmap';

// A tiny fake JMAP server: records methodCalls and answers the subset the
// draft/sent client paths use. This pins the exact wire behaviour so a
// regression in the Drafts/Sent flow fails here without a live mailbox.

interface Recorded {
  url: string;
  body: any;
}

let recorded: Recorded[] = [];

const SESSION = {
  username: 'me@example.test',
  apiUrl: '/jmap/',
  uploadUrl: '/jmap/upload/{accountId}/',
  downloadUrl: '/jmap/download/{accountId}/{blobId}/{name}?type={type}',
  accounts: { 'me@example.test': { name: 'me', accountCapabilities: {} } },
  primaryAccounts: { 'urn:ietf:params:jmap:mail': 'me@example.test' },
  capabilities: {},
};

const MAILBOXES = {
  list: [
    { id: 'Drafts', name: 'Drafts', role: 'drafts', totalEmails: 1, unreadEmails: 0 },
    { id: 'Sent', name: 'Sent', role: 'sent', totalEmails: 0, unreadEmails: 0 },
    { id: 'INBOX', name: 'INBOX', role: 'inbox', totalEmails: 0, unreadEmails: 0 },
  ],
  notFound: [],
};

function methodResponse(name: string, args: any) {
  switch (name) {
    case 'Mailbox/get':
      return { list: MAILBOXES.list, notFound: [] };
    case 'Identity/get':
      return { list: [{ id: '1', email: SESSION.username, name: SESSION.username }], notFound: [] };
    case 'Email/set': {
      const created: Record<string, { id: string; threadId: string }> = {};
      if (args.create) {
        for (const key of Object.keys(args.create)) {
          created[key] = { id: 'Drafts:99', threadId: 'Drafts:99' };
        }
      }
      return {
        accountId: SESSION.username,
        created,
        notCreated: {},
        updated: {},
        notUpdated: {},
        destroyed: args.destroy ?? [],
        notDestroyed: {},
      };
    }
    case 'EmailSubmission/set': {
      const created: Record<string, any> = {};
      for (const key of Object.keys(args.create ?? {})) {
        created[key] = { id: key, emailId: args.create[key].emailId, threadId: args.create[key].emailId };
      }
      return { accountId: SESSION.username, created, notCreated: {}, updated: {}, notUpdated: {}, destroyed: [], notDestroyed: {} };
    }
    default:
      return {};
  }
}

function installFetch() {
  recorded = [];
  const fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
    if (String(url).includes('/jmap/session')) {
      return { ok: true, status: 200, json: async () => SESSION } as any;
    }
    if (String(url).includes('/jmap/upload')) {
      return { ok: true, status: 200, json: async () => ({ blobId: 'blob1', type: 'text/plain', size: 3 }) } as any;
    }
    const body = JSON.parse(String(init?.body ?? '{}'));
    recorded.push({ url: String(url), body });
    const methodResponses = (body.methodCalls ?? []).map((call: any[]) => [
      call[0],
      methodResponse(call[0], call[1] ?? {}),
      call[2],
    ]);
    return { ok: true, status: 200, json: async () => ({ methodResponses }) } as any;
  });
  vi.stubGlobal('fetch', fetchMock);
}

function emailsetCalls() {
  return recorded.filter((r) => r.body.methodCalls.some((c: any[]) => c[0] === 'Email/set'));
}

beforeEach(() => {
  vi.stubGlobal('window', { location: { origin: 'http://localhost' } });
  const auth = JSON.stringify({ email: SESSION.username, basic: 'x' });
  vi.stubGlobal('localStorage', { getItem: () => auth, removeItem: () => {}, setItem: () => {} });
  vi.stubGlobal('sessionStorage', { getItem: () => auth, removeItem: () => {}, setItem: () => {} });
  installFetch();
});

afterEach(() => vi.unstubAllGlobals());

describe('drafts + sent client flow', () => {
  it('saveDraft creates in Drafts with $draft', async () => {
    const id = await saveDraft({ to: ['you@example.test'], subject: 's', body: 'b' });
    expect(id).toBe('Drafts:99');
    const calls = emailsetCalls();
    expect(calls).toHaveLength(1);
    const args = calls[0].body.methodCalls.find((c: any[]) => c[0] === 'Email/set')[1];
    const draft = args.create.draft;
    expect(draft.mailboxIds).toEqual({ Drafts: true });
    expect(draft.keywords.$draft).toBe(true);
  });

  it('saveDraft on an existing draft destroys it first (no orphan)', async () => {
    await saveDraft({ to: ['you@example.test'], subject: 's', body: 'b' }, 'Drafts:7');
    const calls = emailsetCalls();
    expect(calls).toHaveLength(2);
    // First Email/set is the destroy, second is the create.
    const first = calls[0].body.methodCalls[0][1];
    const second = calls[1].body.methodCalls[0][1];
    expect(first.destroy).toEqual(['Drafts:7']);
    expect(second.create).toBeTruthy();
  });

  it('createAndSubmit submits and moves the draft to Sent', async () => {
    const id = await createAndSubmit({ to: ['you@example.test'], subject: 'hi', body: 'b' });
    expect(id).toBe('Drafts:99');
    const submission = recorded.find((r) =>
      r.body.methodCalls.some((c: any[]) => c[0] === 'EmailSubmission/set')
    );
    expect(submission).toBeTruthy();
    const submitArgs = submission!.body.methodCalls.find((c: any[]) => c[0] === 'EmailSubmission/set')[1];
    const patch = submitArgs.onSuccessUpdateEmail['#submit'];
    expect(patch['mailboxIds/Sent']).toBe(true);
    expect(patch['mailboxIds/Drafts']).toBeNull();
    expect(patch['keywords/$draft']).toBeNull();
  });

  it('discardDraft destroys by id', async () => {
    await discardDraft('Drafts:5');
    const args = recorded[0].body.methodCalls[0][1];
    expect(args.destroy).toEqual(['Drafts:5']);
  });
});
