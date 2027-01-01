import React, { useEffect, useRef, useState } from 'react';
import {
  Inbox,
  Star,
  Send,
  FileText,
  Archive,
  AlertOctagon,
  Trash2,
  Plus,
  Pencil,
  Mail,
  Clock,
  ChevronDown,
  Bookmark,
  Calendar,
  CalendarDays,
  Users,
  Upload,
  X,
  Folder,
  MoreHorizontal,
} from 'lucide-react';
import { MailboxFolderId, PlanQuota } from '../types';
import type { JmapMailbox } from '../lib/jmap';

interface NavigationSidebarProps {
  activeView?: string;
  currentFolder: MailboxFolderId;
  onSelectFolder: (folder: MailboxFolderId) => void;
  selectedLabel: string | null;
  onSelectLabel: (label: string | null) => void;
  onOpenCompose: () => void;
  unreadCount: number;
  draftCount?: number;
  sentCount?: number;
  quota: PlanQuota | null;
  footerText?: string | null;
  isCollapsed?: boolean;
  isOpenMobile?: boolean;
  onCloseMobile?: () => void;
  onOpenCalendar?: () => void;
  onOpenContacts?: () => void;
  onOpenImport?: () => void;
  /** Real custom folders from the server (role === null). */
  customFolders?: JmapMailbox[];
  /** Folder currently open by name (custom folder selection). */
  currentCustomFolder?: string | null;
  onSelectCustomFolder?: (name: string) => void;
  onCreateFolder?: (name: string) => void;
  onRenameFolder?: (id: string, name: string) => void;
  onDeleteFolder?: (id: string, role?: string | null) => void;
}

const ACTIVE_ROW = 'bg-[var(--accent-soft)] font-medium text-[var(--text)]';
const IDLE_ROW = 'text-[var(--text-secondary)] hover:bg-[var(--surface-muted)] hover:text-[var(--text)] font-normal';

export const NavigationSidebar: React.FC<NavigationSidebarProps> = ({
  activeView = 'mail',
  currentFolder,
  onSelectFolder,
  selectedLabel,
  onSelectLabel,
  onOpenCompose,
  unreadCount,
  draftCount,
  sentCount,
  quota,
  footerText,
  isCollapsed = false,
  isOpenMobile = false,
  onCloseMobile,
  onOpenCalendar,
  onOpenContacts,
  onOpenImport,
  customFolders = [],
  currentCustomFolder = null,
  onSelectCustomFolder,
  onCreateFolder,
  onRenameFolder,
  onDeleteFolder,
}) => {
  const [isMoreExpanded, setIsMoreExpanded] = useState(false);
  const [folderMenu, setFolderMenu] = useState<string | null>(null);
  const [newFolderName, setNewFolderName] = useState('');
  const [showNewFolder, setShowNewFolder] = useState(false);

  // Mobile drawer a11y: Escape closes, focus returns to opener on close.
  const dialogRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!isOpenMobile) return;
    const opener = document.activeElement as HTMLElement | null;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onCloseMobile?.();
    };
    document.addEventListener('keydown', onKey);
    const prevOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    const first = dialogRef.current?.querySelector<HTMLElement>(
      'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
    );
    first?.focus();
    return () => {
      document.removeEventListener('keydown', onKey);
      document.body.style.overflow = prevOverflow;
      if (opener && document.contains(opener)) opener.focus();
    };
  }, [isOpenMobile, onCloseMobile]);

  const primaryFolders = [
    { id: 'inbox' as MailboxFolderId, name: 'Inbox', icon: Inbox, count: unreadCount },
    { id: 'starred' as MailboxFolderId, name: 'Starred', icon: Star },
    { id: 'snoozed' as MailboxFolderId, name: 'Snoozed', icon: Clock },
    { id: 'sent' as MailboxFolderId, name: 'Sent', icon: Send, count: sentCount },
    { id: 'drafts' as MailboxFolderId, name: 'Drafts', icon: FileText, count: draftCount },
  ];

  const moreFolders = [
    { id: 'important' as MailboxFolderId, name: 'Important', icon: Bookmark },
    { id: 'scheduled' as MailboxFolderId, name: 'Scheduled', icon: Calendar },
    { id: 'archive' as MailboxFolderId, name: 'All mail', icon: Mail },
    { id: 'spam' as MailboxFolderId, name: 'Spam', icon: AlertOctagon },
    { id: 'trash' as MailboxFolderId, name: 'Trash', icon: Trash2 },
  ];

  const renderFolderButton = (folder: { id: MailboxFolderId; name: string; icon: React.ComponentType<{ className?: string }>; count?: number }, isMini = false) => {
    const Icon = folder.icon;
    const isActive = activeView === 'mail' && !currentCustomFolder && currentFolder === folder.id && selectedLabel === null;

    if (isMini) {
      return (
        <button
          key={folder.id}
          onClick={() => {
            onSelectFolder(folder.id);
            onSelectLabel(null);
          }}
          className={`w-12 h-10 rounded-lg mx-auto flex items-center justify-center relative transition-colors group ${
            isActive
              ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-[var(--accent)] dark:text-[var(--accent)]'
              : IDLE_ROW
          }`}
          title={`${folder.name}${folder.count ? ` (${folder.count})` : ''}`}
        >
          <Icon aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
          {folder.count !== undefined && folder.count > 0 && (
            <span className="absolute top-1 right-2 w-1.5 h-1.5 rounded-full bg-gmail-blue dark:bg-gmail-dark-blue-text"></span>
          )}
        </button>
      );
    }

    return (
      <button
        key={folder.id}
        onClick={() => {
          onSelectFolder(folder.id);
          onSelectLabel(null);
          if (isOpenMobile) onCloseMobile?.();
        }}
        className={`w-full flex items-center justify-between px-3 min-h-10 rounded-lg text-sm transition-colors ${
          isActive ? ACTIVE_ROW : IDLE_ROW
        }`}
      >
        <div className="flex items-center gap-2.5">
          <Icon aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
          <span className="truncate">{folder.name}</span>
        </div>
        {folder.count !== undefined && folder.count > 0 && (
          <span className="text-xs tabular-nums font-medium">
            {folder.count}
          </span>
        )}
      </button>
    );
  };

  const renderContent = (isMini = false) => (
    <div className="flex flex-col justify-between h-full min-h-0 py-2">
      <div className="flex flex-col min-h-0 overflow-y-auto">
        {/* Mobile header */}
        {isOpenMobile && (
          <div className="flex items-center justify-between pb-3 px-4 mb-2 border-b border-gmail-border dark:border-gmail-dark-border">
            <div className="flex items-center gap-2">
              <Mail aria-hidden="true" className="w-5 h-5 stroke-[1.5] text-[var(--text-secondary)] dark:text-[var(--text-secondary)]" />
              <span className="font-medium text-sm text-[var(--text)] dark:text-[var(--text)]">Mailbox</span>
            </div>
            <button
              onClick={onCloseMobile}
              className="btn btn-ghost btn-circle btn-sm h-10 w-10 min-h-10 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]"
              title="Close"
              aria-label="Close navigation"
            >
              <X aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>
          </div>
        )}

        {/* Compose */}
        <div className={`mb-2 ${isMini ? 'px-2 flex justify-center' : 'px-4'}`}>
          {isMini ? (
            <button
              onClick={onOpenCompose}
              className="w-10 h-10 rounded-lg bg-[var(--primary)] text-[var(--primary-text)] hover:bg-[var(--primary-hover)] flex items-center justify-center transition-colors cursor-pointer"
              title="Compose"
              aria-label="Compose"
            >
              <Pencil aria-hidden="true" className="w-6 h-6 stroke-[1.5]" />
            </button>
          ) : (
            <button
              onClick={() => {
                onOpenCompose();
                if (isOpenMobile) onCloseMobile?.();
              }}
              className="h-10 px-4 rounded-lg bg-[var(--primary)] text-[var(--primary-text)] hover:bg-[var(--primary-hover)] flex items-center justify-between gap-3 transition-colors cursor-pointer"
            >
              <div className="flex items-center gap-3">
                <Pencil aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                <span className="font-medium text-sm">Compose</span>
              </div>
              <kbd className="kbd kbd-xs h-5 min-h-5 bg-black/10 dark:bg-[var(--surface)]/10 text-[var(--accent)] dark:text-gmail-dark-blue-text font-mono text-xs border-none px-2">
                c
              </kbd>
            </button>
          )}
        </div>

        {/* Folders */}
        <nav className="flex flex-col gap-1 px-3">
          {primaryFolders.map((f) => renderFolderButton(f, isMini))}

          {!isMini && (
            <>
              <div className="am-collapse" data-open={isMoreExpanded} aria-hidden={!isMoreExpanded}>
                <div className="flex flex-col gap-1">
                  {moreFolders.map((f) => renderFolderButton(f, false))}
                </div>
              </div>

              <button
                onClick={() => setIsMoreExpanded(!isMoreExpanded)}
                className={`w-full flex items-center gap-2.5 px-3 min-h-10 rounded-lg text-sm transition-colors ${IDLE_ROW}`}
              >
                <ChevronDown aria-hidden="true" className={`w-5 h-5 stroke-[1.5] transition-transform duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] ${isMoreExpanded ? 'rotate-180' : ''}`} />
                <span>{isMoreExpanded ? 'Less' : 'More'}</span>
              </button>
            </>
          )}
        </nav>

        {/* Workspace apps */}
        <div className={`mt-2 pt-2 border-t border-gmail-border dark:border-gmail-dark-border ${isMini ? 'pr-0' : 'pr-3'}`}>
          {[
            { name: 'Calendar', view: 'calendar', icon: CalendarDays, action: onOpenCalendar },
            { name: 'Contacts', view: 'contacts', icon: Users, action: onOpenContacts },
            { name: 'Import', view: 'import', icon: Upload, action: onOpenImport },
          ].map((app) => {
            const isAppActive = activeView === app.view;
            const Icon = app.icon;
            if (isMini) {
              return (
                <button
                  key={app.name}
                  onClick={() => {
                    app.action?.();
                    if (isOpenMobile) onCloseMobile?.();
                  }}
                  className={`w-12 h-10 rounded-lg mx-auto flex items-center justify-center ${isAppActive ? ACTIVE_ROW : IDLE_ROW} transition-colors`}
                  title={app.name}
                >
                  <Icon aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                </button>
              );
            }
            return (
              <button
                key={app.name}
                onClick={() => {
                  app.action?.();
                  if (isOpenMobile) onCloseMobile?.();
                }}
                className={`w-full flex items-center gap-2.5 px-3 min-h-10 rounded-lg text-sm transition-colors ${isAppActive ? ACTIVE_ROW : IDLE_ROW}`}
              >
                <Icon aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                <span className="truncate">{app.name}</span>
              </button>
            );
          })}
        </div>

        {/* Folders (server-backed custom IMAP mailboxes) */}
        {!isMini && (
          <div className="mt-2 pt-3 pb-4 pr-3 border-t border-gmail-border dark:border-gmail-dark-border">
            <div className="pl-6 pr-4 pb-2 flex items-center justify-between text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              <span>Folders</span>
              <button
                onClick={() => setShowNewFolder((v) => !v)}
                className="p-1 rounded-md hover:bg-black/5 dark:hover:bg-[var(--surface)]/10"
                title="Create new folder"
                aria-label="Create new folder"
              >
                <Plus aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
            </div>

            {showNewFolder && onCreateFolder && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (newFolderName.trim()) {
                    onCreateFolder(newFolderName);
                    setNewFolderName('');
                    setShowNewFolder(false);
                  }
                }}
                className="px-4 pb-2 flex items-center gap-1"
              >
                <input
                  autoFocus
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  placeholder="Folder name"
                  aria-label="Folder name"
                  className="flex-1 h-8 px-2 rounded-md border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-xs text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
                />
                <button
                  type="submit"
                  className="h-8 px-2 rounded-md bg-[var(--primary)] text-[var(--primary-text)] text-xs font-medium"
                >
                  Add
                </button>
              </form>
            )}

            <div className="flex flex-col gap-1">
              {customFolders.length === 0 && !showNewFolder && (
                <span className="block pl-6 pr-4 text-xs leading-5 text-[var(--text-muted)]">No folders yet</span>
              )}
              {customFolders.map((folder) => {
                const isActive = activeView === 'mail' && currentCustomFolder === folder.name;
                const menuOpen = folderMenu === folder.id;
                return (
                  <div key={folder.id} className="relative group">
                    <button
                      onClick={() => {
                        onSelectCustomFolder?.(folder.name);
                        if (isOpenMobile) onCloseMobile?.();
                      }}
                      className={`w-full flex items-center justify-between px-3 min-h-10 rounded-lg text-sm transition-colors ${
                        isActive ? ACTIVE_ROW : IDLE_ROW
                      }`}
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        <Folder aria-hidden="true" className="w-4 h-4 stroke-[1.5] shrink-0" />
                        <span className="truncate">{folder.name}</span>
                      </div>
                      {folder.unreadEmails > 0 && (
                        <span className="text-xs tabular-nums font-medium">{folder.unreadEmails}</span>
                      )}
                    </button>
                    {(onRenameFolder || onDeleteFolder) && (
                      <div className="absolute right-1 top-1/2 -translate-y-1/2 flex items-center opacity-0 group-hover:opacity-100 focus-within:opacity-100">
                        <button
                          onClick={() => setFolderMenu(menuOpen ? null : folder.id)}
                          className="p-1 rounded-md hover:bg-black/10 dark:hover:bg-[var(--surface)]/10"
                          title="Folder actions"
                          aria-label="Folder actions"
                        >
                          <MoreHorizontal aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                        </button>
                        {menuOpen && (
                          <div className="absolute right-0 top-full mt-1 w-36 bg-[var(--surface)] dark:bg-[var(--surface)] rounded-lg shadow-gmail-modal border border-[var(--border)] dark:border-[var(--border)] py-1 z-40 text-xs">
                            {onRenameFolder && (
                              <button
                                onClick={() => {
                                  const next = window.prompt('Rename folder', folder.name);
                                  setFolderMenu(null);
                                  if (next && next.trim()) onRenameFolder(folder.id, next);
                                }}
                                className="w-full text-left px-3 py-1.5 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)]"
                              >
                                Rename
                              </button>
                            )}
                            {onDeleteFolder && (
                              <button
                                onClick={() => {
                                  setFolderMenu(null);
                                  onDeleteFolder(folder.id, folder.role);
                                }}
                                className="w-full text-left px-3 py-1.5 text-red-600 dark:text-red-400 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)]"
                              >
                                Delete
                              </button>
                            )}
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>

      {!isMini && footerText && (
        <div className="shrink-0 px-6 py-3 border-t border-gmail-border dark:border-gmail-dark-border text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] break-words">
          {footerText}
        </div>
      )}

      {/* Storage */}
      {!isMini && quota && (
        <div className="shrink-0 px-6 py-3 space-y-2 border-t border-gmail-border dark:border-gmail-dark-border">
          <div className="flex items-center justify-between text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
            <span>{quota.usedFormatted} of {quota.limitFormatted} used</span>
            <span className="font-mono tabular-nums">{quota.percent.toFixed(0)}%</span>
          </div>
          <progress
            className="progress progress-primary w-full h-1.5 bg-[var(--surface-muted)] dark:bg-[var(--surface-muted)]"
            value={quota.percent}
            max="100"
          ></progress>
          <div className="flex justify-between items-center text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] pt-1">
            <span className="truncate font-mono">Max attach: {quota.maxAttachmentSizeMb} MB</span>
            <span className="text-gmail-blue dark:text-gmail-dark-blue-text hover:underline cursor-pointer">Manage</span>
          </div>
        </div>
      )}
    </div>
  );

  return (
    <>
      <aside
        className={`hidden md:flex flex-col justify-between bg-gmail-canvas dark:bg-gmail-dark-canvas select-none shrink-0 h-full overflow-hidden transition-[width] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] ${
          isCollapsed ? 'w-[72px]' : 'w-64'
        }`}
      >
        {renderContent(isCollapsed)}
      </aside>

      <div
        ref={dialogRef}
        data-open={isOpenMobile}
        aria-hidden={!isOpenMobile}
        className={`am-drawer-wrap fixed inset-0 z-50 md:hidden flex h-dvh ${isOpenMobile ? '' : 'pointer-events-none'}`}
        role="dialog"
        aria-modal="true"
        aria-label="Mobile navigation"
      >
        <div
          className="am-drawer-backdrop absolute inset-0 bg-black/40"
          role="button"
          aria-label="Close mobile navigation"
          tabIndex={isOpenMobile ? 0 : -1}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault()
              onCloseMobile?.()
            }
          }}
          onClick={onCloseMobile}
        />
        <aside className="am-drawer-panel relative w-[min(320px,85vw)] bg-gmail-canvas dark:bg-gmail-dark-canvas h-full max-h-dvh shadow-gmail-modal z-10 flex flex-col justify-between overflow-y-auto overscroll-contain">
          {renderContent(false)}
        </aside>
      </div>
    </>
  );
};
