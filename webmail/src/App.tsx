import React, { useState, useEffect, useRef, useMemo, useCallback, lazy, Suspense } from 'react';
import { formatBytes } from './lib/format';
import { Columns2, X } from 'lucide-react';
import { HeaderBar } from './components/HeaderBar';
import { NavigationSidebar } from './components/NavigationSidebar';
import { ActionToolbar } from './components/ActionToolbar';
import { EmailThreadList } from './components/EmailThreadList';
import { ConversationView } from './components/ConversationView';
import type { ComposePayload } from './components/DockedComposeModal';
import { ToastAlert, ToastMessage } from './components/ToastAlert';
import { ConfirmDialog } from './components/ConfirmDialog';
import { SplashScreen } from './components/SplashScreen';
import { Login } from './components/Login';
import { useKeyboardShortcuts } from './hooks/useKeyboardShortcuts';
import { navigate, parsePath, useRoute } from './lib/router';
import { EmailMessage, EmailThread, MailboxFolderId, PlanQuota, UserProfile } from './types';
import { subscribeStateChanges } from './lib/collab';
import { Branding, DEFAULT_BRANDING, applyBrandingToDocument, fetchBranding } from './lib/branding';
import {
  createAndSubmit,
  createMailbox,
  deleteMailbox,
  destroyEmail,
  discardDraft,
  fetchBlobFile,
  getAuth,
  getEmails,
  getQuota,
  getThreadEmails,
  getSession,
  JmapEmail,
  JmapError,
  JmapMailbox,
  keywords,
  listMailboxes,
  login,
  logout,
  moveTo,
  queryEmailsPage,
  renameMailbox,
  saveDraft,
  setEmail,
} from './lib/jmap';
import {
  cancelScheduled,
  createScheduled,
  listScheduled,
  ScheduledMessage,
  updateScheduled,
} from './lib/scheduled';
import { formatScheduleLabel, toRfc3339 } from './lib/scheduleTime';
import { apiErrorMessage } from './lib/adminApi';
import { folderQueryScope, LatestRequest } from './lib/threadQuery';

// Code-split surfaces: the Server Admin panel (with ClientPanel), the
// composer (TipTap editor) and the secondary views are not part of the
// first webmail paint, so they load as separate chunks on first open.
const AdminPanel = lazy(() =>
  import('./components/AdminPanel').then((m) => ({ default: m.AdminPanel }))
);
const DockedComposeModal = lazy(() =>
  import('./components/DockedComposeModal').then((m) => ({ default: m.DockedComposeModal }))
);
const CalendarView = lazy(() =>
  import('./components/CalendarView').then((m) => ({ default: m.CalendarView }))
);
const ContactsView = lazy(() =>
  import('./components/ContactsView').then((m) => ({ default: m.ContactsView }))
);
const SettingsView = lazy(() =>
  import('./components/SettingsView').then((m) => ({ default: m.SettingsView }))
);
const ImportView = lazy(() =>
  import('./components/ImportView').then((m) => ({ default: m.ImportView }))
);
const ScheduledView = lazy(() =>
  import('./components/ScheduledView').then((m) => ({ default: m.ScheduledView }))
);

const ViewFallback: React.FC = () => (
  <div className="flex-1 flex items-center justify-center p-6 text-sm text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
    Loading…
  </div>
);

/** Stalwart has no inbox category tabbing; everything lives in Primary. */
const CATEGORY: EmailThread['category'] = 'primary';

/** Map server mailbox ids to their role folder (for labels on a thread). */
function folderIdMap(list: JmapMailbox[]): Record<string, MailboxFolderId> {
  const roleToFolder: Record<string, MailboxFolderId> = {
    inbox: 'inbox',
    sent: 'sent',
    drafts: 'drafts',
    trash: 'trash',
    junk: 'spam',
    archive: 'archive',
  };
  const byId: Record<string, MailboxFolderId> = {};
  for (const mb of list) {
    const folder = mb.role ? roleToFolder[mb.role] : undefined;
    if (folder) byId[mb.id] = folder;
  }
  return byId;
}

type AppView = 'mail' | 'calendar' | 'contacts' | 'settings' | 'import';


function formatWhen(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  const now = new Date();
  const sameDay = date.toDateString() === now.toDateString();
  if (sameDay) return date.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  if (date.getFullYear() === now.getFullYear()) {
    return date.toLocaleDateString([], { month: 'short', day: 'numeric' });
  }
  return date.toLocaleDateString([], { year: 'numeric', month: 'short', day: 'numeric' });
}

function toThread(email: JmapEmail, folderByMailboxId: Record<string, MailboxFolderId>): EmailThread {
  const from = email.from?.[0];
  const labels = Object.keys(email.mailboxIds ?? {})
    .map((id) => folderByMailboxId[id])
    .filter((l): l is MailboxFolderId => Boolean(l));
  if (email.keywords?.['$flagged']) labels.push('starred');
  if (email.keywords?.['$snoozed']) labels.push('snoozed');
  if (email.keywords?.['$draft']) labels.push('drafts');

  return {
    id: email.id,
    emailId: email.id,
    threadId: email.threadId,
    subject: email.subject || '(no subject)',
    snippet: email.preview || '',
    senderName: from?.name || from?.email || 'Unknown sender',
    senderEmail: from?.email || '',
    messageCount: 1,
    hasAttachments: email.hasAttachment,
    isStarred: Boolean(email.keywords?.['$flagged']),
    isUnread: !email.keywords?.['$seen'],
    isDraft: Boolean(email.keywords?.['$draft']),
    latestReceivedAt: formatWhen(email.receivedAt),
    receivedAtIso: email.receivedAt,
    mailboxIds: email.mailboxIds,
    labels,
    category: CATEGORY,
  };
}

function toMessage(email: JmapEmail): EmailMessage {
  const htmlPart = email.htmlBody?.[0];
  const textPart = email.textBody?.[0];
  const from = email.from?.[0];
  return {
    id: email.id,
    threadId: email.threadId,
    senderName: from?.name || from?.email || 'Unknown sender',
    senderEmail: from?.email || '',
    recipientTo: (email.to ?? []).map((a) => a.email),
    recipientCc: (email.cc ?? []).map((a) => a.email),
    subject: email.subject || '',
    snippet: email.preview || '',
    bodyHtml: htmlPart ? email.bodyValues?.[htmlPart.partId]?.value : undefined,
    bodyText: textPart ? email.bodyValues?.[textPart.partId]?.value : email.preview,
    receivedAt: email.receivedAt,
    isRead: Boolean(email.keywords?.['$seen']),
    isStarred: Boolean(email.keywords?.['$flagged']),
    attachments: (email.attachments ?? []).map((att) => ({
      id: att.blobId,
      blobId: att.blobId,
      name: att.name || 'attachment',
      size: att.size,
      type: att.type,
    })),
    labels: Object.keys(email.mailboxIds ?? {}),
    authResults: email.authResults ?? undefined,
  };
}

export const App: React.FC = () => {
  // Surface separation: the admin panel exists ONLY on the :2087 port.
  // The webmail (:443) never switches into admin or domain-panel views —
  // the three tiers are separate surfaces, reached by their own ports.
  const [isAdminMode] = useState<boolean>(() => {
    if (typeof window !== 'undefined') {
      return window.location.port === '2087';
    }
    return false;
  });

  // Real URL routing: the address bar is the source of truth for the view.
  const route = useRoute();

  // Theme state
  const [theme, setTheme] = useState<'light' | 'dark'>(() => {
    // Cookie first: cookies ignore the port, so the theme follows the
    // user across webmail, Server Admin and Workspace Admin.
    const cookie = document.cookie.match(/(?:^|; )affinmail_theme=(light|dark)/);
    return (
      (cookie?.[1] as 'light' | 'dark') ||
      (localStorage.getItem('affinmail_theme') as 'light' | 'dark') ||
      'light'
    );
  });

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', theme);
    if (theme === 'dark') {
      document.documentElement.classList.add('dark');
    } else {
      document.documentElement.classList.remove('dark');
    }
    localStorage.setItem('affinmail_theme', theme);
    document.cookie = `affinmail_theme=${theme}; path=/; max-age=31536000; SameSite=Lax`;
  }, [theme]);

  const toggleTheme = () => {
    setTheme((prev) => (prev === 'light' ? 'dark' : 'light'));
  };

  // Auth state
  const [authEmail, setAuthEmail] = useState<string | null>(() => getAuth()?.email ?? null);
  const [branding, setBranding] = useState<Branding>(DEFAULT_BRANDING);

  // Organization branding (Workspace Admin): after login, this domain's
  // logo/name/favicon/footer replace the AffinMail defaults.
  useEffect(() => {
    if (!authEmail) {
      setBranding(DEFAULT_BRANDING);
      applyBrandingToDocument(DEFAULT_BRANDING);
      return;
    }
    let cancelled = false;
    fetchBranding()
      .then((b) => {
        if (cancelled) return;
        setBranding(b);
        applyBrandingToDocument(b);
      })
      .catch(() => { /* defaults stay */ });
    return () => { cancelled = true; };
  }, [authEmail]);

  // One-time admin SSO link (/sso#token=...): exchange the token for the
  // mailbox credential via the admin API, sign in, then reload into the
  // mailbox. The token is single-use and short-lived.
  const [ssoPhase, setSsoPhase] = useState<'idle' | 'working' | 'error'>(() =>
    typeof window !== 'undefined' && window.location.pathname === '/sso' ? 'working' : 'idle'
  );
  const [ssoError, setSsoError] = useState('');
  useEffect(() => {
    if (ssoPhase !== 'working') return;
    let cancelled = false;
    (async () => {
      try {
        const token =
          new URLSearchParams(window.location.hash.replace(/^#/, '')).get('token')
            ??
            new URLSearchParams(window.location.search).get('token')
            ?? '';
        if (!token) throw new Error('Missing SSO token');
        const res = await fetch('/api/v1/auth/sso-exchange', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ token }),
        });
        const payload = await res.json().catch(() => null);
        if (!res.ok || payload?.status === 'error') {
          throw new Error(apiErrorMessage(payload, res.status));
        }
        // F7: the exchange never returns the mailbox password. It returns a
        // scoped, short-lived session token that JMAP accepts as passwordless
        // auth (the server resolves the vault password server-side), so sign in
        // with the session token as the Basic-auth password.
        const data = payload.data as { email: string };
        const sessionToken = payload.session_token as string | undefined;
        if (!data?.email || !sessionToken) {
          throw new Error('This SSO link is valid, but the session token was missing. Please sign in normally.');
        }
        await login(data.email, sessionToken);
        try {
          sessionStorage.setItem('affinmail_sso_admin', data.email);
        } catch {
          // banner is cosmetic; the sign-in itself already succeeded
        }
        if (!cancelled) window.location.replace('/');
      } catch (e) {
        if (!cancelled) {
          setSsoError(e instanceof Error ? e.message : 'SSO sign-in failed');
          setSsoPhase('error');
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [ssoPhase]);

  // Session & server data
  const [mailboxes, setMailboxes] = useState<JmapMailbox[]>([]);
  const [quota, setQuota] = useState<PlanQuota | null>(null);
  const [user, setUser] = useState<UserProfile | null>(null);
  const [isAppLoading, setIsAppLoading] = useState(true);

  // Confirmation dialog for destructive actions
  const [confirmRequest, setConfirmRequest] = useState<{
    message: string;
    actionText?: string;
    run: () => Promise<void>;
  } | null>(null);

  // Navigation & Filtering
  const [currentFolder, setCurrentFolder] = useState<MailboxFolderId>(() => {
    const r = parsePath(window.location.pathname);
    return r.kind === 'mail' ? r.folder : 'inbox';
  });
  const [currentCustomFolder, setCurrentCustomFolder] = useState<string | null>(() => {
    const r = parsePath(window.location.pathname);
    return r.kind === 'mail' ? r.customFolder ?? null : null;
  });
  const [view, setView] = useState<AppView>(() => {
    const r = parsePath(window.location.pathname);
    if (r.kind === 'calendar') return 'calendar';
    if (r.kind === 'contacts') return 'contacts';
    if (r.kind === 'settings') return 'settings';
    if (r.kind === 'import') return 'import';
    return 'mail';
  });
  const [selectedLabel, setSelectedLabel] = useState<string | null>(null);
  const [activeCategoryTab, setActiveCategoryTab] = useState<'primary' | 'promotions' | 'social'>('primary');
  const [searchQuery, setSearchQuery] = useState('');
  const [debouncedSearch, setDebouncedSearch] = useState('');
  const [searchFrom, setSearchFrom] = useState('');
  const [searchTo, setSearchTo] = useState('');
  const [searchSubject, setSearchSubject] = useState('');
  const [searchAfter, setSearchAfter] = useState('');
  const [searchBefore, setSearchBefore] = useState('');
  const searchInputRef = useRef<HTMLInputElement>(null);

  // Paging
  const PAGE_SIZE = 50;
  const [pagePosition, setPagePosition] = useState(0);
  const [totalThreads, setTotalThreads] = useState(0);
  const [isRefreshing, setIsRefreshing] = useState(false);

  // Sidebar Collapse state
  const [isSidebarCollapsed, setIsSidebarCollapsed] = useState(false);
  const [isMobileNavOpen, setIsMobileNavOpen] = useState(false);

  // Threads State
  const [threads, setThreads] = useState<EmailThread[]>([]);
  const [selectedThreadIds, setSelectedThreadIds] = useState<Set<string>>(new Set());
  const [activeThread, setActiveThread] = useState<EmailThread | null>(null);
  const [compareThreads, setCompareThreads] = useState<EmailThread[]>([]);
  const [comparePicking, setComparePicking] = useState(false);
  const [cursorIndex, setCursorIndex] = useState(0);

  // Apply the URL route to the visible view (initial load, deep-link,
  // Back/Forward and in-app navigation all funnel through here).
  useEffect(() => {
    if (isAdminMode || ssoPhase !== 'idle') return;
    if (route.kind === 'notfound') {
      navigate({ kind: 'mail', folder: 'inbox' }, { replace: true });
      return;
    }
    if (route.kind === 'mail') {
      setView('mail');
      setSelectedLabel(null);
      setCurrentFolder(route.folder);
      setCurrentCustomFolder(route.customFolder ?? null);
    } else if (route.kind === 'calendar') {
      setView('calendar');
    } else if (route.kind === 'contacts') {
      setView('contacts');
    } else if (route.kind === 'settings') {
      setView('settings');
    } else if (route.kind === 'import') {
      setView('import');
    }
  }, [route, isAdminMode, ssoPhase]);

  const routeMessageId = route.kind === 'mail' ? route.messageId : undefined;

  // Leaving a message route returns to the folder list.
  useEffect(() => {
    if (!routeMessageId) setActiveThread(null);
  }, [routeMessageId]);

  // Return to the current folder URL (used when a conversation is closed or removed).
  const goToFolder = useCallback(() => {
    navigate({ kind: 'mail', folder: currentFolder, customFolder: currentCustomFolder ?? undefined });
  }, [currentFolder, currentCustomFolder]);

  // Compose Modal State
  const [isComposeOpen, setIsComposeOpen] = useState(false);
  const [composeInitialTo, setComposeInitialTo] = useState<string | undefined>(undefined);
  const [composeInitialCc, setComposeInitialCc] = useState<string | undefined>(undefined);
  const [composeInitialSubject, setComposeInitialSubject] = useState<string | undefined>(undefined);
  const [composeInitialBody, setComposeInitialBody] = useState<string | undefined>(undefined);
  const [composeInitialHtml, setComposeInitialHtml] = useState<string | undefined>(undefined);
  const [composeInitialAttachments, setComposeInitialAttachments] = useState<File[] | undefined>(undefined);
  const [composeDraftId, setComposeDraftId] = useState<string | undefined>(undefined);
  const isComposeOpenRef = useRef(false);

  // Scheduled send view state
  const [scheduledMessages, setScheduledMessages] = useState<ScheduledMessage[]>([]);
  const [scheduledLoading, setScheduledLoading] = useState(false);

  // Toast Alerts State
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const addToast = useCallback((message: string, type: 'error' | 'success' | 'info' = 'info') => {
    const id = Math.random().toString(36).substring(2, 9);
    setToasts((prev) => [...prev, { id, message, type }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 4500);
  }, []);

  const removeToast = (id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  };

  useEffect(() => {
    const timer = setTimeout(() => setDebouncedSearch(searchQuery.trim()), 300);
    return () => clearTimeout(timer);
  }, [searchQuery]);

  const roleId = useCallback(
    (role: string) => mailboxes.find((m) => m.role === role)?.id,
    [mailboxes]
  );

  const mailboxesRef = useRef<JmapMailbox[]>([]);
  const mailboxesInFlightRef = useRef<Promise<JmapMailbox[]> | null>(null);
  const loadMailboxes = useCallback(async () => {
    // Dedupe concurrent callers (initial load + first refresh fire
    // together): they share one Mailbox/get instead of paying it twice.
    // The in-flight promise clears on settle, so later refreshes are fresh.
    if (!mailboxesInFlightRef.current) {
      mailboxesInFlightRef.current = listMailboxes()
        .then((list) => {
          mailboxesRef.current = list;
          setMailboxes(list);
          return list;
        })
        .finally(() => {
          mailboxesInFlightRef.current = null;
        });
    }
    return mailboxesInFlightRef.current;
  }, []);

  // Initial session load
  useEffect(() => {
    if (!authEmail) {
      setIsAppLoading(false);
      return;
    }
    let cancelled = false;
    (async () => {
      setIsAppLoading(true);
      try {
        const session = await getSession();
        if (cancelled) return;
        const email = session.username || authEmail;
        setUser({
          email,
          displayName: email.split('@')[0],
          domain: email.split('@')[1] ?? '',
        });
        // Quota is a sidebar nicety: fetch it in the background so the
        // splash never waits on it.
        void getQuota()
          .then((q) => {
            if (cancelled || !q) return;
            setQuota({
              usedBytes: q.usedBytes,
              limitBytes: q.limitBytes,
              usedFormatted: formatBytes(q.usedBytes),
              limitFormatted: formatBytes(q.limitBytes),
              percent: q.limitBytes > 0 ? Math.min(100, (q.usedBytes / q.limitBytes) * 100) : 0,
              maxAttachmentSizeMb: 25,
              outboundRoute: 'direct',
              assignedIp: undefined,
              isDedicatedIp: false,
            });
          })
          .catch(() => null);
        await loadMailboxes();
      } catch (err) {
        if (!cancelled) {
          addToast(err instanceof Error ? err.message : 'Could not load mailbox', 'error');
          // Only a genuine auth failure ends the session; transient load
          // errors must not eject a signed-in user back to the login screen.
          if (err instanceof JmapError && err.status === 401) {
            logout();
            setAuthEmail(null);
          }
        }
      } finally {
        if (!cancelled) setIsAppLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [authEmail, addToast, loadMailboxes]);

  // Refreshes are slow and overlap (folder switches, search debounce, SSE).
  // Only the latest one may apply, or a stale Drafts result lands in Starred.
  const refreshGuardRef = useRef(new LatestRequest());

  const refreshThreads = useCallback(async () => {
    if (!authEmail) return;
    const token = refreshGuardRef.current.begin();
    setIsRefreshing(true);
    try {
      // Mailbox counts and the email query are both slow IMAP round trips;
      // run them concurrently (scope from the cached list) instead of
      // serially, or search/folder views sit empty for many seconds.
      const cached = mailboxesRef.current;
      const listPromise = loadMailboxes().catch(() => cached);
      const list = cached.length > 0 ? cached : await listPromise;
      const byId = folderIdMap(list);
      const searching = Boolean(
        debouncedSearch || searchFrom.trim() || searchTo.trim() ||
        searchSubject.trim() || searchAfter.trim() || searchBefore.trim()
      );
      const scope = folderQueryScope(list, currentFolder, currentCustomFolder, searching);
      if (scope.missingMailbox) {
        if (refreshGuardRef.current.isLatest(token)) {
          setThreads([]);
          setTotalThreads(0);
          setSelectedThreadIds(new Set());
        }
        return;
      }
      const page = await queryEmailsPage({
        text: debouncedSearch || undefined,
        from: searchFrom.trim() || undefined,
        to: searchTo.trim() || undefined,
        subject: searchSubject.trim() || undefined,
        after: searchAfter.trim() || undefined,
        before: searchBefore.trim() || undefined,
        mailboxId: scope.mailboxId,
        keyword: scope.keyword,
        limit: PAGE_SIZE,
        position: pagePosition,
      });
      const fresh = await listPromise;
      if (!refreshGuardRef.current.isLatest(token)) return;
      setThreads(page.emails.map((e) => toThread(e, folderIdMap(fresh))));
      setTotalThreads(page.total);
      setSelectedThreadIds(new Set());
    } catch (err) {
      if (!refreshGuardRef.current.isLatest(token)) return;
      // Never leave the previous folder's rows under this folder's name.
      setThreads([]);
      setTotalThreads(0);
      addToast(err instanceof Error ? err.message : 'Sync failed', 'error');
    } finally {
      if (refreshGuardRef.current.isLatest(token)) setIsRefreshing(false);
    }
  }, [authEmail, currentFolder, currentCustomFolder, debouncedSearch, searchFrom, searchTo, searchSubject, searchAfter, searchBefore, pagePosition, loadMailboxes, addToast]);

  const refreshScheduled = useCallback(async () => {
    if (!authEmail) return;
    setScheduledLoading(true);
    try {
      setScheduledMessages(await listScheduled());
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Could not load scheduled messages', 'error');
    } finally {
      setScheduledLoading(false);
    }
  }, [authEmail, addToast]);

  useEffect(() => {
    if (!authEmail) return;
    setActiveThread(null);
    setCompareThreads([]);
    setComparePicking(false);
    setCursorIndex(0);
    setPagePosition(0);
    // Drop the previous folder/search rows immediately; the refresh refills.
    setThreads([]);
    setTotalThreads(0);
    setSelectedThreadIds(new Set());
  }, [authEmail, currentFolder, currentCustomFolder, debouncedSearch, searchFrom, searchTo, searchSubject, searchAfter, searchBefore]);

  useEffect(() => {
    if (!authEmail) return;
    if (currentFolder === 'scheduled') {
      void refreshScheduled();
      return;
    }
    refreshThreads();
  }, [authEmail, currentFolder, currentCustomFolder, debouncedSearch, searchFrom, searchTo, searchSubject, searchAfter, searchBefore, pagePosition, refreshThreads, refreshScheduled]);

  // Live updates: JMAP SSE replaces polling. Mail changes refresh the list; calendar and
  // contact changes are pulled by their own views.
  const refreshRef = useRef(refreshThreads);
  refreshRef.current = refreshThreads;
  useEffect(() => {
    if (!authEmail) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const unsubscribe = subscribeStateChanges((types) => {
      if (!types.some((t) => t === 'Email' || t === 'Mailbox' || t === 'Thread')) return;
      clearTimeout(timer);
      timer = setTimeout(() => void refreshRef.current(), 400);
    });
    // Safety net if the stream is blocked: refresh when the tab regains focus.
    const onFocus = () => void refreshRef.current();
    window.addEventListener('focus', onFocus);
    return () => {
      clearTimeout(timer);
      unsubscribe();
      window.removeEventListener('focus', onFocus);
    };
  }, [authEmail]);

  const filteredThreads = useMemo(() => {
    // Stalwart has no Gmail labels or category tabs; the label list is a client-side text filter
    // and the Primary/Promotions/Social tabs all show the same server results.
    // ponytail: text matching only — swap for keyword filters if the server grows labels.
    if (!selectedLabel) return threads;
    const q = selectedLabel.toLowerCase();
    return threads.filter(
      (th) =>
        th.subject.toLowerCase().includes(q) ||
        th.snippet.toLowerCase().includes(q) ||
        th.senderName.toLowerCase().includes(q) ||
        th.senderEmail.toLowerCase().includes(q)
    );
  }, [threads, selectedLabel]);

  const unreadCount = useMemo(
    () => mailboxes.find((m) => m.role === 'inbox')?.unreadEmails ?? 0,
    [mailboxes]
  );

  const applyLocal = (ids: string[], patch: (t: EmailThread) => EmailThread) => {
    setThreads((prev) => prev.map((t) => (ids.includes(t.id) ? patch(t) : t)));
    setActiveThread((prev) => (prev && ids.includes(prev.id) ? patch(prev) : prev));
  };

  const patchServer = async (ids: string[], patch: Parameters<typeof setEmail>[1], local: (t: EmailThread) => EmailThread, message: string) => {
    applyLocal(ids, local);
    try {
      await Promise.all(ids.map((id) => setEmail(id, patch)));
      addToast(message, 'info');
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Action failed', 'error');
      refreshThreads();
    }
  };

  const moveThread = (id: string, target: string) => {
    const thread = threads.find((t) => t.id === id) ?? (activeThread?.id === id ? activeThread : undefined);
    const from = Object.keys(thread?.mailboxIds ?? {});
    return setEmail(id, moveTo(target, from));
  };

  const targetIds = (): string[] => {
    const ids = activeThread ? [activeThread.id] : Array.from(selectedThreadIds);
    if (ids.length === 0 && filteredThreads[cursorIndex]) ids.push(filteredThreads[cursorIndex].id);
    return ids;
  };

  // Actions
  const handleToggleStar = (threadId: string) => {
    const thread = threads.find((t) => t.id === threadId) ?? (activeThread?.id === threadId ? activeThread : undefined);
    if (!thread) return;
    patchServer(
      [threadId],
      keywords({ $flagged: !thread.isStarred }),
      (t) => ({ ...t, isStarred: !thread.isStarred }),
      thread.isStarred ? 'Removed star' : 'Starred'
    );
  };

  const handleToggleSelectCheckbox = (threadId: string) => {
    setSelectedThreadIds((prev) => {
      const next = new Set(prev);
      if (next.has(threadId)) next.delete(threadId);
      else next.add(threadId);
      return next;
    });
  };

  const handleToggleSelectAll = () => {
    if (selectedThreadIds.size === filteredThreads.length) {
      setSelectedThreadIds(new Set());
    } else {
      setSelectedThreadIds(new Set(filteredThreads.map((t) => t.id)));
    }
  };

  const handleSelectSpecific = (type: 'all' | 'none' | 'read' | 'unread' | 'starred' | 'unstarred') => {
    if (type === 'all') {
      setSelectedThreadIds(new Set(filteredThreads.map((t) => t.id)));
    } else if (type === 'none') {
      setSelectedThreadIds(new Set());
    } else if (type === 'read') {
      setSelectedThreadIds(new Set(filteredThreads.filter((t) => !t.isUnread).map((t) => t.id)));
    } else if (type === 'unread') {
      setSelectedThreadIds(new Set(filteredThreads.filter((t) => t.isUnread).map((t) => t.id)));
    } else if (type === 'starred') {
      setSelectedThreadIds(new Set(filteredThreads.filter((t) => t.isStarred).map((t) => t.id)));
    } else if (type === 'unstarred') {
      setSelectedThreadIds(new Set(filteredThreads.filter((t) => !t.isStarred).map((t) => t.id)));
    }
  };

  // Optimistic row removal must also drop the total, or pagination/badge
  // stay stale until the next folder switch.
  const removeThreadsOptimistic = (ids: string[]) => {
    setThreads((prev) => prev.filter((t) => !ids.includes(t.id)));
    setTotalThreads((prev) => Math.max(0, prev - ids.length));
  };

  const handleArchive = () => {
    const ids = targetIds();
    if (ids.length === 0) return;
    removeThreadsOptimistic(ids);
    setSelectedThreadIds(new Set());
    setActiveThread(null);
    goToFolder();
    const target = roleId('archive');
    if (!target) {
      addToast('No Archive mailbox available', 'error');
      return;
    }
    Promise.all(ids.map((id) => moveThread(id, target)))
      .then(() => { addToast(`${ids.length} conversation${ids.length === 1 ? '' : 's'} archived`, 'info'); refreshThreads(); })
      .catch((err) => {
        addToast(err instanceof Error ? err.message : 'Archive failed', 'error');
        refreshThreads();
      });
  };

  const handleDelete = () => {
    const ids = targetIds();
    if (ids.length === 0) return;
    removeThreadsOptimistic(ids);
    setSelectedThreadIds(new Set());
    setActiveThread(null);
    goToFolder();
    // In Trash, Delete means "delete forever"; elsewhere it moves to Trash.
    if (currentFolder === 'trash') {
      Promise.all(ids.map((id) => destroyEmail(id)))
        .then(() => { addToast(`${ids.length} deleted permanently`, 'info'); refreshThreads(); })
        .catch((err) => {
          addToast(err instanceof Error ? err.message : 'Delete failed', 'error');
          refreshThreads();
        });
      return;
    }
    const target = roleId('trash');
    if (!target) {
      addToast('No Trash mailbox available', 'error');
      return;
    }
    Promise.all(ids.map((id) => moveThread(id, target)))
      .then(() => { addToast(`${ids.length} conversation${ids.length === 1 ? '' : 's'} moved to trash`, 'info'); refreshThreads(); })
      .catch((err) => {
        addToast(err instanceof Error ? err.message : 'Delete failed', 'error');
        refreshThreads();
      });
  };

  const handleMarkRead = () => {
    const ids = targetIds();
    if (ids.length === 0) return;
    patchServer(ids, keywords({ $seen: true }), (t) => ({ ...t, isUnread: false }), 'Marked as read');
    setSelectedThreadIds(new Set());
  };

  const handleMarkUnread = () => {
    const ids = targetIds();
    if (ids.length === 0) return;
    patchServer(ids, keywords({ $seen: false }), (t) => ({ ...t, isUnread: true }), 'Marked as unread');
    setSelectedThreadIds(new Set());
    setActiveThread(null);
    goToFolder();
  };

  /** Move the target conversations into a mailbox role (Spam, Inbox, ...). */
  const handleMoveToRole = (role: string, doneMessage: string) => {
    const ids = targetIds();
    if (ids.length === 0) return;
    const target = roleId(role);
    if (!target) {
      addToast(`No ${role} mailbox available`, 'error');
      return;
    }
    removeThreadsOptimistic(ids);
    setSelectedThreadIds(new Set());
    setActiveThread(null);
    goToFolder();
    Promise.all(ids.map((id) => moveThread(id, target)))
      .then(() => { addToast(doneMessage, 'info'); refreshThreads(); })
      .catch((err) => {
        addToast(err instanceof Error ? err.message : 'Move failed', 'error');
        refreshThreads();
      });
  };

  const handleReportSpam = () => handleMoveToRole('junk', 'Moved to Spam');
  const handleNotSpam = () => handleMoveToRole('inbox', 'Moved to Inbox');

  const handleArchiveSingle = (threadId: string) => {
    const target = roleId('archive');
    if (!target) {
      addToast('No Archive mailbox available', 'error');
      return;
    }
    setThreads((prev) => prev.filter((t) => t.id !== threadId));
    moveThread(threadId, target)
      .then(() => addToast('Conversation archived', 'info'))
      .catch(() => {
        addToast('Archive failed', 'error');
        refreshThreads();
      });
  };

  const handleDeleteSingle = (threadId: string) => {
    removeThreadsOptimistic([threadId]);
    if (currentFolder === 'trash') {
      destroyEmail(threadId)
        .then(() => { addToast('Deleted permanently', 'info'); refreshThreads(); })
        .catch(() => {
          addToast('Delete failed', 'error');
          refreshThreads();
        });
      return;
    }
    const target = roleId('trash');
    if (!target) {
      addToast('No Trash mailbox available', 'error');
      return;
    }
    moveThread(threadId, target)
      .then(() => { addToast('Conversation moved to trash', 'info'); refreshThreads(); })
      .catch(() => {
        addToast('Delete failed', 'error');
        refreshThreads();
      });
  };

  /** Restore a conversation to the Inbox (used in Spam and Trash views). */
  const handleRestoreSingle = (threadId: string) => {
    const target = roleId('inbox');
    if (!target) {
      addToast('No Inbox mailbox available', 'error');
      return;
    }
    setThreads((prev) => prev.filter((t) => t.id !== threadId));
    moveThread(threadId, target)
      .then(() => addToast('Moved to Inbox', 'info'))
      .catch(() => {
        addToast('Restore failed', 'error');
        refreshThreads();
      });
  };

  const handleToggleReadSingle = (threadId: string) => {
    const thread = threads.find((t) => t.id === threadId);
    const nextUnread = thread ? !thread.isUnread : true;
    patchServer([threadId], keywords({ $seen: !nextUnread }), (t) => ({ ...t, isUnread: nextUnread }), nextUnread ? 'Marked as unread' : 'Marked as read');
  };

  const handleSnoozeSingle = (threadId: string) => {
    // Stalwart accepts custom keywords, so $snoozed is server-side truth; the UI label is cosmetic.
    patchServer([threadId], keywords({ $snoozed: true }), (t) => ({ ...t, labels: Array.from(new Set([...t.labels, 'snoozed'])) }), 'Conversation snoozed until tomorrow 8:00 AM');
  };

  /** Download a message's attachments as Files so the composer can
   * re-attach them (forward, resumed draft). Failures are counted, not
   * fatal: the composer still opens with whatever arrived. */
  const fetchMessageAttachments = async (
    message?: EmailMessage
  ): Promise<{ files: File[]; failed: number }> => {
    const atts = message?.attachments ?? [];
    if (!atts.length) return { files: [], failed: 0 };
    const settled = await Promise.allSettled(
      atts.map((a) => fetchBlobFile(a.blobId ?? a.id, a.name, a.type))
    );
    const files: File[] = [];
    let failed = 0;
    for (const r of settled) {
      if (r.status === 'fulfilled') files.push(r.value);
      else failed += 1;
    }
    return { files, failed };
  };

  const openDraft = async (thread: EmailThread) => {
    try {
      const [full] = await getEmails([thread.emailId ?? thread.id]);
      if (!full) return;
      const message = toMessage(full);
      setComposeInitialTo((full.to ?? []).map((a) => a.email).join(', ') || undefined);
      setComposeInitialCc((full.cc ?? []).map((a) => a.email).join(', ') || undefined);
      setComposeInitialSubject(message.subject || undefined);
      setComposeInitialBody(message.bodyText ?? message.bodyHtml ?? '');
      setComposeInitialHtml(message.bodyHtml || undefined);
      const { files, failed } = await fetchMessageAttachments(message);
      setComposeInitialAttachments(files.length ? files : undefined);
      if (failed) {
        addToast(
          `${failed} draft attachment${failed === 1 ? '' : 's'} could not be loaded`,
          'error'
        );
      }
      setComposeDraftId(full.id);
      setIsComposeOpen(true);
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Could not open draft', 'error');
    }
  };

  const loadFullThread = useCallback(async (thread: EmailThread): Promise<EmailThread> => {
    try {
      const emails = thread.threadId ? await getThreadEmails(thread.threadId) : await getEmails([thread.id]);
      if (emails.length > 0) {
        const messages = emails.map(toMessage);
        const last = messages[messages.length - 1];
        return {
          ...thread,
          messages,
          messageCount: messages.length,
          snippet: last.snippet,
          hasAttachments: messages.some((m) => (m.attachments ?? []).length > 0),
          senderName: last.senderName,
          senderEmail: last.senderEmail,
        };
      }
    } catch {
      // Body fetch is best-effort; the preview still renders.
    }
    return thread;
  }, []);

  // Opening a message route (click, deep-link or Back/Forward) loads and shows
  // the thread. The URL is the source: no direct setActiveThread on click.
  useEffect(() => {
    if (!routeMessageId) return;
    if (activeThread?.id === routeMessageId || activeThread?.emailId === routeMessageId) return;
    let cancelled = false;
    (async () => {
      let thread = threads.find((t) => t.id === routeMessageId || t.emailId === routeMessageId);
      if (!thread) {
        // Deep-link into a message that is not on the loaded page.
        try {
          const [email] = await getEmails([routeMessageId]);
          if (email) thread = toThread(email, folderIdMap(mailboxes));
        } catch {
          // Not found / offline: fall back to the folder list.
        }
      }
      if (cancelled || !thread) return;
      if (thread.isDraft) {
        void openDraft(thread);
        return;
      }
      setActiveThread(thread);
      if (thread.isUnread) {
        applyLocal([thread.id], (t) => ({ ...t, isUnread: false }));
        setEmail(thread.id, keywords({ $seen: true })).catch(() => undefined);
      }
      const full = await loadFullThread(thread);
      if (cancelled) return;
      setActiveThread((prev) =>
        prev && prev.id === thread!.id
          ? {
              ...prev,
              messages: full.messages,
              messageCount: full.messageCount,
              snippet: full.snippet,
              hasAttachments: full.hasAttachments,
              senderName: full.senderName,
              senderEmail: full.senderEmail,
            }
          : prev
      );
    })();
    return () => {
      cancelled = true;
    };
  }, [routeMessageId, threads]);

  // ---- Side-by-side compare (2-3 emails) ----
  const exitCompare = useCallback(() => {
    setCompareThreads([]);
    setComparePicking(false);
  }, []);

  const startCompareWith = async (thread: EmailThread) => {
    setActiveThread(null);
    setComparePicking(true);
    const full = await loadFullThread(thread);
    setCompareThreads([full]);
  };

  const toggleComparePick = async (thread: EmailThread) => {
    if (thread.isDraft) {
      addToast('Drafts cannot be compared', 'info');
      return;
    }
    if (compareThreads.some((t) => t.id === thread.id)) {
      setCompareThreads((prev) => prev.filter((t) => t.id !== thread.id));
      return;
    }
    if (compareThreads.length >= 3) {
      addToast('You can compare up to 3 emails at a time', 'info');
      return;
    }
    const full = await loadFullThread(thread);
    setCompareThreads((prev) =>
      prev.some((t) => t.id === thread.id) || prev.length >= 3 ? prev : [...prev, full]
    );
  };

  const openCompareFromSelection = async () => {
    const picked = filteredThreads
      .filter((t) => selectedThreadIds.has(t.id) && !t.isDraft)
      .slice(0, 3);
    if (picked.length < 2) return;
    const full = await Promise.all(picked.map((t) => loadFullThread(t)));
    setCompareThreads(full);
    setComparePicking(false);
    setSelectedThreadIds(new Set());
  };

  const closeComparePane = (id: string) => {
    const next = compareThreads.filter((t) => t.id !== id);
    if (next.length === 1) {
      setCompareThreads([]);
      setActiveThread(next[0]);
    } else {
      setCompareThreads(next);
    }
  };

  const handleSelectThread = (thread: EmailThread) => {
    // Put the message id in the URL; the route effect opens it.
    navigate({
      kind: 'mail',
      folder: currentFolder,
      customFolder: currentCustomFolder ?? undefined,
      messageId: thread.emailId ?? thread.id,
    });
  };

  const handleSendCompose = async (msg: ComposePayload) => {
    const to = msg.to.split(',').map((s) => s.trim()).filter(Boolean);
    const cc = msg.cc ? msg.cc.split(',').map((s) => s.trim()).filter(Boolean) : [];
    const bcc = msg.bcc ? msg.bcc.split(',').map((s) => s.trim()).filter(Boolean) : [];
    await createAndSubmit({
      to,
      cc,
      bcc,
      subject: msg.subject,
      body: msg.body,
      htmlBody: msg.htmlBody,
      attachments: msg.attachments,
    });
    addToast('Message sent', 'success');
    // Sending a resumed/autosaved draft must not leave it behind in Drafts.
    const sentDraftId = msg.draftId ?? composeDraftId;
    if (sentDraftId) {
      try {
        await discardDraft(sentDraftId);
      } catch {
        // Best-effort: the server also removes the submitted draft.
      }
      setComposeDraftId(undefined);
    }
    // Refresh sidebar counts (and the list when in Sent/Drafts) so the folders
    // reflect the send immediately.
    if (currentFolder === 'sent' || currentFolder === 'drafts') await refreshThreads();
    else await loadMailboxes();
  };

  const handleScheduleCompose = async (msg: ComposePayload, sendAt: Date) => {
    const to = msg.to.split(',').map((s) => s.trim()).filter(Boolean);
    const cc = msg.cc ? msg.cc.split(',').map((s) => s.trim()).filter(Boolean) : [];
    const bcc = msg.bcc ? msg.bcc.split(',').map((s) => s.trim()).filter(Boolean) : [];
    const created = await createScheduled({
      to,
      cc,
      bcc,
      subject: msg.subject,
      body: msg.body,
      htmlBody: msg.htmlBody,
      sendAt: toRfc3339(sendAt),
    });
    addToast(`Scheduled for ${formatScheduleLabel(sendAt)}`, 'success');
    setScheduledMessages((prev) => [...prev, created].sort((a, b) => a.sendAt.localeCompare(b.sendAt)));
    // A scheduled message is no longer a draft.
    const scheduledDraftId = msg.draftId ?? composeDraftId;
    if (scheduledDraftId) {
      discardDraft(scheduledDraftId).catch(() => undefined);
      setComposeDraftId(undefined);
    }
    if (currentFolder === 'scheduled') await refreshScheduled();
  };

  const handleCancelScheduled = async (id: string) => {
    try {
      await cancelScheduled(id);
      setScheduledMessages((prev) =>
        prev.map((m) => (m.id === id ? { ...m, status: 'cancelled' as const } : m))
      );
      addToast('Scheduled message cancelled', 'info');
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Could not cancel', 'error');
      throw err;
    }
  };

  const handleRescheduleScheduled = async (id: string, sendAt: Date) => {
    try {
      const updated = await updateScheduled(id, { sendAt: toRfc3339(sendAt) });
      setScheduledMessages((prev) =>
        prev
          .map((m) => (m.id === id ? updated : m))
          .sort((a, b) => a.sendAt.localeCompare(b.sendAt))
      );
      addToast(`Rescheduled for ${formatScheduleLabel(sendAt)}`, 'success');
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Could not reschedule', 'error');
      throw err;
    }
  };

  const handleSaveDraft = useCallback(async (
    msg: ComposePayload,
    draftId?: string,
    options?: { silent?: boolean }
  ): Promise<string | undefined> => {
    try {
      const to = msg.to.split(',').map((s) => s.trim()).filter(Boolean);
      const cc = msg.cc ? msg.cc.split(',').map((s) => s.trim()).filter(Boolean) : [];
      const bcc = msg.bcc ? msg.bcc.split(',').map((s) => s.trim()).filter(Boolean) : [];
      const id = await saveDraft(
        { to, cc, bcc, subject: msg.subject, body: msg.body, htmlBody: msg.htmlBody, attachments: msg.attachments },
        draftId
      );
      // A save finishing after Save & close must not resurrect the draft id,
      // or the next new compose would replace that saved draft.
      if (isComposeOpenRef.current) setComposeDraftId(id);
      if (!options?.silent) addToast('Draft saved', 'info');
      // Keep the Drafts count truthful; refresh the list only when viewing it.
      if (currentFolder === 'drafts') await refreshThreads();
      else await loadMailboxes();
      return id;
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Could not save draft', 'error');
      return draftId;
    }
  }, [addToast, currentFolder, loadMailboxes, refreshThreads]);

  const handleQuickReply = (text: string, recipients?: string[]) => {
    if (!activeThread) return;
    const to = recipients?.length ? recipients : [activeThread.senderEmail];
    createAndSubmit({ to, subject: `Re: ${activeThread.subject}`, body: text })
      .then(() => addToast('Reply sent', 'success'))
      .catch((err) => addToast(err instanceof Error ? err.message : 'Reply failed', 'error'));
  };

  const handleForward = async (thread: EmailThread) => {
    // Forward the latest message in the thread, with its attachments.
    let message = thread.messages?.[thread.messages.length - 1];
    if (!message) {
      try {
        const [full] = await getEmails([thread.emailId ?? thread.id]);
        if (full) message = toMessage(full);
      } catch {
        // Body/attachment fetch is best-effort; forward the preview text.
      }
    }
    const original = message?.bodyText ?? thread.snippet;
    const { files, failed } = await fetchMessageAttachments(message);
    setComposeInitialTo(undefined);
    setComposeInitialCc(undefined);
    setComposeInitialHtml(undefined);
    setComposeInitialAttachments(files.length ? files : undefined);
    setComposeInitialSubject(`Fwd: ${thread.subject}`);
    setComposeInitialBody(
      `\n\n---------- Forwarded message ----------\nFrom: ${message?.senderName ?? thread.senderName} <${message?.senderEmail ?? thread.senderEmail}>\nSubject: ${thread.subject}\n\n${original}`
    );
    setIsComposeOpen(true);
    if (failed) {
      addToast(
        `${failed} attachment${failed === 1 ? '' : 's'} could not be attached to the forward`,
        'error'
      );
    }
  };

  const handleComposeTo = (email: string) => {
    setComposeInitialTo(email);
    setComposeInitialCc(undefined);
    setComposeInitialSubject(undefined);
    setComposeInitialBody(undefined);
    setComposeInitialHtml(undefined);
    setComposeInitialAttachments(undefined);
    setIsComposeOpen(true);
  };

  // Keyboard Shortcuts Binding (Authentic Gmail Shortcuts)
  useKeyboardShortcuts(
    {
      onCompose: () => setIsComposeOpen(true),
      onNextThread: () => {
        if (!activeThread) {
          setCursorIndex((prev) => Math.min(prev + 1, filteredThreads.length - 1));
        }
      },
      onPrevThread: () => {
        if (!activeThread) {
          setCursorIndex((prev) => Math.max(prev - 1, 0));
        }
      },
      onOpenThread: () => {
        if (!activeThread && filteredThreads[cursorIndex]) {
          handleSelectThread(filteredThreads[cursorIndex]);
        }
      },
      onArchive: handleArchive,
      onDelete: handleDelete,
      onToggleStar: () => {
        if (activeThread) {
          handleToggleStar(activeThread.id);
        } else if (filteredThreads[cursorIndex]) {
          handleToggleStar(filteredThreads[cursorIndex].id);
        }
      },
      onToggleSelect: () => {
        if (!activeThread && filteredThreads[cursorIndex]) {
          handleToggleSelectCheckbox(filteredThreads[cursorIndex].id);
        }
      },
      onMarkSpam: handleReportSpam,
      onMarkRead: () => {
        if (activeThread) patchServer([activeThread.id], keywords({ $seen: true }), (t) => ({ ...t, isUnread: false }), 'Marked as read');
        else handleMarkRead();
      },
      onBackToList: () => {
        if (compareThreads.length >= 2 || comparePicking) exitCompare();
        else if (activeThread) goToFolder();
      },
      onSearchFocus: () => searchInputRef.current?.focus(),
      onEscape: () => {
        if (compareThreads.length >= 2 || comparePicking) exitCompare();
        else if (activeThread) goToFolder();
        else if (isComposeOpen) setIsComposeOpen(false);
      },
    },
    true
  );

  // ---- Folder management ----
  const handleCreateFolder = async (name: string) => {
    const trimmed = name.trim();
    if (!trimmed) return;
    try {
      await createMailbox(trimmed);
      await loadMailboxes();
      addToast(`Folder "${trimmed}" created`, 'success');
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Could not create folder', 'error');
    }
  };

  const handleRenameFolder = async (id: string, name: string) => {
    const trimmed = name.trim();
    if (!trimmed || trimmed === id) return;
    try {
      await renameMailbox(id, trimmed);
      await loadMailboxes();
      if (currentCustomFolder === id) navigate({ kind: 'mail', folder: 'inbox', customFolder: trimmed });
      addToast(`Folder renamed to "${trimmed}"`, 'success');
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Could not rename folder', 'error');
    }
  };

  const handleDeleteFolder = async (id: string, role?: string | null) => {
    if (role) {
      addToast('System folders cannot be deleted', 'error');
      return;
    }
    setConfirmRequest({
      message: `Delete folder "${id}" and all its messages?`,
      actionText: 'Delete',
      run: async () => {
        try {
          await deleteMailbox(id);
          await loadMailboxes();
          if (currentCustomFolder === id) navigate({ kind: 'mail', folder: 'inbox' });
          addToast(`Folder "${id}" deleted`, 'info');
        } catch (err) {
          addToast(err instanceof Error ? err.message : 'Could not delete folder', 'error');
        }
      },
    });
  };

  const handleEmptyTrash = () => {
    setConfirmRequest({
      message: 'Permanently delete all messages in Trash? This cannot be undone.',
      actionText: 'Delete',
      run: async () => {
        const trashId = roleId('trash');
        if (!trashId) return;
        setThreads([]);
        // Fetch the whole Trash (not just the visible page) before deleting.
        queryEmailsPage({ mailboxId: trashId, limit: 10000 })
          .then((page) => Promise.all(page.emails.map((e) => destroyEmail(e.id))))
          .then(() => {
            addToast('Trash emptied', 'info');
            refreshThreads();
          })
          .catch((err) => {
            addToast(err instanceof Error ? err.message : 'Could not empty Trash', 'error');
            refreshThreads();
          });
      },
    });
  };

  const handleLogout = () => {
    try {
      sessionStorage.removeItem('affinmail_sso_admin');
    } catch {
      // ignore
    }
    logout();
    setAuthEmail(null);
    setUser(null);
    setThreads([]);
    setMailboxes([]);
    setQuota(null);
  };

  if (ssoPhase !== 'idle') {
    return (
      <div className="flex flex-col h-dvh w-full items-center justify-center bg-base-100 text-base-content p-6">
        {ssoPhase === 'working' ? (
          <p className="text-sm text-base-content/70">Signing you in…</p>
        ) : (
          <div className="space-y-3 text-center max-w-sm">
            <p className="text-sm font-medium">SSO sign-in failed</p>
            <p className="text-xs text-base-content/60">{ssoError}</p>
            <button
              onClick={() => window.location.replace('/')}
              className="btn btn-primary btn-sm rounded-lg font-medium"
            >
              Go to sign in
            </button>
          </div>
        )}
      </div>
    );
  }

  if (isAdminMode) {
    return (
      <div className="h-dvh w-full overflow-hidden bg-base-100">
        <Suspense fallback={<ViewFallback />}>
        <AdminPanel
          theme={theme}
          onToggleTheme={toggleTheme}
          onSwitchToWebmail={() => {
            window.location.href = `${window.location.protocol}//${window.location.hostname}/`;
          }}
          onNotify={addToast}
        />
        </Suspense>
        <ToastAlert toasts={toasts} onDismiss={removeToast} />

        <ConfirmDialog
          open={confirmRequest !== null}
          message={confirmRequest?.message ?? ''}
          actionText={confirmRequest?.actionText ?? 'Delete'}
          onConfirm={async () => {
            const req = confirmRequest;
            setConfirmRequest(null);
            if (!req) return;
            try {
              await req.run();
            } catch (err) {
              addToast(err instanceof Error ? err.message : 'Action failed', 'error');
            }
          }}
          onCancel={() => setConfirmRequest(null)}
        />
      </div>
    );
  }

  if (!authEmail) {
    return (
      <Login
        onSuccess={() => {
          setAuthEmail(getAuth()?.email ?? null);
        }}
      />
    );
  }

  const currentUser: UserProfile = user ?? {
    email: authEmail,
    displayName: authEmail.split('@')[0],
    domain: authEmail.split('@')[1] ?? '',
  };

  const ssoAdminEmail = (() => {
    try {
      return sessionStorage.getItem('affinmail_sso_admin');
    } catch {
      return null;
    }
  })();


  return (
    <div className="flex flex-col h-dvh w-full overflow-hidden bg-gmail-canvas dark:bg-gmail-dark-canvas select-none">
      {ssoAdminEmail && (
        <div className="flex items-center justify-between gap-2 px-3 py-1.5 bg-warning text-warning-content text-xs shrink-0">
          <span className="truncate">
            Admin SSO — you are viewing <span className="font-medium">{ssoAdminEmail}</span>'s
            mailbox as the server administrator.
          </span>
          <button onClick={handleLogout} className="btn btn-xs btn-ghost font-medium shrink-0">
            Exit mailbox
          </button>
        </div>
      )}
      {/* 1. Header Bar */}
      <HeaderBar
        theme={theme}
        onToggleTheme={toggleTheme}
        searchQuery={searchQuery}
        onSearchChange={setSearchQuery}
        searchFrom={searchFrom}
        searchTo={searchTo}
        searchSubject={searchSubject}
        searchAfter={searchAfter}
        searchBefore={searchBefore}
        onSearchFromChange={setSearchFrom}
        onSearchToChange={setSearchTo}
        onSearchSubjectChange={setSearchSubject}
        onSearchAfterChange={setSearchAfter}
        onSearchBeforeChange={setSearchBefore}
        onRunAdvancedSearch={() => {
          navigate({ kind: 'mail', folder: currentFolder, customFolder: currentCustomFolder ?? undefined });
          setPagePosition(0);
          refreshThreads();
        }}
        onSearchSubmit={() => {
          setDebouncedSearch(searchQuery.trim());
          setPagePosition(0);
          if (view !== 'mail') navigate({ kind: 'mail', folder: currentFolder, customFolder: currentCustomFolder ?? undefined });
        }}
        searchInputRef={searchInputRef}
        user={currentUser}
        branding={branding}
        quota={quota}
        onLogout={handleLogout}
        onOpenSettings={() => navigate({ kind: 'settings' })}
        onOpenCalendar={() => navigate({ kind: 'calendar' })}
        onOpenContacts={() => navigate({ kind: 'contacts' })}
        onToggleSidebar={() => {
          if (window.innerWidth < 768) {
            setIsMobileNavOpen((prev) => !prev);
          } else {
            setIsSidebarCollapsed((prev) => !prev);
          }
        }}
      />

      {/* 2. Main Workspace Layout */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* Navigation Sidebar */}
        <NavigationSidebar
          activeView={view}
          currentFolder={currentFolder}
          onSelectFolder={(folder) => {
            navigate({ kind: 'mail', folder });
          }}
          selectedLabel={selectedLabel}
          onSelectLabel={(lbl) => {
            setSelectedLabel(lbl);
            setActiveThread(null);
            setView('mail');
          }}
          onOpenCompose={() => { isComposeOpenRef.current = true; setIsComposeOpen(true); }}
          unreadCount={unreadCount}
          draftCount={mailboxes.find((m) => m.role === 'drafts')?.totalEmails}
          sentCount={mailboxes.find((m) => m.role === 'sent')?.totalEmails}
          quota={quota}
          footerText={branding.footer_text}
          isCollapsed={isSidebarCollapsed}
          isOpenMobile={isMobileNavOpen}
          onCloseMobile={() => setIsMobileNavOpen(false)}
          onOpenCalendar={() => navigate({ kind: 'calendar' })}
          onOpenContacts={() => navigate({ kind: 'contacts' })}
          onOpenImport={() => navigate({ kind: 'import' })}
          customFolders={mailboxes.filter((m) => !m.role)}
          currentCustomFolder={currentCustomFolder}
          onSelectCustomFolder={(name) => {
            navigate({ kind: 'mail', folder: 'inbox', customFolder: name });
          }}
          onCreateFolder={handleCreateFolder}
          onRenameFolder={handleRenameFolder}
          onDeleteFolder={handleDeleteFolder}
        />

        {/* Central Content Area (Gmail Rounded Card) */}
        <main key={`${view}-${activeThread ? 'detail' : 'list'}`} className="am-page-in flex-1 flex flex-col min-w-0 min-h-0 bg-[var(--surface)] dark:bg-[var(--surface)] rounded-[12px] overflow-hidden shadow-none mr-2 sm:mr-4 mb-2 sm:mb-4 border border-[var(--border)] dark:border-[var(--border)]">
          <Suspense fallback={<ViewFallback />}>
          {view === 'calendar' ? (
            <CalendarView onNotify={addToast} />
          ) : view === 'contacts' ? (
            <ContactsView onNotify={addToast} />
          ) : view === 'settings' ? (
            <SettingsView
              onNotify={addToast}
              userEmail={currentUser.email}
              onOpenImport={() => navigate({ kind: 'import' })}
              activeSection={route.kind === 'settings' ? route.section : undefined}
              onSelectSection={(section) => navigate({ kind: 'settings', section })}
            />
          ) : view === 'import' ? (
            <ImportView onNotify={addToast} userEmail={currentUser.email} />
          ) : (
            <>
          {/* Action Toolbar */}
          <ActionToolbar
            selectedCount={selectedThreadIds.size}
            totalCount={filteredThreads.length}
            allSelected={
              filteredThreads.length > 0 && selectedThreadIds.size === filteredThreads.length
            }
            onToggleSelectAll={handleToggleSelectAll}
            onSelectSpecific={handleSelectSpecific}
            onArchive={handleArchive}
            onReportSpam={currentFolder === 'spam' ? handleNotSpam : handleReportSpam}
            onDelete={handleDelete}
            onMarkRead={handleMarkRead}
            onMarkUnread={handleMarkUnread}
            isEmptyTrash={currentFolder === 'trash'}
            onEmptyTrash={handleEmptyTrash}
            onRestore={currentFolder === 'trash' || currentFolder === 'spam' ? () => handleMoveToRole('inbox', 'Moved to Inbox') : undefined}
            position={pagePosition}
            total={totalThreads}
            pageSize={PAGE_SIZE}
            onPrevPage={pagePosition > 0 ? () => setPagePosition((p) => Math.max(0, p - PAGE_SIZE)) : undefined}
            onNextPage={pagePosition + PAGE_SIZE < totalThreads ? () => setPagePosition((p) => p + PAGE_SIZE) : undefined}
            moveTargets={mailboxes.map((m) => ({ id: m.id, name: m.name }))}
            onMoveTo={(folderId) => {
              const ids = targetIds();
              if (ids.length === 0) return;
              setThreads((prev) => prev.filter((t) => !ids.includes(t.id)));
              setSelectedThreadIds(new Set());
              setActiveThread(null);
              goToFolder();
              Promise.all(ids.map((id) => moveThread(id, folderId)))
                .then(() => addToast('Conversation moved', 'info'))
                .catch((err) => {
                  addToast(err instanceof Error ? err.message : 'Move failed', 'error');
                  refreshThreads();
                });
            }}
            onSnooze={() => {
              const ids = targetIds();
              if (ids.length > 0) {
                patchServer(ids, keywords({ $snoozed: true }), (t) => ({ ...t, labels: Array.from(new Set([...t.labels, 'snoozed'])) }), 'Conversations snoozed until tomorrow 8:00 AM');
              }
            }}
            onRefresh={() => {
              setIsAppLoading(true);
              refreshThreads()
                .then(() => addToast('Synchronized with mail server', 'info'))
                .finally(() => setIsAppLoading(false));
            }}
            isDetailView={!!activeThread}
            onBackToList={() => {
              if (compareThreads.length >= 2 || comparePicking) exitCompare();
              else goToFolder();
            }}
            onCompare={() => void openCompareFromSelection()}
          />

          {/* Thread List, Conversation View or Compare panes */}
          {compareThreads.length >= 2 && !comparePicking ? (
            <div className="flex-1 flex flex-col min-h-0 divide-y divide-[var(--border)] dark:divide-[var(--border)]">
              {compareThreads.map((t) => (
                <div key={t.id} className="flex flex-1 min-w-0 min-h-0 flex-col">
                  <ConversationView
                    thread={t}
                    currentUserEmail={currentUser.email}
                    onToggleStar={handleToggleStar}
                    onSendQuickReply={() => undefined}
                    maxAttachmentMb={quota?.maxAttachmentSizeMb ?? 25}
                    compact
                    onClose={() => closeComparePane(t.id)}
                  />
                </div>
              ))}
            </div>
          ) : (
            <>
              {comparePicking && (
                <div className="flex flex-wrap items-center gap-2 px-3 sm:px-4 py-2 border-b border-[var(--border)] dark:border-[var(--border)] bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] shrink-0">
                  <Columns2 className="w-4 h-4 stroke-[1.5] text-[var(--accent)] dark:text-[var(--accent)] shrink-0" />
                  <span className="text-xs font-medium text-[var(--text)] dark:text-[var(--text)]">
                    Compare - pick up to 3 emails ({compareThreads.length} picked)
                  </span>
                  {compareThreads.map((t) => (
                    <span
                      key={t.id}
                      className="flex items-center gap-1 max-w-[220px] px-2 py-0.5 rounded-md bg-[var(--surface)] dark:bg-[var(--surface)] border border-[var(--border)] dark:border-[var(--border)] text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]"
                    >
                      <span className="truncate">{t.subject || '(no subject)'}</span>
                      <button
                        onClick={() => setCompareThreads((prev) => prev.filter((x) => x.id !== t.id))}
                        className="shrink-0 hover:text-red-600 dark:hover:text-red-400"
                        title="Remove"
                        aria-label="Remove from compare"
                      >
                        <X aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                      </button>
                    </span>
                  ))}
                  <div className="flex-1" />
                  <button
                    onClick={() => setComparePicking(false)}
                    disabled={compareThreads.length < 2}
                    className="h-8 px-3 rounded-md bg-[var(--primary)] hover:bg-[var(--primary-hover)] disabled:opacity-40 text-[var(--primary-text)] text-[13px] font-medium transition-colors"
                  >
                    View side by side
                  </button>
                  <button
                    onClick={exitCompare}
                    className="h-8 px-3 rounded-md border border-[var(--text-secondary)] dark:border-[var(--text-muted)] text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]"
                  >
                    Cancel
                  </button>
                </div>
              )}
              {currentFolder === 'scheduled' ? (
                <ScheduledView
                  messages={scheduledMessages}
                  loading={scheduledLoading}
                  onCancel={handleCancelScheduled}
                  onReschedule={handleRescheduleScheduled}
                  onCompose={() => setIsComposeOpen(true)}
                  onRefresh={() => void refreshScheduled()}
                />
              ) : activeThread ? (
                <ConversationView
                  thread={activeThread}
                  currentUserEmail={currentUser.email}
                  onToggleStar={handleToggleStar}
                  onSendQuickReply={handleQuickReply}
                  onForward={handleForward}
                  maxAttachmentMb={quota?.maxAttachmentSizeMb ?? 25}
                  onComposeTo={handleComposeTo}
                  onCompare={(t) => void startCompareWith(t)}
                />
              ) : (
                <EmailThreadList
                  threads={filteredThreads}
                  selectedThreadIds={selectedThreadIds}
                  cursorIndex={cursorIndex}
                  currentFolder={currentFolder}
                  activeTab={activeCategoryTab}
                  onTabChange={setActiveCategoryTab}
                  onSelectThread={comparePicking ? (t) => void toggleComparePick(t) : handleSelectThread}
                  onToggleSelectCheckbox={handleToggleSelectCheckbox}
                  onToggleStar={handleToggleStar}
                  onArchiveThread={handleArchiveSingle}
                  onDeleteThread={handleDeleteSingle}
                  onToggleReadThread={handleToggleReadSingle}
                  onSnoozeThread={handleSnoozeSingle}
                  onComposeTo={handleComposeTo}
                  comparePickMode={comparePicking}
                  comparePickedIds={new Set(compareThreads.map((t) => t.id))}
                  loading={isRefreshing}
                  searchQuery={debouncedSearch}
                />
              )}
            </>
          )}
            </>
          )}
          </Suspense>
        </main>
      </div>

      {/* Mobile compose — sidebar (with Compose) is hidden on small screens */}
      {!isComposeOpen && view === 'mail' && (
        <button
          onClick={() => { isComposeOpenRef.current = true; setIsComposeOpen(true); }}
          className="sm:hidden fixed z-40 right-4 bottom-[max(1rem,env(safe-area-inset-bottom))] h-12 px-5 rounded-full bg-[var(--primary)] text-[var(--primary-text)] text-sm font-medium shadow-lg flex items-center gap-2"
          aria-label="Compose new message"
        >
          Compose
        </button>
      )}

      {/* 3. Docked Compose Window (chunk loads on first open) */}
      {isComposeOpen && (
      <Suspense fallback={null}>
      <DockedComposeModal
        isOpen={isComposeOpen}
        onClose={() => {
          isComposeOpenRef.current = false;
          setIsComposeOpen(false);
          setComposeInitialTo(undefined);
          setComposeInitialCc(undefined);
          setComposeInitialSubject(undefined);
          setComposeInitialBody(undefined);
          setComposeInitialHtml(undefined);
          setComposeInitialAttachments(undefined);
          setComposeDraftId(undefined);
        }}
        onSend={handleSendCompose}
        onScheduleSend={handleScheduleCompose}
        onSaveDraft={handleSaveDraft}
        onDiscardDraft={(id) => {
          discardDraft(id)
            .then(() => {
              addToast('Draft discarded', 'info');
              setComposeDraftId(undefined);
              if (currentFolder === 'drafts') refreshThreads();
              else loadMailboxes();
            })
            .catch(() => addToast('Could not discard draft', 'error'));
        }}
        planLimitMb={quota?.maxAttachmentSizeMb ?? 25}
        onErrorToast={(msg) => addToast(msg, 'error')}
        initialTo={composeInitialTo}
        initialCc={composeInitialCc}
        initialSubject={composeInitialSubject}
        initialBody={composeInitialBody}
        initialHtml={composeInitialHtml}
        initialAttachments={composeInitialAttachments}
        initialDraftId={composeDraftId}
      />
      </Suspense>
      )}

      {/* 4. Alert Toasts */}
      <ToastAlert toasts={toasts} onDismiss={removeToast} />

      <ConfirmDialog
        open={confirmRequest !== null}
        message={confirmRequest?.message ?? ''}
        actionText={confirmRequest?.actionText ?? 'Delete'}
        onConfirm={async () => {
          const req = confirmRequest;
          setConfirmRequest(null);
          if (!req) return;
          try {
            await req.run();
          } catch (err) {
            addToast(err instanceof Error ? err.message : 'Action failed', 'error');
          }
        }}
        onCancel={() => setConfirmRequest(null)}
      />

      {/* 5. Gmail-Style Startup Splash Screen */}
      <SplashScreen isLoading={isAppLoading} />
    </div>
  );
};
