import React from 'react';
import {
  Star,
  Paperclip,
  Inbox,
  Tag,
  Users,
  Archive,
  Trash2,
  Mail,
  MailCheck,
  Clock,
  ChevronRight,
} from 'lucide-react';
import { EmailThread } from '../types';
import { GmailCheckbox } from './GmailCheckbox';
import { ContactHovercard } from './ContactHovercard';
import { SenderAvatar } from './SenderAvatar';

interface EmailThreadListProps {
  threads: EmailThread[];
  selectedThreadIds: Set<string>;
  cursorIndex: number;
  currentFolder?: string;
  activeTab?: 'primary' | 'promotions' | 'social';
  onTabChange?: (tab: 'primary' | 'promotions' | 'social') => void;
  onSelectThread: (thread: EmailThread) => void;
  onToggleSelectCheckbox: (threadId: string) => void;
  onToggleStar: (threadId: string) => void;
  onArchiveThread?: (threadId: string) => void;
  onDeleteThread?: (threadId: string) => void;
  onToggleReadThread?: (threadId: string) => void;
  onSnoozeThread?: (threadId: string) => void;
  onComposeTo?: (email: string) => void;
  comparePickMode?: boolean;
  comparePickedIds?: Set<string>;
  loading?: boolean;
  searchQuery?: string;
}

const TAB_BASE =
  'flex items-center justify-center gap-2 px-3 sm:px-5 h-12 text-sm border-b-2 -mb-px transition-colors flex-1 sm:flex-none sm:min-w-[160px]';
const TAB_IDLE = 'border-b-transparent text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] font-normal';
const TAB_ACTIVE = 'border-b-gmail-blue dark:border-b-gmail-dark-blue-text text-gmail-blue dark:text-gmail-dark-blue-text font-medium';
const ROW_ACTION =
  'h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-[var(--text)] dark:hover:text-[var(--text)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors';

export const EmailThreadList: React.FC<EmailThreadListProps> = ({
  threads,
  selectedThreadIds,
  cursorIndex,
  currentFolder = 'inbox',
  activeTab = 'primary',
  onTabChange,
  onSelectThread,
  onToggleSelectCheckbox,
  onToggleStar,
  onArchiveThread,
  onDeleteThread,
  onToggleReadThread,
  onSnoozeThread,
  onComposeTo,
  comparePickMode = false,
  comparePickedIds,
  loading = false,
  searchQuery = '',
}) => {
  const isInbox = currentFolder === 'inbox';

  if (threads.length === 0) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center p-12 text-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] bg-[var(--surface)] dark:bg-[var(--surface)]">
        <div className="w-16 h-16 rounded-full bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] flex items-center justify-center mb-4 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
          {currentFolder === 'promotions' ? (
            <Tag aria-hidden="true" className="w-8 h-8 stroke-[1.5]" />
          ) : currentFolder === 'social' ? (
            <Users aria-hidden="true" className="w-8 h-8 stroke-[1.5]" />
          ) : (
            <Inbox aria-hidden="true" className="w-8 h-8 stroke-[1.5]" />
          )}
        </div>
        <h3 className="font-medium text-base text-[var(--text)] dark:text-[var(--text)]">{loading ? 'Loading conversations…' : searchQuery ? `No results for “${searchQuery}”` : 'No conversations here'}</h3>
        <p className="text-sm text-[var(--text-secondary)] dark:text-[var(--text-muted)] mt-2 max-w-sm">
          {loading ? 'Searching the mail server, please wait.' : searchQuery ? 'Check the spelling, or try a different search.' : 'New messages for this folder appear here automatically.'}
        </p>
      </div>
    );
  }

  return (
    <div className="flex-1 overflow-y-auto bg-[var(--surface)] dark:bg-[var(--surface)] flex flex-col select-none">
      {/* Category tabs */}
      {isInbox && (
        <div className="flex items-center flex-wrap gap-0 border-b border-[var(--border)] dark:border-[var(--border)] px-2 select-none shrink-0 bg-[var(--surface)] dark:bg-[var(--surface)]">
          <button
            onClick={() => onTabChange?.('primary')}
            className={`${TAB_BASE} ${activeTab === 'primary' ? TAB_ACTIVE : TAB_IDLE}`}
          >
            <Inbox aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            <span>Primary</span>
          </button>

          <button
            onClick={() => onTabChange?.('promotions')}
            className={`${TAB_BASE} ${activeTab === 'promotions' ? TAB_ACTIVE : TAB_IDLE}`}
          >
            <Tag aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            <span>Promotions</span>
          </button>

          <button
            onClick={() => onTabChange?.('social')}
            className={`${TAB_BASE} ${activeTab === 'social' ? TAB_ACTIVE : TAB_IDLE}`}
          >
            <Users aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            <span>Social</span>
          </button>
        </div>
      )}

      {/* Rows */}
      <div className="divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)]">
        {threads.map((thread, index) => {
          const isSelected = selectedThreadIds.has(thread.id);
          const isPicked = comparePickedIds?.has(thread.id) ?? false;
          const isCursor = index === cursorIndex;
          const isUnread = thread.isUnread;

          return (
            <div
              key={thread.id}
              role="button"
              tabIndex={0}
              onClick={() => onSelectThread(thread)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault()
                  onSelectThread(thread)
                }
              }}
              className={`gmail-row group cursor-pointer text-xs transition-colors flex flex-wrap items-center px-3 sm:px-4 min-h-12 sm:min-h-10 py-2 relative border-l-2 ${
                isPicked
                  ? 'bg-[var(--accent-soft)]/60 dark:bg-[var(--accent)]/40 border-l-gmail-blue dark:border-l-gmail-dark-blue-text'
                  : isSelected
                  ? 'bg-[var(--accent-soft)]/60 dark:bg-[var(--accent)]/40 border-l-gmail-blue dark:border-l-gmail-dark-blue-text'
                  : isCursor
                  ? 'bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] border-l-transparent'
                  : isUnread
                  ? 'bg-[var(--surface)] dark:bg-[var(--surface)] font-medium border-l-transparent'
                  : 'bg-[var(--canvas)] dark:bg-[var(--canvas)] hover:bg-[var(--surface)] dark:hover:bg-[var(--surface)] border-l-transparent'
              }`}
            >
              <div
                className="flex items-center mr-2 shrink-0 p-1"
                role="button"
                tabIndex={0}
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleSelectCheckbox(thread.id);
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.stopPropagation();
                    e.preventDefault();
                    onToggleSelectCheckbox(thread.id);
                  }
                }}
              >
                <GmailCheckbox
                  checked={isSelected}
                  onChange={() => onToggleSelectCheckbox(thread.id)}
                  ariaLabel={`Select thread ${thread.subject}`}
                />
              </div>

              <button
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleStar(thread.id);
                }}
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center mr-0.5 md:mr-1 text-[var(--text-muted)] hover:text-[var(--warning-text)] dark:hover:text-[var(--warning)] rounded-full shrink-0 transition-colors"
                title="Star conversation" aria-label="Star conversation"
              >
                <Star
                  className={`w-4 h-4 stroke-[1.5] ${
                    thread.isStarred
                      ? 'fill-[var(--warning)] text-[var(--warning-text)] dark:fill-[var(--warning)] dark:text-[var(--warning)]'
                      : 'text-[var(--text-muted)]'
                  }`}
                />
              </button>

              <button
                onClick={(e) => e.stopPropagation()}
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center mr-1 md:mr-2 text-[var(--text-muted)] hover:text-[var(--warning-text)] dark:hover:text-[var(--warning)] rounded-md transition-colors shrink-0 hidden sm:flex"
                title="Mark as important" aria-label="Mark as important"
              >
                <ChevronRight aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              <SenderAvatar
                name={thread.senderName}
                email={thread.senderEmail}
                className="w-8 h-8 text-[11px] mr-2 sm:mr-3"
              />

              <div className="flex-1 min-w-0 sm:flex-none sm:w-36 md:w-48 sm:shrink-0 flex items-center gap-1.5 mr-3">
                <ContactHovercard
                  senderName={thread.senderName}
                  senderEmail={thread.senderEmail}
                  onComposeTo={onComposeTo}
                >
                  <span
                    className={`truncate text-xs hover:underline block max-w-[130px] md:max-w-[170px] ${
                      isUnread
                        ? 'font-medium text-[var(--text)] dark:text-[var(--text)]'
                        : 'font-normal text-[var(--text-secondary)] dark:text-[var(--text-secondary)]'
                    }`}
                  >
                    {thread.senderName}
                  </span>
                </ContactHovercard>
                {thread.messageCount > 1 && (
                  <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] font-mono tabular-nums shrink-0">
                    {thread.messageCount}
                  </span>
                )}
              </div>

              <div className="flex-1 min-w-0 flex items-center gap-2 mr-3 max-sm:order-5 max-sm:basis-full">
                {thread.labels
                  .filter((l) => l !== 'inbox' && l !== 'sent' && l !== 'drafts')
                  .slice(0, 2)
                  .map((lbl) => (
                      <span
                        key={lbl}
                        className="max-w-[8rem] truncate px-2 py-1 rounded bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] text-xs font-normal text-[var(--text-secondary)] dark:text-[var(--text-secondary)] shrink-0 border border-[var(--border)] dark:border-[var(--border)]"
                    >
                      {lbl}
                    </span>
                  ))}

                <span
                  className={`truncate text-xs ${
                    isUnread
                      ? 'font-medium text-[var(--text)] dark:text-[var(--text)]'
                      : 'font-normal text-[var(--text)] dark:text-[var(--text)]'
                  }`}
                >
                  {thread.subject}
                </span>

                <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)] truncate text-xs font-normal hidden sm:inline">
                  — {thread.snippet}
                </span>
              </div>

              {thread.hasAttachments && (
                <div
                  className="shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-muted)] mr-3 hidden sm:flex items-center gap-1 px-2 py-1 rounded bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] border border-[var(--border)] dark:border-[var(--border)]"
                  title="Attachment included"
                >
                  <Paperclip aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                  <span className="text-xs font-normal hidden lg:inline">Attachment</span>
                </div>
              )}

              <div className="relative flex items-center justify-end min-w-0 sm:min-w-[120px]">
                <span
                  className={`gmail-date font-sans text-xs tabular-nums text-right ${
                    isUnread
                      ? 'font-medium text-[var(--text)] dark:text-[var(--text)]'
                      : 'text-[var(--text-secondary)] dark:text-[var(--text-muted)]'
                  }`}
                >
                  {thread.latestReceivedAt}
                </span>

                <div className="gmail-hover-actions hidden group-hover:flex items-center gap-1 bg-[var(--surface)]/95 dark:bg-[var(--surface)]/95 px-1 rounded-full">
                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      onArchiveThread?.(thread.id);
                    }}
                    title="Archive" aria-label="Archive"
                    className={ROW_ACTION}
                  >
                    <Archive aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                  </button>

                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      onDeleteThread?.(thread.id);
                    }}
                    title="Delete" aria-label="Delete"
                    className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-red-600 dark:hover:text-red-400 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
                  >
                    <Trash2 className="w-4 h-4 stroke-[1.5]" />
                  </button>

                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      onToggleReadThread?.(thread.id);
                    }}
                    title={isUnread ? 'Mark as read' : 'Mark as unread'}
                    className={ROW_ACTION}
                  >
                    {isUnread ? (
                      <MailCheck aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                    ) : (
                      <Mail aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                    )}
                  </button>

                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      onSnoozeThread?.(thread.id);
                    }}
                    title="Snooze" aria-label="Snooze"
                    className={ROW_ACTION}
                  >
                    <Clock aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                  </button>
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
};
