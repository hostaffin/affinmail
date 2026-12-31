import { describe, expect, it } from 'vitest';
import { folderQueryScope, LatestRequest } from './threadQuery';
import type { JmapMailbox } from './jmap';

const box = (id: string, role: string | null): JmapMailbox => ({
  id,
  name: id,
  role,
  parentId: null,
  totalEmails: 0,
  unreadEmails: 0,
});

const MAILBOXES = [box('INBOX', 'inbox'), box('Drafts', 'drafts'), box('Sent', 'sent')];

describe('LatestRequest', () => {
  it('only the newest refresh may apply its result', () => {
    const guard = new LatestRequest();
    const draftsRefresh = guard.begin();
    const starredRefresh = guard.begin();
    // The slow Drafts query resolving last must not overwrite Starred.
    expect(guard.isLatest(draftsRefresh)).toBe(false);
    expect(guard.isLatest(starredRefresh)).toBe(true);
  });
});

describe('folderQueryScope', () => {
  it('keyword folders search across mailboxes with their keyword', () => {
    expect(folderQueryScope(MAILBOXES, 'starred', null, false)).toEqual({
      keyword: '$flagged',
      missingMailbox: false,
    });
    expect(folderQueryScope(MAILBOXES, 'snoozed', null, false)).toEqual({
      keyword: '$snoozed',
      missingMailbox: false,
    });
  });

  it('spam with no junk mailbox is empty, never a search-everything fallback', () => {
    expect(folderQueryScope(MAILBOXES, 'spam', null, false)).toEqual({
      missingMailbox: true,
    });
    const withJunk = [...MAILBOXES, box('Junk', 'junk')];
    expect(folderQueryScope(withJunk, 'spam', null, false)).toEqual({
      mailboxId: 'Junk',
      missingMailbox: false,
    });
  });

  it('role folders query their own mailbox', () => {
    expect(folderQueryScope(MAILBOXES, 'drafts', null, false).mailboxId).toBe('Drafts');
    expect(folderQueryScope(MAILBOXES, 'sent', null, false).mailboxId).toBe('Sent');
  });

  it('text search spans all mailboxes', () => {
    const scope = folderQueryScope(MAILBOXES, 'drafts', null, true);
    expect(scope.mailboxId).toBeUndefined();
    expect(scope.missingMailbox).toBe(false);
  });

  it('custom folders query by name', () => {
    expect(folderQueryScope(MAILBOXES, 'inbox', 'Receipts', false).mailboxId).toBe('Receipts');
  });
});
