import { useEffect, useState } from 'react';
import type { MailboxFolderId } from '../types';

/** Real folders that get a first-class URL segment. */
const FOLDER_SEGMENTS = new Set<MailboxFolderId>([
  'inbox',
  'starred',
  'snoozed',
  'sent',
  'drafts',
  'important',
  'scheduled',
  'archive',
  'spam',
  'trash',
]);

export type AppRoute =
  | { kind: 'mail'; folder: MailboxFolderId; customFolder?: string; messageId?: string }
  | { kind: 'calendar' }
  | { kind: 'contacts' }
  | { kind: 'settings'; section?: string }
  | { kind: 'import' }
  | { kind: 'notfound' };

const ROUTE_EVENT = 'affinmail:route';

/** Parse a pathname into a route. Unknown paths return `notfound`. */
export function parsePath(pathname: string): AppRoute {
  const segments = (pathname.split('?')[0] ?? '')
    .split('/')
    .filter(Boolean)
    .map((s) => decodeURIComponent(s));

  const [first, second, third] = segments;
  if (!first) return { kind: 'notfound' };

  if (first === 'folder') {
    if (!second) return { kind: 'notfound' };
    return { kind: 'mail', folder: 'inbox', customFolder: second, messageId: third };
  }
  if (FOLDER_SEGMENTS.has(first as MailboxFolderId)) {
    return { kind: 'mail', folder: first as MailboxFolderId, messageId: second };
  }
  if (first === 'calendar' && !second) return { kind: 'calendar' };
  if (first === 'contacts' && !second) return { kind: 'contacts' };
  if (first === 'settings') return { kind: 'settings', section: second };
  if (first === 'import' && !second) return { kind: 'import' };
  return { kind: 'notfound' };
}

/** Render a route to its canonical pathname. */
export function routeToPath(route: AppRoute): string {
  switch (route.kind) {
    case 'mail': {
      const base = route.customFolder
        ? `/folder/${encodeURIComponent(route.customFolder)}`
        : `/${route.folder}`;
      return route.messageId ? `${base}/${encodeURIComponent(route.messageId)}` : base;
    }
    case 'calendar':
      return '/calendar';
    case 'contacts':
      return '/contacts';
    case 'settings':
      return route.section ? `/settings/${route.section}` : '/settings';
    case 'import':
      return '/import';
    default:
      return '/inbox';
  }
}

function currentPath(): string {
  return window.location.pathname.replace(/\/+$/, '') || '/';
}

/**
 * Push (or replace) a route into the History API and notify subscribers.
 * No-ops when the pathname already matches.
 */
export function navigate(route: AppRoute, options?: { replace?: boolean }): void {
  const path = routeToPath(route);
  if (currentPath() === path) return;
  if (options?.replace) window.history.replaceState({}, '', path);
  else window.history.pushState({}, '', path);
  window.dispatchEvent(new Event(ROUTE_EVENT));
}

/** Subscribe to history changes (Back/Forward) and in-app navigation. */
export function subscribe(listener: () => void): () => void {
  window.addEventListener('popstate', listener);
  window.addEventListener(ROUTE_EVENT, listener);
  return () => {
    window.removeEventListener('popstate', listener);
    window.removeEventListener(ROUTE_EVENT, listener);
  };
}

/** The current route, kept in sync with the address bar. */
export function useRoute(): AppRoute {
  const [route, setRoute] = useState<AppRoute>(() => parsePath(window.location.pathname));
  useEffect(() => {
    const update = () => setRoute(parsePath(window.location.pathname));
    return subscribe(update);
  }, []);
  return route;
}
