import { afterAll, describe, expect, it, vi } from 'vitest';
import { buildFilter, keywords, moveTo, resolveEndpoint, sortEmailsNewestFirst } from './jmap';

describe('JMAP query/filter building', () => {
  it('omits filter when empty', () => {
    expect(buildFilter({})).toBeNull();
  });

  it('unwraps a single condition', () => {
    expect(buildFilter({ mailboxId: 'a' })).toEqual({ inMailbox: 'a' });
  });

  it('ANDs multiple conditions', () => {
    expect(buildFilter({ mailboxId: 'a', keyword: '$flagged', text: 'x' })).toEqual({
      operator: 'AND',
      conditions: [{ inMailbox: 'a' }, { hasKeyword: '$flagged' }, { text: 'x' }],
    });
  });

  it('builds a bare text search with no mailbox restriction', () => {
    // Global search must not pin inMailbox, or matches outside the current
    // folder (e.g. Sent + Inbox) are hidden.
    expect(buildFilter({ text: 'AffinMail test' })).toEqual({ text: 'AffinMail test' });
  });

  it('builds from/to/subject search conditions', () => {
    expect(buildFilter({ from: 'alice@x', to: 'bob@y', subject: 'invoice' })).toEqual({
      operator: 'AND',
      conditions: [{ from: 'alice@x' }, { to: 'bob@y' }, { subject: 'invoice' }],
    });
  });

  it('builds after/before date conditions', () => {
    expect(buildFilter({ after: '2026-01-01', before: '2026-02-01' })).toEqual({
      operator: 'AND',
      conditions: [{ after: '2026-01-01' }, { before: '2026-02-01' }],
    });
  });
});

describe('Email/set path patches', () => {
  it('patches keywords by path so other keywords survive', () => {
    expect(keywords({ $seen: true, $snoozed: false })).toEqual({
      'keywords/$seen': true,
      'keywords/$snoozed': null,
    });
  });

  it('moves without re-adding the target twice', () => {
    expect(moveTo('e', ['a', 'e'])).toEqual({ 'mailboxIds/e': true, 'mailboxIds/a': null });
  });

  it('removes all listed memberships when moving with no overlap', () => {
    expect(moveTo('b', ['a', 'c'])).toEqual({
      'mailboxIds/b': true,
      'mailboxIds/a': null,
      'mailboxIds/c': null,
    });
  });

  it('handles an empty source list', () => {
    expect(moveTo('inbox')).toEqual({ 'mailboxIds/inbox': true });
    expect(moveTo('inbox', [])).toEqual({ 'mailboxIds/inbox': true });
  });

  it('adds every keyword and maps false to a null removal', () => {
    expect(keywords({ $flagged: true, $seen: true, $snoozed: false })).toEqual({
      'keywords/$flagged': true,
      'keywords/$seen': true,
      'keywords/$snoozed': null,
    });
  });

  it('returns an empty patch for no keyword changes', () => {
    expect(keywords({})).toEqual({});
  });
});

describe('resolveEndpoint', () => {
  const origin = 'http://localhost:4173';
  vi.stubGlobal('window', { location: { origin } });
  afterAll(() => vi.unstubAllGlobals());

  it('falls back when the session URL is missing', () => {
    expect(resolveEndpoint(undefined, '/jmap/')).toBe('/jmap/');
  });

  it('keeps a same-origin URL absolute', () => {
    expect(resolveEndpoint(`${origin}/jmap/`, '/jmap/')).toBe(`${origin}/jmap/`);
  });

  it('reduces a cross-origin URL to its path so it routes through our proxy', () => {
    expect(resolveEndpoint('https://mail.example.com/jmap/?x=1', '/jmap/')).toBe('/jmap/?x=1');
  });

  it('falls back on an unparseable URL', () => {
    expect(resolveEndpoint('http://[::1', '/jmap/')).toBe('/jmap/');
  });
});


describe('sortEmailsNewestFirst', () => {
  it('orders inbox rows newest first', () => {
    const rows = [
      { id: 'old', receivedAt: '2027-01-01T08:00:00Z' },
      { id: 'new', receivedAt: '2027-01-02T08:00:00Z' },
      { id: 'mid', receivedAt: '2027-01-01T20:00:00Z' },
    ];
    expect(sortEmailsNewestFirst(rows).map((r) => r.id)).toEqual(['new', 'mid', 'old']);
  });
});
