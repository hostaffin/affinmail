import type { MailboxFolderId } from '../types';
import type { JmapMailbox } from './jmap';

/**
 * Guards async list refreshes against out-of-order completion.
 *
 * Folder/search refreshes are slow (mailbox counts + per-message fetches),
 * so an earlier Drafts query can resolve after a later Starred query and
 * overwrite the list with the previous folder's rows. Only the most recent
 * refresh may apply its result.
 */
export class LatestRequest {
  private sequence = 0;

  begin(): number {
    this.sequence += 1;
    return this.sequence;
  }

  isLatest(token: number): boolean {
    return token === this.sequence;
  }
}

const ROLE_FOR_FOLDER: Partial<Record<MailboxFolderId, string>> = {
  inbox: 'inbox',
  sent: 'sent',
  drafts: 'drafts',
  trash: 'trash',
  spam: 'junk',
  archive: 'archive',
};

export function keywordForFolder(folder: MailboxFolderId): string | undefined {
  switch (folder) {
    case 'starred':
      return '$flagged';
    case 'snoozed':
      return '$snoozed';
    case 'important':
      return '$important';
    case 'scheduled':
      return '$scheduled';
    default:
      return undefined;
  }
}

export interface FolderQueryScope {
  /** Mailbox to search, or undefined to search across all mailboxes. */
  mailboxId?: string;
  keyword?: string;
  /** True when the folder needs a role mailbox that does not exist: show empty. */
  missingMailbox: boolean;
}

/**
 * Decide what a folder/search view queries.
 *
 * Keyword folders (Starred/Snoozed/Important) and any text/advanced search
 * span all mailboxes, like Gmail. Role folders query their mailbox; if that
 * mailbox is missing the view is empty rather than silently falling back to
 * searching everything (which showed Drafts rows inside Spam).
 */
export function folderQueryScope(
  mailboxes: JmapMailbox[],
  folder: MailboxFolderId,
  customFolder: string | null,
  searching: boolean
): FolderQueryScope {
  if (customFolder) return { mailboxId: customFolder, missingMailbox: false };
  const keyword = keywordForFolder(folder);
  if (searching) return { keyword, missingMailbox: false };
  if (keyword) return { keyword, missingMailbox: false };
  const role = ROLE_FOR_FOLDER[folder];
  if (!role) return { missingMailbox: false };
  const mailbox = mailboxes.find((m) => m.role === role);
  return mailbox
    ? { mailboxId: mailbox.id, missingMailbox: false }
    : { missingMailbox: true };
}
