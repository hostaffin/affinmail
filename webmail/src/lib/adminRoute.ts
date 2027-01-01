/** Server Admin section <-> URL path mapping (deep-linkable tabs). */
export const ADMIN_TAB_PATHS: Record<string, string> = {
  dashboard: '/overview',
  domains: '/domains',
  mailboxes: '/mailboxes',
  aliases: '/aliases',
  queue: '/queue',
  track: '/track',
  ippools: '/ip-pools',
  servers: '/servers',
  deliverability: '/deliverability',
  bounces: '/bounces',
  suspensions: '/suspensions',
  activity: '/activity',
  notifications: '/notifications',
  ratelimits: '/rate-limits',
  mta: '/mta',
  storage: '/storage',
  system: '/system',
  apikeys: '/api-keys',
  security: '/security',
  account: '/account',
};

const PATH_TO_TAB: Record<string, string> = Object.fromEntries(
  Object.entries(ADMIN_TAB_PATHS).map(([tab, path]) => [path, tab]),
);

/** Tab for a pathname; root and unknown paths land on the overview. */
export function adminTabFromPath(pathname: string): string {
  const clean = '/' + pathname.split('/').filter(Boolean).join('/');
  return PATH_TO_TAB[clean] ?? 'dashboard';
}

export function adminPathForTab(tab: string): string {
  return ADMIN_TAB_PATHS[tab] ?? '/overview';
}
