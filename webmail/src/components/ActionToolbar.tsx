import React, { useState, useRef, useEffect } from 'react';
import {
  Archive,
  AlertOctagon,
  Trash2,
  Mail,
  MailCheck,
  Tag,
  FolderInput,
  RotateCw,
  ChevronLeft,
  ChevronRight,
  ChevronDown,
  ArrowLeft,
  Clock,
  MoreVertical,
  CheckSquare,
  Columns2,
  Inbox,
} from 'lucide-react';
import { GmailCheckbox } from './GmailCheckbox';

interface ActionToolbarProps {
  selectedCount: number;
  totalCount: number;
  allSelected: boolean;
  onToggleSelectAll: () => void;
  onSelectSpecific?: (type: 'all' | 'none' | 'read' | 'unread' | 'starred' | 'unstarred') => void;
  onArchive: () => void;
  onReportSpam: () => void;
  onDelete: () => void;
  onMarkRead: () => void;
  onMarkUnread?: () => void;
  onSnooze?: () => void;
  onRefresh: () => void;
  isDetailView?: boolean;
  onBackToList?: () => void;
  /** Shown when 2-3 conversations are checkbox-selected. */
  onCompare?: () => void;
  /** Trash view: permanently delete everything in the folder. */
  isEmptyTrash?: boolean;
  onEmptyTrash?: () => void;
  /** Spam/Trash view: move back to Inbox. */
  onRestore?: () => void;
  /** Paging: current 0-based offset, total matching, page size. */
  position?: number;
  total?: number;
  pageSize?: number;
  onPrevPage?: () => void;
  onNextPage?: () => void;
  /** Destination folders for the "Move to" menu (id + label). */
  moveTargets?: Array<{ id: string; name: string }>;
  onMoveTo?: (folderId: string) => void;
}

const ICON_BTN =
  'h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-[var(--text)] dark:hover:text-[var(--text)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors';
const MENU_ITEM =
  'w-full text-left px-4 py-2 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] transition-colors';

export const ActionToolbar: React.FC<ActionToolbarProps> = ({
  selectedCount,
  totalCount,
  allSelected,
  onToggleSelectAll,
  onSelectSpecific,
  onArchive,
  onReportSpam,
  onDelete,
  onMarkRead,
  onMarkUnread,
  onSnooze,
  onRefresh,
  isDetailView = false,
  onBackToList,
  onCompare,
  isEmptyTrash = false,
  onEmptyTrash,
  onRestore,
  position = 0,
  total = 0,
  pageSize = 50,
  onPrevPage,
  onNextPage,
  moveTargets = [],
  onMoveTo,
}) => {
  const [isSelectMenuOpen, setIsSelectMenuOpen] = useState(false);
  const [isMoreMenuOpen, setIsMoreMenuOpen] = useState(false);
  const [isMoveMenuOpen, setIsMoveMenuOpen] = useState(false);
  const selectMenuRef = useRef<HTMLDivElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);
  const moveMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (selectMenuRef.current && !selectMenuRef.current.contains(e.target as Node)) {
        setIsSelectMenuOpen(false);
      }
      if (moreMenuRef.current && !moreMenuRef.current.contains(e.target as Node)) {
        setIsMoreMenuOpen(false);
      }
      if (moveMenuRef.current && !moveMenuRef.current.contains(e.target as Node)) {
        setIsMoveMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  const handleSelectOption = (type: 'all' | 'none' | 'read' | 'unread' | 'starred' | 'unstarred') => {
    setIsSelectMenuOpen(false);
    if (onSelectSpecific) {
      onSelectSpecific(type);
    } else if (type === 'all') {
      onToggleSelectAll();
    } else if (type === 'none') {
      if (allSelected || selectedCount > 0) onToggleSelectAll();
    }
  };

  return (
    <div className="min-h-12 border-b border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface)] px-2 sm:px-4 py-1 flex items-center justify-between select-none shrink-0 gap-1 sm:gap-2 transition-colors">
      {/* Left controls */}
      <div className="flex items-center gap-1 min-w-0 flex-1 flex-wrap">
        {isDetailView ? (
          <button
            onClick={onBackToList}
            className="h-10 min-h-10 md:h-8 md:min-h-8 px-2 md:px-3 shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-md transition-colors flex items-center gap-1.5"
            title="Back to inbox (u or Esc)" aria-label="Back to inbox (u or Esc)"
          >
            <ArrowLeft aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
            <span className="text-xs font-medium hidden sm:inline text-[var(--text)] dark:text-[var(--text)]">Back</span>
            <kbd className="text-xs font-mono bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] px-2 py-1 rounded text-[var(--text-secondary)] dark:text-[var(--text-muted)] hidden md:inline">
              Esc
            </kbd>
          </button>
        ) : (
          <div className="relative flex items-center mr-0.5 sm:mr-1 shrink-0" ref={selectMenuRef}>
            <div className="flex items-center rounded-lg hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] p-1 transition-colors">
              <div
                role="button"
                tabIndex={0}
                aria-label="Select all conversations"
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center cursor-pointer [&>div]:pointer-events-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-gmail-blue"
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleSelectAll();
                }}
                onKeyDown={(e) => {
                  if (e.key === ' ' || e.key === 'Enter') {
                    e.preventDefault();
                    e.stopPropagation();
                    onToggleSelectAll();
                  }
                }}
              >
                <GmailCheckbox
                  checked={allSelected}
                  indeterminate={selectedCount > 0 && !allSelected}
                  onChange={onToggleSelectAll}
                  title="Select"
                  ariaLabel="Select all conversations"
                />
              </div>
              <button
                type="button"
                onClick={() => setIsSelectMenuOpen((prev) => !prev)}
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center ml-1 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-[var(--text)] dark:hover:text-[var(--text)] rounded"
                title="Select options" aria-label="Select options"
              >
                <ChevronDown aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
            </div>

            {isSelectMenuOpen && (
              <div className="absolute top-full left-0 mt-1 w-40 bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl shadow-gmail-modal am-pop border border-[var(--border)] dark:border-[var(--border)] py-2 z-40 text-xs font-normal text-[var(--text)] dark:text-[var(--text)]">
                <button onClick={() => handleSelectOption('all')} className={MENU_ITEM}>All</button>
                <button onClick={() => handleSelectOption('none')} className={MENU_ITEM}>None</button>
                <button onClick={() => handleSelectOption('read')} className={MENU_ITEM}>Read</button>
                <button onClick={() => handleSelectOption('unread')} className={MENU_ITEM}>Unread</button>
                <button onClick={() => handleSelectOption('starred')} className={MENU_ITEM}>Starred</button>
                <button onClick={() => handleSelectOption('unstarred')} className={MENU_ITEM}>Unstarred</button>
              </div>
            )}
          </div>
        )}

        {!isDetailView && selectedCount === 0 && (
          <button onClick={onRefresh} title="Refresh" aria-label="Refresh" className={ICON_BTN}>
            <RotateCw aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
        )}

        {!isDetailView && selectedCount === 0 && isEmptyTrash && onEmptyTrash && (
          <button
            onClick={onEmptyTrash}
            title="Empty Trash" aria-label="Empty Trash"
            className="h-10 min-h-10 md:h-8 md:min-h-8 px-3 shrink-0 flex items-center gap-1.5 rounded-md border border-[var(--text-secondary)] dark:border-[var(--text-muted)] text-xs font-medium text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-900/20 transition-colors"
          >
            <Trash2 className="w-4 h-4 stroke-[1.5]" />
            <span className="hidden sm:inline">Empty Trash</span>
          </button>
        )}

        {(selectedCount > 0 || isDetailView) && (
          <>
            {onRestore && (
              <button onClick={onRestore} title="Move to Inbox" aria-label="Move to Inbox" className={ICON_BTN}>
                <Inbox aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
            )}
            <button onClick={onArchive} title="Archive (e)" aria-label="Archive (e)" className={ICON_BTN}>
              <Archive aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>

            <button
              onClick={onReportSpam}
              title="Report spam (!)" aria-label="Report spam (!)"
              className={`${ICON_BTN} hover:text-red-600 dark:hover:text-red-400 hidden sm:inline-flex`}
            >
              <AlertOctagon aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>

            <button
              onClick={onDelete}
              title="Delete (#)" aria-label="Delete (#)"
              className={`${ICON_BTN} hover:text-red-600 dark:hover:text-red-400`}
            >
              <Trash2 className="w-4 h-4 stroke-[1.5]" />
            </button>

            <div className="h-4 w-px bg-[var(--surface-muted)] dark:bg-[var(--surface-muted)] mx-1"></div>

            <button onClick={onMarkRead} title="Mark as read" aria-label="Mark as read" className={ICON_BTN}>
              <MailCheck aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>

            {onMarkUnread && (
              <button onClick={onMarkUnread} title="Mark as unread" aria-label="Mark as unread" className={`${ICON_BTN} hidden sm:inline-flex`}>
                <Mail aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
            )}

            <button onClick={onSnooze} title="Snooze" aria-label="Snooze" className={`${ICON_BTN} hidden sm:inline-flex`}>
              <Clock aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>

            <button title="Add to tasks" aria-label="Add to tasks" className={`${ICON_BTN} hidden md:inline-flex`}>
              <CheckSquare aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>

            <div className="h-4 w-px bg-[var(--surface-muted)] dark:bg-[var(--surface-muted)] mx-1 hidden md:block"></div>

            <div className="relative hidden md:inline-flex" ref={moveMenuRef}>
              <button
                onClick={() => setIsMoveMenuOpen((prev) => !prev)}
                disabled={!onMoveTo || moveTargets.length === 0}
                title="Move to" aria-label="Move to"
                className={`${ICON_BTN} disabled:opacity-40`}
              >
                <FolderInput aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
              {isMoveMenuOpen && moveTargets.length > 0 && (
                <div className="absolute top-full left-0 mt-1 w-48 max-h-64 overflow-y-auto bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl shadow-gmail-modal am-pop border border-[var(--border)] dark:border-[var(--border)] py-1.5 z-40 text-xs">
                  {moveTargets.map((folder) => (
                    <button
                      key={folder.id}
                      onClick={() => {
                        setIsMoveMenuOpen(false);
                        onMoveTo?.(folder.id);
                      }}
                      className={MENU_ITEM}
                    >
                      {folder.name}
                    </button>
                  ))}
                </div>
              )}
            </div>

            <button title="Labels" aria-label="Labels" className={`${ICON_BTN} hidden md:inline-flex`} disabled>
              <Tag aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>
          </>
        )}

        <div className="relative" ref={moreMenuRef}>
          <button
            onClick={() => setIsMoreMenuOpen((prev) => !prev)}
            title="More" aria-label="More"
            className={ICON_BTN}
          >
            <MoreVertical aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
          {isMoreMenuOpen && (
            <div className="absolute top-full left-0 mt-1 w-56 bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl shadow-gmail-modal am-pop border border-[var(--border)] dark:border-[var(--border)] py-2 z-40 text-xs font-normal text-[var(--text)] dark:text-[var(--text)]">
              <button
                onClick={() => {
                  onMarkRead();
                  setIsMoreMenuOpen(false);
                }}
                className={MENU_ITEM}
              >
                Mark all as read
              </button>
              <button onClick={() => setIsMoreMenuOpen(false)} className={MENU_ITEM}>
                Filter messages like these
              </button>
              <button onClick={() => setIsMoreMenuOpen(false)} className={MENU_ITEM}>
                Mute conversation
              </button>
            </div>
          )}
        </div>

        {!isDetailView && selectedCount >= 2 && selectedCount <= 3 && onCompare && (
          <button
            onClick={onCompare}
            title="Open the selected emails side by side" aria-label="Open the selected emails side by side"
            className="h-10 min-h-10 md:h-8 md:min-h-8 px-3 ml-1 shrink-0 flex items-center gap-2 rounded-md border border-[var(--text-secondary)] dark:border-[var(--text-muted)] text-xs font-medium text-[var(--accent)] dark:text-[var(--accent)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] transition-colors"
          >
            <Columns2 className="w-4 h-4 stroke-[1.5]" />
            <span className="hidden sm:inline">Compare</span>
          </button>
        )}

        {selectedCount > 0 && (
          <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] font-normal ml-2 shrink-0 tabular-nums">
            {selectedCount} selected
          </span>
        )}
      </div>

      {/* Right: count and paging */}
      <div className="flex items-center gap-1 sm:gap-2 text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] shrink-0 font-normal select-none">
        <span className="text-xs tabular-nums hidden sm:inline">
          {total > 0
            ? `${position + 1}–${Math.min(position + pageSize, total)} of ${total}`
            : '0 of 0'}
        </span>
        <div className="flex items-center">
          <button
            onClick={onPrevPage}
            disabled={!onPrevPage || position <= 0}
            className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
            title="Newer" aria-label="Newer"
          >
            <ChevronLeft aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
          <button
            onClick={onNextPage}
            disabled={!onNextPage || position + pageSize >= total}
            className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
            title="Older" aria-label="Older"
          >
            <ChevronRight aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
        </div>
      </div>
    </div>
  );
};
