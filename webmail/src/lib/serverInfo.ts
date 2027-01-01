import { apiFetch } from './adminApi';

export interface ServerInfo {
  hostname: string;
  hostnameLabel: string;
  load: { one: number; five: number; fifteen: number };
  uptimeSeconds: number;
  cpuCount: number;
  memory: { usedBytes: number; totalBytes: number };
  disk: { usedBytes: number; totalBytes: number };
  version: string;
}

/** First label of a hostname (s.dev.com -> s); IPs stay whole. */
export function hostnameLabel(hostname: string): string {
  const h = hostname.trim();
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(h) || h.includes(':')) return h;
  return h.split('.')[0] || h;
}

/** WHM-style Server Admin tab title, e.g. "[s] Server Admin \u00b7 AffinMail". */
export function serverAdminTitle(label: string): string {
  return label ? `[${label}] Server Admin \u00b7 AffinMail` : 'Server Admin \u00b7 AffinMail';
}

const num = (v: unknown): number =>
  typeof v === 'number' && Number.isFinite(v) ? v : 0;

export function parseServerInfo(payload: unknown): ServerInfo | null {
  if (!payload || typeof payload !== 'object') return null;
  const p = payload as Record<string, any>;
  const hostname = typeof p.hostname === 'string' ? p.hostname : '';
  if (!hostname) return null;
  return {
    hostname,
    hostnameLabel:
      typeof p.hostname_label === 'string' && p.hostname_label
        ? p.hostname_label
        : hostnameLabel(hostname),
    load: { one: num(p.load?.one), five: num(p.load?.five), fifteen: num(p.load?.fifteen) },
    uptimeSeconds: num(p.uptime_seconds),
    cpuCount: num(p.cpu_count),
    memory: { usedBytes: num(p.memory?.used_bytes), totalBytes: num(p.memory?.total_bytes) },
    disk: { usedBytes: num(p.disk?.used_bytes), totalBytes: num(p.disk?.total_bytes) },
    version: typeof p.version === 'string' ? p.version : '',
  };
}

export async function getServerInfo(): Promise<ServerInfo | null> {
  return parseServerInfo(await apiFetch('/admin/server-info'));
}

export function formatBytes(bytes: number): string {
  if (!bytes) return '\u2014';
  const gb = bytes / 1024 ** 3;
  return gb >= 1 ? `${gb.toFixed(1)} GB` : `${Math.round(bytes / 1024 ** 2)} MB`;
}

export function formatUptime(seconds: number): string {
  if (!seconds) return '\u2014';
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  return d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${m}m` : `${m}m`;
}
