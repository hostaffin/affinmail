import React, { useCallback, useEffect, useState } from 'react';
import {
  ArrowLeft,
  AtSign,
  BarChart3,
  Check,
  Copy,
  Globe,
  HardDrive,
  KeyRound,
  LayoutDashboard,
  LogOut,
  MailCheck,
  Mailbox as MailboxIcon,
  Pencil,
  Plus,
  RefreshCw,
  Send,
  ShieldCheck,
  Trash2,
  Users,
  X,
} from 'lucide-react';
import { apiFetch, listDomains, type Domain } from '../lib/adminApi';
import { ConfirmDialog } from './ConfirmDialog';
import { TablePager, usePagination } from '../lib/pagination';
import { formatBytes as fmtBytes, formatMb as fmtMb } from '../lib/format';

/* ------------------------------------------------------------------ */
/* Types mirroring server/src/routes/client.rs (flat JSON, snake_case) */
/* ------------------------------------------------------------------ */

interface ClientMailbox {
  id: string;
  email: string;
  display_name?: string;
  domain_name?: string;
  quota_limit_mb?: number;
  quota_used_mb?: number;
  quota_used_bytes?: number;
  is_active?: boolean;
  is_suspended?: boolean;
  totp_enabled?: boolean;
  created_at?: string;
}

interface ClientAlias {
  id: string;
  source_email?: string;
  destination_email?: string;
  destinations?: string[];
  is_list?: boolean;
  created_at?: string;
}

interface DistributionList {
  id: string;
  address?: string;
  name?: string;
  members?: string[];
  post_policy?: string;
  created_at?: string;
}

interface PasswordPolicy {
  min_length?: number;
  require_upper?: boolean;
  require_number?: boolean;
  require_special?: boolean;
  expiry_days?: number;
}

interface SentReportEntry {
  email?: string;
  display_name?: string;
  sent_today?: number;
  sent_this_week?: number;
  sent_this_month?: number;
  bounces_today?: number;
  bounce_rate_pct?: number;
  delivery_success_pct?: number;
}

interface LoginEntry {
  ts?: string;
  ip?: string;
  protocol?: string;
  geo_country?: string | null;
  geo_city?: string | null;
  user_agent?: string;
  success?: boolean;
}

interface SessionEntry {
  id: string;
  protocol?: string;
  ip?: string;
  user_agent?: string | null;
  started_at?: string;
  idle_seconds?: number | null;
}

interface QuarantineEntry {
  id: string;
  sender?: string;
  subject?: string;
  spam_score?: number;
  received_at?: string;
  size_bytes?: number;
}

interface ListEntry {
  id: string;
  value?: string;
  created_at?: string;
}

interface AuditEntry {
  id: string;
  actor?: string;
  action?: string;
  target_type?: string;
  target_id?: string;
  details?: unknown;
  ip?: string;
  created_at?: string;
}

interface ClientPanelProps {
  userEmail: string;
  onNotify: (msg: string, type?: 'success' | 'error' | 'info') => void;
  onBack: () => void;
}

type Section =
  | 'dashboard'
  | 'mailboxes'
  | 'aliases'
  | 'lists'
  | 'settings'
  | 'reports'
  | 'security';

/* ------------------------------------------------------------- utils */

function errMsg(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  // The Rust API's ErrorResponse nests {error:{code,message}}; apiFetch stringifies
  // the object, so recover a readable fallback instead of "[object Object]".
  return !m || m === '[object Object]' ? 'The server rejected the request' : m;
}



function fmtWhen(iso?: string | null): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString([], {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  });
}

const enc = encodeURIComponent;

/* Shared style tokens — same palette as SettingsView / DomainActivitySettings. */
const card =
  'rounded-xl border border-[var(--border)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] shadow-[0_1px_2px_rgba(16,24,40,0.05)] p-6';
const label = 'text-[11px] font-medium uppercase tracking-wide text-[var(--text-muted)] dark:text-[var(--text-muted)]';
const btnGhost =
  'inline-flex items-center gap-1.5 h-9 px-3.5 rounded-lg border border-[var(--border)] dark:border-white/10 bg-[var(--surface)] dark:bg-transparent text-[13px] font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--surface-muted)] dark:hover:bg-[var(--surface)]/5 transition-colors disabled:opacity-40';
const btnPrimary =
  'inline-flex items-center gap-1.5 h-9 px-3.5 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium shadow-[0_1px_2px_rgba(16,24,40,0.08)] transition-colors disabled:opacity-40';
const btnDanger =
  'inline-flex items-center gap-1.5 h-9 px-3.5 rounded-lg border border-red-200 dark:border-red-900/50 text-[13px] font-medium text-[var(--danger)] dark:text-[var(--danger)] hover:bg-red-50 dark:hover:bg-red-900/10 transition-colors disabled:opacity-40';
const inputCls =
  'input input-bordered h-10 w-full rounded-lg border-[var(--border)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] text-sm focus:border-[var(--accent)] focus:outline-none';

function Badge({ tone, children }: { tone: 'ok' | 'warn' | 'bad' | 'muted'; children: React.ReactNode }) {
  const tones: Record<string, string> = {
    ok: 'bg-[var(--success-soft)] text-[var(--success-text)] dark:bg-[var(--success-soft)] dark:text-[var(--success)]',
    warn: 'bg-[var(--warning-soft)] text-[var(--warning-text)] dark:bg-[var(--warning-soft)] dark:text-[var(--warning)]',
    bad: 'bg-red-50 text-[var(--danger)] dark:bg-red-900/20 dark:text-[var(--danger)]',
    muted: 'bg-[var(--surface-muted)] text-[var(--text-secondary)] dark:bg-[var(--surface-muted)] dark:text-[var(--text-muted)]',
  };
  return (
    <span className={`inline-flex items-center rounded-md px-2 py-0.5 text-xs font-medium ${tones[tone]}`}>
      {children}
    </span>
  );
}

function CopyBtn({ text, onNotify }: { text: string; onNotify: ClientPanelProps['onNotify'] }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      title="Copy"
      aria-label="Copy"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text);
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        } catch {
          onNotify('Copy failed — select the text manually', 'error');
        }
      }}
      className="btn btn-ghost btn-xs h-10 w-10"
    >
      {done ? <Check aria-hidden="true" className="w-4 h-4 stroke-[1.5]" /> : <Copy aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />}
    </button>
  );
}

function Loading({ text = 'Loading…' }: { text?: string }) {
  return (
    <div className="flex items-center gap-2 py-6 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
      <RefreshCw aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5] animate-spin" />
      {text}
    </div>
  );
}

function Empty({ text }: { text: string }) {
  return (
    <div className="rounded-xl border border-dashed border-[var(--border-strong)] dark:border-white/15 px-4 py-10 text-center text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
      {text}
    </div>
  );
}

function DomainSelect({
  domains,
  value,
  onChange,
}: {
  domains: Domain[];
  value: string;
  onChange: (d: string) => void;
}) {
  return (
    <label className="flex items-center gap-2 text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
      Domain
      <select
        className="h-10 rounded-lg border border-[var(--border-strong)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] px-3 text-sm text-[var(--text)] dark:text-[var(--text)] focus:border-[var(--accent)] focus:outline-none disabled:opacity-40 w-full max-w-56"
        value={value}
        onChange={(e) => onChange(e.target.value)}
      >
        {domains.length === 0 && <option value="">No domains</option>}
        {domains.map((d) => (
          <option key={d.domain} value={d.domain}>
            {d.domain}
          </option>
        ))}
      </select>
    </label>
  );
}

/* --------------------------------------------------------- Dashboard */

interface DashboardData {
  mailbox_count?: number | null;
  mailbox_limit?: number | null;
  storage_used_mb?: number | null;
  storage_limit_mb?: number | null;
  storage_used_bytes?: number | null;
  storage_limit_bytes?: number | null;
  emails_sent_today?: number | null;
  daily_limit?: number | null;
  security_score_pct?: number | null;
  dns_verified?: boolean | null;
}

interface ActivityDay {
  day: string;
  sent: number;
  received: number;
}

function KpiCard({
  icon: Icon,
  tint,
  iconColor,
  label: lbl,
  value,
  sub,
  children,
}: {
  icon: React.ComponentType<{ className?: string }>;
  tint: string;
  iconColor: string;
  label: string;
  value: React.ReactNode;
  sub?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className={card}>
      <div className="flex items-start gap-3">
        <span className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-xl ${tint}`}>
          <Icon aria-hidden="true" className={`h-5 w-5 stroke-[1.5] ${iconColor}`} />
        </span>
        <div className="min-w-0">
          <div className={label}>{lbl}</div>
          <div className="mt-0.5 text-2xl font-semibold leading-8 tabular-nums text-[var(--text)] dark:text-[var(--text)]">
            {value}
          </div>
          {sub && <div className="mt-0.5 text-xs text-[var(--text-muted)] dark:text-[var(--text-muted)]">{sub}</div>}
        </div>
      </div>
      {children}
    </div>
  );
}

const DashboardSection: React.FC<{
  domains: Domain[];
  onNotify: ClientPanelProps['onNotify'];
  onNavigate: (s: Section) => void;
}> = ({ domains, onNotify, onNavigate }) => {
  const [data, setData] = useState<DashboardData | null>(null);
  const [loading, setLoading] = useState(true);
  const [counts, setCounts] = useState<Record<string, number | null>>({});
  const [activity, setActivity] = useState<ActivityDay[]>([]);
  const primary = domains[0]?.domain ?? '';

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setData(await apiFetch<DashboardData>('/client/dashboard'));
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setLoading(false);
    }
  }, [onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      const next: Record<string, number | null> = {};
      await Promise.all(
        domains.map(async (d) => {
          try {
            const r = await apiFetch<{ mailboxes?: unknown[] }>(
              `/client/domains/${enc(d.domain)}/mailboxes`
            );
            next[d.domain] = Array.isArray(r?.mailboxes) ? r.mailboxes.length : null;
          } catch {
            next[d.domain] = null;
          }
        })
      );
      if (!cancelled) setCounts(next);
    })();
    return () => {
      cancelled = true;
    };
  }, [domains]);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      if (!primary) return;
      try {
        const s = await apiFetch<{ days?: ActivityDay[] }>(
          `/client/domains/${enc(primary)}/stats`
        );
        if (!cancelled) setActivity(Array.isArray(s?.days) ? s.days.slice(-7) : []);
      } catch {
        if (!cancelled) setActivity([]);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [primary]);

  const usedBytes = data?.storage_used_bytes ?? (data?.storage_used_mb ?? 0) * 1024 * 1024;
  const limitBytes = data?.storage_limit_bytes ?? (data?.storage_limit_mb ?? 0) * 1024 * 1024;
  const pct = limitBytes > 0 ? Math.min(100, (usedBytes / limitBytes) * 100) : 0;
  const maxActivity = Math.max(1, ...activity.map((d) => Math.max(d.sent || 0, d.received || 0)));
  const dayLabel = (iso: string) => {
    const d = new Date(iso);
    return Number.isNaN(d.getTime()) ? '' : d.toLocaleDateString([], { weekday: 'short' });
  };

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h3 className="text-xl font-semibold tracking-tight text-[var(--text)] dark:text-[var(--text)]">Overview</h3>
          <p className="mt-1 text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            Usage, mail flow and status across your domains.
          </p>
        </div>
        <button onClick={() => void load()} className={btnGhost}>
          <RefreshCw aria-hidden="true" className={`h-4 w-4 stroke-[1.5] ${loading ? 'animate-spin' : ''}`} />
          Refresh
        </button>
      </div>

      {loading && !data ? (
        <Loading />
      ) : (
        <>
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
            <KpiCard
              icon={MailboxIcon}
              tint="bg-[var(--accent-soft)] dark:bg-[var(--accent)]"
              iconColor="text-[var(--accent)] dark:text-[var(--accent)]"
              label="Mailboxes"
              value={
                <>
                  {data?.mailbox_count ?? 0}
                  {data?.mailbox_limit ? (
                    <span className="text-base font-medium text-[var(--text-muted)]"> / {data.mailbox_limit}</span>
                  ) : null}
                </>
              }
              sub={domains.length === 1 ? 'on 1 domain' : `across ${domains.length} domains`}
            />
            <KpiCard
              icon={HardDrive}
              tint="bg-[var(--success-soft)] dark:bg-[var(--success-soft)]"
              iconColor="text-[var(--success-text)] dark:text-[var(--success)]"
              label="Storage used"
              value={fmtBytes(usedBytes)}
              sub={`of ${fmtBytes(limitBytes)} allocated`}
            >
              <div className="mt-3 flex items-center gap-2">
                <div className="h-2 flex-1 rounded-full bg-[var(--surface-muted)] dark:bg-[var(--surface)]/10">
                  <div
                    className="h-2 rounded-full bg-[var(--primary)]"
                    style={{ width: `${usedBytes > 0 ? Math.max(pct, 2) : 0}%` }}
                    role="progressbar"
                    aria-valuenow={Math.round(pct)}
                    aria-valuemin={0}
                    aria-valuemax={100}
                  />
                </div>
                <span className="text-xs font-medium text-[var(--text-muted)] dark:text-[var(--text-muted)]">{pct.toFixed(pct > 0 && pct < 1 ? 2 : 0)}%</span>
              </div>
              <button
                type="button"
                onClick={() => onNavigate('mailboxes')}
                className="mt-2 text-[13px] font-medium text-[var(--accent)] hover:underline"
              >
                View mailbox usage
              </button>
            </KpiCard>
            <KpiCard
              icon={Send}
              tint="bg-[var(--warning-soft)] dark:bg-[var(--warning-soft)]"
              iconColor="text-[var(--warning-text)] dark:text-[var(--warning)]"
              label="Emails sent today"
              value={data?.emails_sent_today ?? '—'}
              sub={data?.daily_limit ? `Daily limit ${data.daily_limit}` : 'No daily limit set'}
            />
            <KpiCard
              icon={ShieldCheck}
              tint="bg-[var(--success-soft)] dark:bg-[var(--success-soft)]"
              iconColor="text-[var(--success-text)] dark:text-[var(--success)]"
              label="Security score"
              value={data?.security_score_pct != null ? `${data.security_score_pct}%` : '—'}
              sub={data?.dns_verified ? 'DNS verified for your domains' : 'DNS verification pending'}
            />
          </div>

          <div className={card}>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <h4 className="text-sm font-semibold text-[var(--text)] dark:text-[var(--text)]">Mail activity</h4>
                <p className="mt-0.5 text-xs text-[var(--text-muted)] dark:text-[var(--text-muted)]">
                  Last 7 days{primary ? ` · ${primary}` : ''}
                </p>
              </div>
              <div className="flex items-center gap-4 text-xs text-[var(--text-muted)] dark:text-[var(--text-muted)]">
                <span className="flex items-center gap-1.5">
                  <span className="h-2.5 w-2.5 rounded-sm bg-[var(--primary)]" /> Sent
                </span>
                <span className="flex items-center gap-1.5">
                  <span className="h-2.5 w-2.5 rounded-sm bg-[var(--accent)]" /> Received
                </span>
              </div>
            </div>
            {activity.length === 0 ? (
              <Empty text="No mail activity recorded yet." />
            ) : (
              <div className="mt-5 flex h-36 items-end gap-2 sm:gap-3">
                {activity.map((d) => (
                  <div key={d.day} className="flex flex-1 flex-col items-center gap-2">
                    <div className="flex h-28 w-full items-end justify-center gap-1">
                      <div
                        className="w-3.5 rounded-t-md bg-[var(--primary)] sm:w-4"
                        style={{ height: `${Math.max(3, ((d.sent || 0) / maxActivity) * 100)}%` }}
                        title={`Sent: ${d.sent || 0}`}
                      />
                      <div
                        className="w-3.5 rounded-t-md bg-[var(--accent)] sm:w-4"
                        style={{ height: `${Math.max(3, ((d.received || 0) / maxActivity) * 100)}%` }}
                        title={`Received: ${d.received || 0}`}
                      />
                    </div>
                    <span className="text-[11px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">{dayLabel(d.day)}</span>
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className={card}>
            <div className="flex items-center justify-between">
              <h4 className="text-sm font-semibold text-[var(--text)] dark:text-[var(--text)]">Your domains</h4>
              <span className="text-xs text-[var(--text-muted)] dark:text-[var(--text-muted)]">{domains.length} total</span>
            </div>
            {domains.length === 0 ? (
              <Empty text="No domains yet. Domains appear here once they are added to the workspace." />
            ) : (
              <div className="mt-3 divide-y divide-[var(--surface-muted)] dark:divide-white/5">
                {domains.map((d) => (
                  <div key={d.domain} className="flex flex-wrap items-center gap-3 py-3.5">
                    <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-[var(--accent-soft)] dark:bg-[var(--accent)]">
                      <Globe aria-hidden="true" className="h-5 w-5 stroke-[1.5] text-[var(--accent)] dark:text-[var(--accent)]" />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm font-medium text-[var(--text)] dark:text-[var(--text)]" title={d.domain}>{d.domain}</div>
                      <div className="mt-0.5 text-xs text-[var(--text-muted)] dark:text-[var(--text-muted)]">
                        {counts[d.domain] == null ? '—' : counts[d.domain]} mailbox
                        {counts[d.domain] === 1 ? '' : 'es'}
                        {d.maxMailboxes ? ` of ${d.maxMailboxes}` : ''} · {fmtMb(d.diskQuotaMb)} storage
                      </div>
                    </div>
                    {d.isActive ? <Badge tone="ok">Active</Badge> : <Badge tone="bad">Suspended</Badge>}
                    {data?.dns_verified ? (
                      <Badge tone="ok">DNS verified</Badge>
                    ) : data?.dns_verified === false ? (
                      <Badge tone="warn">DNS pending</Badge>
                    ) : (
                      <Badge tone="muted">DNS unknown</Badge>
                    )}
                    <div className="flex flex-wrap gap-2">
                      <button onClick={() => onNavigate('mailboxes')} className={btnGhost}>
                        Mailboxes
                      </button>
                      <button onClick={() => onNavigate('aliases')} className={btnGhost}>
                        Aliases
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </>
      )}
    </div>
  );
};

/* --------------------------------------------------------- Mailboxes */

const MailboxSection: React.FC<{
  domains: Domain[];
  onNotify: ClientPanelProps['onNotify'];
}> = ({ domains, onNotify }) => {
  const [domain, setDomain] = useState(domains[0]?.domain ?? '');
  const [rows, setRows] = useState<ClientMailbox[]>([]);
  const pager = usePagination(rows);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  // One form doubles as create (F-080) and edit display name / quota.
  const [editing, setEditing] = useState<ClientMailbox | null>(null);
  const [prefix, setPrefix] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [password, setPassword] = useState('');
  const [quotaMb, setQuotaMb] = useState('5120');
  const [resetId, setResetId] = useState<string | null>(null);
  const [newPassword, setNewPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [showNewPassword, setShowNewPassword] = useState(false);
  const generatePassword = () => {
    const chars = 'abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789!@#$%';
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    return Array.from(bytes, (b) => chars[b % chars.length]).join('');
  };
  const [confirmDelete, setConfirmDelete] = useState<ClientMailbox | null>(null);

  useEffect(() => {
    if (domains.length > 0 && !domains.some((d) => d.domain === domain)) {
      setDomain(domains[0].domain);
    }
  }, [domains, domain]);

  const load = useCallback(async () => {
    if (!domain) return;
    setLoading(true);
    try {
      const r = await apiFetch<{ mailboxes?: ClientMailbox[] }>(`/client/domains/${enc(domain)}/mailboxes`);
      setRows(Array.isArray(r?.mailboxes) ? r.mailboxes : []);
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setLoading(false);
    }
  }, [domain, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const startEdit = (m: ClientMailbox) => {
    setEditing(m);
    setDisplayName(m.display_name ?? '');
    setQuotaMb(String(m.quota_limit_mb ?? 5120));
    setPassword('');
    setPrefix('');
  };

  const resetForm = () => {
    setEditing(null);
    setPrefix('');
    setDisplayName('');
    setPassword('');
    setQuotaMb('5120');
  };

  const submit = async () => {
    setBusy(true);
    try {
      if (editing) {
        await apiFetch(`/client/mailboxes/${enc(editing.id)}`, {
          method: 'PUT',
          body: { display_name: displayName, quota_mb: Number(quotaMb) || 5120 },
        });
        onNotify('Mailbox updated', 'success');
      } else {
        if (!prefix.trim()) {
          onNotify('Enter a mailbox prefix', 'error');
          setBusy(false);
          return;
        }
        await apiFetch(`/client/domains/${enc(domain)}/mailboxes`, {
          method: 'POST',
          body: {
            email: `${prefix.trim()}@${domain}`,
            display_name: displayName || undefined,
            password: password || undefined,
            quota_mb: Number(quotaMb) || 5120,
          },
        });
        onNotify('Mailbox created', 'success');
      }
      resetForm();
      await load();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const doResetPassword = async (m: ClientMailbox) => {
    if (!newPassword) {
      onNotify('Enter a new password', 'error');
      return;
    }
    setBusy(true);
    try {
      await apiFetch(`/client/mailboxes/${enc(m.id)}/password`, {
        method: 'PUT',
        body: { password: newPassword },
      });
      onNotify(`Password reset for ${m.email}`, 'success');
      setResetId(null);
      setNewPassword('');
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const doDelete = async (m: ClientMailbox) => {
    setConfirmDelete(m);
  };

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-xl font-semibold tracking-tight text-[var(--text)] dark:text-[var(--text)]">Mailboxes</h3>
          <p className="mt-1 text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            Create, edit and remove mailboxes on your domains. The workspace
            owner mailbox cannot be deleted here, so the owner is never locked out.
          </p>
        </div>
        <DomainSelect domains={domains} value={domain} onChange={setDomain} />
      </div>

      <form className={card} onSubmit={(e) => { e.preventDefault(); void submit(); }}>
        <h4
          className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] truncate"
          title={editing ? `Edit ${editing.email}` : 'Create mailbox'}
        >
          {editing ? `Edit ${editing.email}` : 'Create mailbox'}
        </h4>
        <div className="mt-3 grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
          {!editing && (
            <label className="form-control" htmlFor="mb-prefix">
              <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Prefix</span>
              <input className={inputCls} value={prefix} id="mb-prefix" name="mb-prefix" onChange={(e) => setPrefix(e.target.value)} placeholder="alice" />
            </label>
          )}
          {!editing && (
            <label className="form-control">
              <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Domain</span>
              <input className={`${inputCls} opacity-70`} value={domain} readOnly />
            </label>
          )}
          <label className="form-control" htmlFor="mb-display-name">
            <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Display name</span>
            <input className={inputCls} value={displayName} id="mb-display-name" name="mb-display-name" onChange={(e) => setDisplayName(e.target.value)} placeholder="Alice Anderson" />
          </label>
          {!editing && (
            <label className="form-control" htmlFor="mb-password">
              <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Password</span>
              <span className="flex gap-2">
                <input id="mb-password" name="mb-password"
                  type={showPassword ? 'text' : 'password'}
                  className={inputCls}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Must satisfy the domain policy"
                />
                <button type="button" className={btnGhost} onClick={() => setShowPassword(!showPassword)}>
                  {showPassword ? 'Hide' : 'Show'}
                </button>
                <button
                  type="button"
                  className={btnGhost}
                  onClick={() => { setPassword(generatePassword()); setShowPassword(true); }}
                >
                  Generate
                </button>
              </span>
            </label>
          )}
          <label className="form-control" htmlFor="mb-quota">
            <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Quota (MB)</span>
            <input type="number" id="mb-quota" name="mb-quota" min={64} className={inputCls} value={quotaMb} onChange={(e) => setQuotaMb(e.target.value)} />
          </label>
        </div>
        <div className="mt-3 flex items-center gap-2">
          <button type="submit" disabled={busy || !domain} className={btnPrimary}>
            {editing ? <Check aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" /> : <Plus aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />}
            {editing ? 'Save changes' : 'Create mailbox'}
          </button>
          {editing && (
            <button type="button" onClick={resetForm} className={btnGhost}>
              Cancel
            </button>
          )}
        </div>
      </form>

      <div className="rounded-xl border border-[var(--border)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] shadow-[0_1px_2px_rgba(16,24,40,0.05)] overflow-x-auto">
        <table className="w-full text-sm [&_thead_th]:bg-[var(--surface-muted)] [&_thead_th]:dark:bg-[var(--surface)]/5 [&_thead_th]:px-5 [&_thead_th]:py-3 [&_thead_th]:text-[11px] [&_thead_th]:font-semibold [&_thead_th]:uppercase [&_thead_th]:tracking-wide [&_thead_th]:text-[var(--text-muted)] [&_thead_th:not(.text-right)]:text-left [&_tbody_td]:px-5 [&_tbody_td]:py-3.5 [&_tbody_tr]:border-t [&_tbody_tr]:border-[var(--border)] [&_tbody_tr]:dark:border-white/5 [&_tbody_tr]:transition-colors [&_tbody_tr:hover]:bg-[var(--surface-muted)] [&_tbody_tr:hover]:dark:bg-[var(--surface)]/5">
          <thead>
            <tr className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
              <th>Address</th>
              <th className="hidden sm:table-cell">Display name</th>
              <th className="hidden sm:table-cell">Storage used / allocated</th>
              <th className="hidden sm:table-cell">Status</th>
              <th className="hidden sm:table-cell">2FA</th>
              <th className="text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            {loading && rows.length === 0 && (
              <tr>
                <td colSpan={6}>
                  <Loading />
                </td>
              </tr>
            )}
            {!loading && rows.length === 0 && (
              <tr>
                <td colSpan={6}>
                  <Empty text={domain ? `No mailboxes on ${domain} yet.` : 'Select a domain.'} />
                </td>
              </tr>
            )}
            {pager.pageItems.map((m) => (
              <React.Fragment key={m.id}>
                <tr className="text-sm text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                  <td className="text-[13px] text-[var(--text)] dark:text-[var(--text)] break-all">{m.email}</td>
                  <td className="hidden sm:table-cell break-all">{m.display_name || '—'}</td>
                  <td className="hidden sm:table-cell tabular-nums">
                    {fmtBytes(m.quota_used_bytes ?? (m.quota_used_mb ?? 0) * 1024 * 1024)} used
                    {' / '}
                    {fmtMb(m.quota_limit_mb)} allocated
                  </td>
                  <td className="hidden sm:table-cell">
                    {m.is_suspended ? (
                      <Badge tone="bad">Suspended</Badge>
                    ) : m.is_active ? (
                      <Badge tone="ok">Active</Badge>
                    ) : (
                      <Badge tone="muted">Disabled</Badge>
                    )}
                  </td>
                  <td className="hidden sm:table-cell">{m.totp_enabled ? <Badge tone="ok">On</Badge> : <Badge tone="muted">Off</Badge>}</td>
                  <td className="text-right">
                    <div className="inline-flex flex-wrap items-center gap-1">
                      <button onClick={() => startEdit(m)} className="btn btn-ghost btn-xs h-10 w-10" title="Edit" aria-label="Edit">
                        <Pencil aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                      </button>
                      <button
                        onClick={() => {
                          setResetId(resetId === m.id ? null : m.id);
                          setNewPassword('');
                        }}
                        className="btn btn-ghost btn-xs h-10 w-10"
                        title="Reset password" aria-label="Reset password"
                      >
                        <KeyRound aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                      </button>
                      <button onClick={() => void doDelete(m)} className="btn btn-ghost btn-xs h-10 w-10 text-[var(--danger)] dark:text-[var(--danger)]" title="Delete" aria-label="Delete">
                        <Trash2 className="w-4 h-4 stroke-[1.5]" />
                      </button>
                    </div>
                  </td>
                </tr>
                {resetId === m.id && (
                  <tr>
                    <td colSpan={6} className="bg-[#F8F9FA] dark:bg-[#26282A]">
                      <div className="flex flex-wrap items-center gap-2 py-1">
                        <span className="min-w-0 text-xs break-all text-[var(--text-secondary)] dark:text-[var(--text-muted)]">New password for {m.email}:</span>
                        <input
                          type={showNewPassword ? 'text' : 'password'}
                          aria-label={`New password for ${m.email}`}
                          className={`${inputCls} max-w-xs`}
                          value={newPassword}
                          onChange={(e) => setNewPassword(e.target.value)}
                          placeholder="Must satisfy the domain policy"
                        />
                        <button type="button" className={btnGhost} onClick={() => setShowNewPassword(!showNewPassword)}>
                          {showNewPassword ? 'Hide' : 'Show'}
                        </button>
                        <button
                          type="button"
                          className={btnGhost}
                          onClick={() => { setNewPassword(generatePassword()); setShowNewPassword(true); }}
                        >
                          Generate
                        </button>
                        <button onClick={() => void doResetPassword(m)} disabled={busy} className={btnPrimary}>
                          <Check aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                          Save password
                        </button>
                        <button onClick={() => setResetId(null)} className={btnGhost}>
                          <X aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                          Cancel
                        </button>
                      </div>
                    </td>
                  </tr>
                )}
              </React.Fragment>
            ))}
          </tbody>
         </table>
      </div>
      <TablePager pager={pager} label="Mailboxes" />

      <ConfirmDialog
        open={confirmDelete !== null}
        message={`Delete mailbox ${confirmDelete?.email}? This cannot be undone.`}
        actionText="Delete"
        onConfirm={async () => {
          const m = confirmDelete;
          setConfirmDelete(null);
          if (!m) return;
          setBusy(true);
          try {
            await apiFetch(`/client/mailboxes/${enc(m.id)}`, { method: 'DELETE' });
            onNotify(`Mailbox ${m.email} deleted`, 'success');
            await load();
          } catch (e) {
            onNotify(errMsg(e), 'error');
          } finally {
            setBusy(false);
          }
        }}
        onCancel={() => setConfirmDelete(null)}
      />
    </div>
  );
};

/* ----------------------------------------------------------- Aliases */

const AliasSection: React.FC<{
  domains: Domain[];
  onNotify: ClientPanelProps['onNotify'];
}> = ({ domains, onNotify }) => {
  const [domain, setDomain] = useState(domains[0]?.domain ?? '');
  const [rows, setRows] = useState<ClientAlias[]>([]);
  const pager = usePagination(rows);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<ClientAlias | null>(null);
  const [prefix, setPrefix] = useState('');
  const [targets, setTargets] = useState('');
  const [confirmDelete, setConfirmDelete] = useState<ClientAlias | null>(null);

  useEffect(() => {
    if (domains.length > 0 && !domains.some((d) => d.domain === domain)) {
      setDomain(domains[0].domain);
    }
  }, [domains, domain]);

  // The list endpoint returns every alias in state; keep only the selected
  // domain's rows so the table matches the selector.
  const load = useCallback(async () => {
    if (!domain) return;
    setLoading(true);
    try {
      const r = await apiFetch<{ aliases?: ClientAlias[] }>(`/client/domains/${enc(domain)}/aliases`);
      const all = Array.isArray(r?.aliases) ? r.aliases : [];
      setRows(all.filter((a) => (a.source_email ?? '').toLowerCase().endsWith(`@${domain.toLowerCase()}`)));
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setLoading(false);
    }
  }, [domain, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const startEdit = (a: ClientAlias) => {
    setEditing(a);
    setPrefix((a.source_email ?? '').split('@')[0] ?? '');
    setTargets((a.destinations ?? [a.destination_email ?? '']).join(', '));
  };

  const resetForm = () => {
    setEditing(null);
    setPrefix('');
    setTargets('');
  };

  const submit = async () => {
    const list = targets.split(',').map((s) => s.trim()).filter(Boolean);
    if (!prefix.trim() || list.length === 0) {
      onNotify('Enter an alias prefix and at least one target', 'error');
      return;
    }
    setBusy(true);
    try {
      const source = `${prefix.trim()}@${domain}`;
      if (editing) {
        // No PUT alias endpoint in the API: edit = delete + recreate.
        await apiFetch(`/client/aliases/${enc(editing.id)}`, { method: 'DELETE' });
      }
      await apiFetch(`/client/domains/${enc(domain)}/aliases`, {
        method: 'POST',
        body: { source, destination: list[0], destinations: list },
      });
      onNotify(editing ? 'Alias updated' : 'Alias created', 'success');
      resetForm();
      await load();
    } catch (e) {
      onNotify(errMsg(e), 'error');
      await load(); // re-sync if the delete half of an edit succeeded
    } finally {
      setBusy(false);
    }
  };

  const doDelete = async (a: ClientAlias) => {
    setConfirmDelete(a);
  };

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-xl font-semibold tracking-tight text-[var(--text)] dark:text-[var(--text)]">Aliases</h3>
          <p className="mt-1 text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            Forward one address to one or more mailboxes. Aliases do not consume mailbox slots.
          </p>
        </div>
        <DomainSelect domains={domains} value={domain} onChange={setDomain} />
      </div>

      <form className={card} onSubmit={(e) => { e.preventDefault(); void submit(); }}>
        <h4
          className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] truncate"
          title={editing ? `Edit ${editing.source_email}` : 'Create alias'}
        >
          {editing ? `Edit ${editing.source_email}` : 'Create alias'}
        </h4>
        <div className="mt-3 grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label className="form-control" htmlFor="alias-prefix">
            <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Alias prefix</span>
            <input className={inputCls} value={prefix} id="alias-prefix" name="alias-prefix" onChange={(e) => setPrefix(e.target.value)} placeholder="sales" />
          </label>
          <label className="form-control" htmlFor="alias-targets">
            <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Targets (comma-separated)</span>
            <input className={inputCls} value={targets} id="alias-targets" name="alias-targets" onChange={(e) => setTargets(e.target.value)} placeholder="alice@domain, bob@domain" />
          </label>
        </div>
        <div className="mt-3 flex items-center gap-2">
          <button type="submit" disabled={busy || !domain} className={btnPrimary}>
            {editing ? <Check aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" /> : <Plus aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />}
            {editing ? 'Save targets' : 'Create alias'}
          </button>
          {editing && (
            <button type="button" onClick={resetForm} className={btnGhost}>
              Cancel
            </button>
          )}
        </div>
      </form>

      <div className="rounded-xl border border-[var(--border)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] shadow-[0_1px_2px_rgba(16,24,40,0.05)] overflow-x-auto">
        <table className="w-full text-sm [&_thead_th]:bg-[var(--surface-muted)] [&_thead_th]:dark:bg-[var(--surface)]/5 [&_thead_th]:px-5 [&_thead_th]:py-3 [&_thead_th]:text-[11px] [&_thead_th]:font-semibold [&_thead_th]:uppercase [&_thead_th]:tracking-wide [&_thead_th]:text-[var(--text-muted)] [&_thead_th:not(.text-right)]:text-left [&_tbody_td]:px-5 [&_tbody_td]:py-3.5 [&_tbody_tr]:border-t [&_tbody_tr]:border-[var(--border)] [&_tbody_tr]:dark:border-white/5 [&_tbody_tr]:transition-colors [&_tbody_tr:hover]:bg-[var(--surface-muted)] [&_tbody_tr:hover]:dark:bg-[var(--surface)]/5">
          <thead>
            <tr className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
              <th>Alias</th>
              <th className="hidden sm:table-cell">Targets</th>
              <th className="hidden sm:table-cell">Created</th>
              <th className="text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            {loading && rows.length === 0 && (
              <tr>
                <td colSpan={4}>
                  <Loading />
                </td>
              </tr>
            )}
            {!loading && rows.length === 0 && (
              <tr>
                <td colSpan={4}>
                  <Empty text={domain ? `No aliases on ${domain} yet.` : 'Select a domain.'} />
                </td>
              </tr>
            )}
            {pager.pageItems.map((a) => (
              <tr key={a.id} className="text-sm text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                <td className="text-[13px] text-[var(--text)] dark:text-[var(--text)] break-all">{a.source_email}</td>
                <td className="hidden sm:table-cell text-[13px] break-all">
                  {(a.destinations && a.destinations.length > 0 ? a.destinations : [a.destination_email]).join(', ')}
                </td>
                <td className="hidden sm:table-cell text-xs">{fmtWhen(a.created_at)}</td>
                <td className="text-right">
                  <div className="inline-flex flex-wrap items-center gap-1">
                    <button onClick={() => startEdit(a)} className="btn btn-ghost btn-xs h-10 w-10" title="Edit targets" aria-label="Edit targets">
                      <Pencil aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                    </button>
                    <button onClick={() => void doDelete(a)} className="btn btn-ghost btn-xs h-10 w-10 text-[var(--danger)] dark:text-[var(--danger)]" title="Delete" aria-label="Delete">
                      <Trash2 className="w-4 h-4 stroke-[1.5]" />
                      </button>
                    </div>
                   </td>
                 </tr>
            ))}
           </tbody>
         </table>
       </div>
      <TablePager pager={pager} label="Aliases" />

      <ConfirmDialog
        open={confirmDelete !== null}
        message={`Delete alias ${confirmDelete?.source_email}?`}
        actionText="Delete"
        onConfirm={async () => {
          const a = confirmDelete;
          setConfirmDelete(null);
          if (!a) return;
          setBusy(true);
          try {
            await apiFetch(`/client/aliases/${enc(a.id)}`, { method: 'DELETE' });
            onNotify(`Alias ${a.source_email} deleted`, 'success');
            await load();
          } catch (e) {
            onNotify(errMsg(e), 'error');
          } finally {
            setBusy(false);
          }
        }}
        onCancel={() => setConfirmDelete(null)}
      />
    </div>
  );
};

/* ---------------------------------------------- Distribution lists */

const ListSection: React.FC<{
  domains: Domain[];
  onNotify: ClientPanelProps['onNotify'];
}> = ({ domains, onNotify }) => {
  const [domain, setDomain] = useState(domains[0]?.domain ?? '');
  const [rows, setRows] = useState<DistributionList[]>([]);
  const pager = usePagination(rows);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<DistributionList | null>(null);
  const [prefix, setPrefix] = useState('');
  const [name, setName] = useState('');
  const [members, setMembers] = useState('');
  const [postPolicy, setPostPolicy] = useState('members');
  const [confirmDelete, setConfirmDelete] = useState<DistributionList | null>(null);

  useEffect(() => {
    if (domains.length > 0 && !domains.some((d) => d.domain === domain)) {
      setDomain(domains[0].domain);
    }
  }, [domains, domain]);

  // GET returns a bare JSON array (no {lists} wrapper).
  const load = useCallback(async () => {
    if (!domain) return;
    setLoading(true);
    try {
      const r = await apiFetch<DistributionList[] | { lists?: DistributionList[] }>(`/client/domains/${enc(domain)}/lists`);
      setRows(Array.isArray(r) ? r : Array.isArray(r?.lists) ? r.lists : []);
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setLoading(false);
    }
  }, [domain, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const startEdit = (l: DistributionList) => {
    setEditing(l);
    setPrefix((l.address ?? '').split('@')[0] ?? '');
    setName(l.name ?? '');
    setMembers((l.members ?? []).join('\n'));
    setPostPolicy(l.post_policy ?? 'members');
  };

  const resetForm = () => {
    setEditing(null);
    setPrefix('');
    setName('');
    setMembers('');
    setPostPolicy('members');
  };

  const submit = async () => {
    if (!name.trim()) {
      onNotify('Enter a list name', 'error');
      return;
    }
    const memberList = members.split('\n').map((s) => s.trim()).filter(Boolean);
    setBusy(true);
    try {
      if (editing) {
        await apiFetch(`/client/lists/${enc(editing.id)}`, {
          method: 'PATCH',
          body: { name: name.trim(), members: memberList, post_policy: postPolicy },
        });
        onNotify('List updated', 'success');
      } else {
        if (!prefix.trim()) {
          onNotify('Enter a list address prefix', 'error');
          setBusy(false);
          return;
        }
        await apiFetch(`/client/domains/${enc(domain)}/lists`, {
          method: 'POST',
          body: { address_prefix: prefix.trim(), name: name.trim(), members: memberList, post_policy: postPolicy },
        });
        onNotify('List created', 'success');
      }
      resetForm();
      await load();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const doDelete = async (l: DistributionList) => {
    setConfirmDelete(l);
  };

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-xl font-semibold tracking-tight text-[var(--text)] dark:text-[var(--text)]">Distribution lists</h3>
          <p className="mt-1 text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            Team addresses that forward to one or more members.
          </p>
        </div>
        <DomainSelect domains={domains} value={domain} onChange={setDomain} />
      </div>

      <form className={card} onSubmit={(e) => { e.preventDefault(); void submit(); }}>
        <h4
          className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] truncate"
          title={editing ? `Edit ${editing.address}` : 'Create list'}
        >
          {editing ? `Edit ${editing.address}` : 'Create list'}
        </h4>
        <div className="mt-3 grid grid-cols-1 lg:grid-cols-3 gap-3">
          {!editing && (
            <label className="form-control" htmlFor="list-prefix">
              <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Address prefix</span>
              <input className={inputCls} value={prefix} id="list-prefix" name="list-prefix" onChange={(e) => setPrefix(e.target.value)} placeholder="team" />
              <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] mt-1">
                Will be {prefix || 'team'}@{domain || 'your-domain'}
              </span>
            </label>
          )}
          <label className="form-control" htmlFor="list-name">
            <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Name</span>
            <input className={inputCls} value={name} id="list-name" name="list-name" onChange={(e) => setName(e.target.value)} placeholder="Engineering team" />
          </label>
          <label className="form-control" htmlFor="list-post-policy">
            <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Who can post</span>
            <select id="list-post-policy" name="list-post-policy" className="h-10 rounded-lg border border-[var(--border-strong)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] px-3 text-sm text-[var(--text)] dark:text-[var(--text)] focus:border-[var(--accent)] focus:outline-none disabled:opacity-40 w-full" value={postPolicy} onChange={(e) => setPostPolicy(e.target.value)}>
              <option value="members">Members only</option>
              <option value="anyone">Anyone</option>
              <option value="moderated">Moderated</option>
            </select>
          </label>
          <label className="form-control lg:col-span-3" htmlFor="list-members">
            <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Members (one email per line)</span>
            <textarea id="list-members" name="list-members"
              className="textarea textarea-bordered w-full text-sm font-mono"
              rows={4}
              value={members}
              onChange={(e) => setMembers(e.target.value)}
              placeholder={'alice@domain\nbob@domain\nexternal@example.org'}
            />
          </label>
        </div>
        <div className="mt-3 flex items-center gap-2">
          <button type="submit" disabled={busy || !domain} className={btnPrimary}>
            {editing ? <Check aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" /> : <Plus aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />}
            {editing ? 'Save changes' : 'Create list'}
          </button>
          {editing && (
            <button type="button" onClick={resetForm} className={btnGhost}>
              Cancel
            </button>
          )}
        </div>
      </form>

      <div className="rounded-xl border border-[var(--border)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] shadow-[0_1px_2px_rgba(16,24,40,0.05)] overflow-x-auto">
        <table className="w-full text-sm [&_thead_th]:bg-[var(--surface-muted)] [&_thead_th]:dark:bg-[var(--surface)]/5 [&_thead_th]:px-5 [&_thead_th]:py-3 [&_thead_th]:text-[11px] [&_thead_th]:font-semibold [&_thead_th]:uppercase [&_thead_th]:tracking-wide [&_thead_th]:text-[var(--text-muted)] [&_thead_th:not(.text-right)]:text-left [&_tbody_td]:px-5 [&_tbody_td]:py-3.5 [&_tbody_tr]:border-t [&_tbody_tr]:border-[var(--border)] [&_tbody_tr]:dark:border-white/5 [&_tbody_tr]:transition-colors [&_tbody_tr:hover]:bg-[var(--surface-muted)] [&_tbody_tr:hover]:dark:bg-[var(--surface)]/5">
          <thead>
            <tr className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
              <th>Address</th>
              <th className="hidden sm:table-cell">Name</th>
              <th className="hidden sm:table-cell">Members</th>
              <th className="hidden sm:table-cell">Post policy</th>
              <th className="text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            {loading && rows.length === 0 && (
              <tr>
                <td colSpan={5}>
                  <Loading />
                </td>
              </tr>
            )}
            {!loading && rows.length === 0 && (
              <tr>
                <td colSpan={5}>
                  <Empty text={domain ? `No distribution lists on ${domain} yet.` : 'Select a domain.'} />
                </td>
              </tr>
            )}
            {pager.pageItems.map((l) => (
              <tr key={l.id} className="text-sm text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                <td className="text-[13px] text-[var(--text)] dark:text-[var(--text)] break-all">{l.address}</td>
                <td className="hidden sm:table-cell break-all">{l.name || '—'}</td>
                <td className="hidden sm:table-cell tabular-nums">{(l.members ?? []).length}</td>
                <td className="hidden sm:table-cell">
                  <Badge tone="muted">{l.post_policy || 'members'}</Badge>
                </td>
                <td className="text-right">
                  <div className="inline-flex flex-wrap items-center gap-1">
                    <button onClick={() => startEdit(l)} className="btn btn-ghost btn-xs h-10 w-10" title="Edit" aria-label="Edit">
                      <Pencil aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                    </button>
                    <button onClick={() => void doDelete(l)} className="btn btn-ghost btn-xs h-10 w-10 text-[var(--danger)] dark:text-[var(--danger)]" title="Delete" aria-label="Delete">
                      <Trash2 className="w-4 h-4 stroke-[1.5]" />
                    </button>
                  </div>
                </td>
              </tr>
            ))}
           </tbody>
         </table>
       </div>
      <TablePager pager={pager} label="Distribution lists" />

      <ConfirmDialog
        open={confirmDelete !== null}
        message={`Delete distribution list ${confirmDelete?.address}? This cannot be undone.`}
        actionText="Delete"
        onConfirm={async () => {
          const l = confirmDelete;
          setConfirmDelete(null);
          if (!l) return;
          setBusy(true);
          try {
            await apiFetch(`/client/lists/${enc(l.id)}`, { method: 'DELETE' });
            onNotify(`List ${l.address} deleted`, 'success');
            await load();
          } catch (e) {
            onNotify(errMsg(e), 'error');
          } finally {
            setBusy(false);
          }
        }}
        onCancel={() => setConfirmDelete(null)}
      />
    </div>
  );
};

/* --------------------------------------------------- Domain settings */

const SettingsSection: React.FC<{
  domains: Domain[];
  onNotify: ClientPanelProps['onNotify'];
}> = ({ domains, onNotify }) => {
  const [domain, setDomain] = useState(domains[0]?.domain ?? '');
  const [policy, setPolicy] = useState<PasswordPolicy | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [minLength, setMinLength] = useState('10');
  const [reqUpper, setReqUpper] = useState(false);
  const [reqNumber, setReqNumber] = useState(false);
  const [reqSpecial, setReqSpecial] = useState(false);
  const [expiry, setExpiry] = useState('0');

  useEffect(() => {
    if (domains.length > 0 && !domains.some((d) => d.domain === domain)) {
      setDomain(domains[0].domain);
    }
  }, [domains, domain]);

  const load = useCallback(async () => {
    if (!domain) return;
    setLoading(true);
    try {
      const p = await apiFetch<PasswordPolicy>(`/client/domains/${enc(domain)}/password-policy`);
      setPolicy(p ?? null);
      setMinLength(String(p?.min_length ?? 10));
      setReqUpper(Boolean(p?.require_upper));
      setReqNumber(Boolean(p?.require_number));
      setReqSpecial(Boolean(p?.require_special));
      setExpiry(String(p?.expiry_days ?? 0));
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setLoading(false);
    }
  }, [domain, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async () => {
    const ml = Math.min(32, Math.max(8, Number(minLength) || 8));
    setBusy(true);
    try {
      await apiFetch(`/client/domains/${enc(domain)}/password-policy`, {
        method: 'PUT',
        body: {
          min_length: ml,
          require_upper: reqUpper,
          require_number: reqNumber,
          require_special: reqSpecial,
          expiry_days: Number(expiry) || 0,
        },
      });
      onNotify('Password policy saved', 'success');
      await load();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-xl font-semibold tracking-tight text-[var(--text)] dark:text-[var(--text)]">Domain settings</h3>
          <p className="mt-1 text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            Password rules and DNS status for your domain.
          </p>
        </div>
        <DomainSelect domains={domains} value={domain} onChange={setDomain} />
      </div>

      <form className={card} onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">Password policy</h4>
        <p className="mt-0.5 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
          Applied when mailboxes on <span className="font-medium">{domain || 'your domain'}</span> are created and when
          passwords are changed.
        </p>
        {loading && !policy ? (
          <Loading />
        ) : (
          <>
            <div className="mt-3 grid grid-cols-1 sm:grid-cols-2 gap-4">
              <label className="form-control">
                <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Minimum length (8–32)</span>
                <input
                  type="number"
                  min={8}
                  max={32}
                  className={`${inputCls} max-w-32`}
                  value={minLength}
                  onChange={(e) => setMinLength(e.target.value)}
                />
              </label>
              <label className="form-control">
                <span className="label-text text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Password expiry</span>
                <select className="h-10 rounded-lg border border-[var(--border-strong)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] px-3 text-sm text-[var(--text)] dark:text-[var(--text)] focus:border-[var(--accent)] focus:outline-none disabled:opacity-40 w-full max-w-48" value={expiry} onChange={(e) => setExpiry(e.target.value)}>
                  <option value="0">Never expires</option>
                  <option value="30">Every 30 days</option>
                  <option value="60">Every 60 days</option>
                  <option value="90">Every 90 days</option>
                </select>
              </label>
            </div>
            <div className="mt-3 flex flex-col gap-2 text-sm text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              <label className="flex items-center gap-2">
                <input type="checkbox" className="h-4 w-4 shrink-0 rounded accent-[var(--accent)]" checked={reqUpper} onChange={(e) => setReqUpper(e.target.checked)} />
                Require an uppercase letter
              </label>
              <label className="flex items-center gap-2">
                <input type="checkbox" className="h-4 w-4 shrink-0 rounded accent-[var(--accent)]" checked={reqNumber} onChange={(e) => setReqNumber(e.target.checked)} />
                Require a number
              </label>
              <label className="flex items-center gap-2">
                <input type="checkbox" className="h-4 w-4 shrink-0 rounded accent-[var(--accent)]" checked={reqSpecial} onChange={(e) => setReqSpecial(e.target.checked)} />
                Require a special character
              </label>
            </div>
            <button type="submit" disabled={busy || !domain} className={`${btnPrimary} mt-4`}>
              <Check aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              Save policy
            </button>
          </>
        )}
      </form>

      <div className={card}>
        <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">DNS setup &amp; verification</h4>
        <p className="mt-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] leading-relaxed">
          DNS records for your domains — MX, SPF, DKIM and DMARC — are managed under{' '}
          <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">Settings → DNS setup &amp; verify</span> in the
          webmail. Open Settings from the gear icon in the header, choose the domain, and follow the verification steps
          there. Verification status for each domain shows on the Dashboard.
        </p>
      </div>
    </div>
  );
};

/* ----------------------------------------------------------- Reports */

interface DomainStats {
  totals?: { sent?: number; received?: number; delivered?: number; failed?: number; spam?: number; rate?: number | null };
  mailboxes?: number;
  storageBytes?: number;
  storageQuotaBytes?: number;
}

const ReportsSection: React.FC<{
  domains: Domain[];
  onNotify: ClientPanelProps['onNotify'];
}> = ({ domains, onNotify }) => {
  const [domain, setDomain] = useState(domains[0]?.domain ?? '');
  const [stats, setStats] = useState<DomainStats | null>(null);
  const [report, setReport] = useState<{ mailboxes?: SentReportEntry[]; totals?: { sent?: number; bounced?: number; successRatePct?: number | null } } | null>(null);
  const [loading, setLoading] = useState(false);
  const pager = usePagination(report?.mailboxes ?? [], domain);

  useEffect(() => {
    if (domains.length > 0 && !domains.some((d) => d.domain === domain)) {
      setDomain(domains[0].domain);
    }
  }, [domains, domain]);

  const load = useCallback(async () => {
    if (!domain) return;
    setLoading(true);
    try {
      const [s, r] = await Promise.allSettled([
        apiFetch<DomainStats>(`/client/domains/${enc(domain)}/stats`),
        apiFetch<{ mailboxes?: SentReportEntry[]; totals?: { sent?: number; bounced?: number; successRatePct?: number | null } }>(
          `/client/domains/${enc(domain)}/sent-report`
        ),
      ]);
      if (s.status === 'fulfilled') setStats(s.value ?? null);
      else {
        setStats(null);
        onNotify(errMsg(s.reason), 'error');
      }
      if (r.status === 'fulfilled') setReport(r.value ?? null);
      else {
        setReport(null);
        onNotify(errMsg(r.reason), 'error');
      }
    } finally {
      setLoading(false);
    }
  }, [domain, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const rows = Array.isArray(report?.mailboxes) ? report.mailboxes : [];
  const totals = report?.totals ?? {};

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-xl font-semibold tracking-tight text-[var(--text)] dark:text-[var(--text)]">Reports</h3>
          <p className="mt-1 text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            Outbound volume and delivery health per mailbox on {domain || 'your domain'}.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <DomainSelect domains={domains} value={domain} onChange={setDomain} />
          <button onClick={() => void load()} className={btnGhost}>
            <RefreshCw aria-hidden="true" className={`w-3.5 h-3.5 stroke-[1.5] ${loading ? 'animate-spin' : ''}`} />
            Refresh
          </button>
        </div>
      </div>

      {stats && (
        <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
          <div className={card}>
            <div className={label}>Sent · 7 days</div>
            <div className="mt-1 text-2xl font-semibold tabular-nums text-[var(--text)] dark:text-[var(--text)]">{stats.totals?.sent ?? 0}</div>
          </div>
          <div className={card}>
            <div className={label}>Delivered</div>
            <div className="mt-1 text-2xl font-semibold tabular-nums text-[var(--text)] dark:text-[var(--text)]">{stats.totals?.delivered ?? 0}</div>
            <div className={label}>{stats.totals?.rate !== null && stats.totals?.rate !== undefined ? `${stats.totals.rate}% rate` : 'No deliveries yet'}</div>
          </div>
          <div className={card}>
            <div className={label}>Failed</div>
            <div className="mt-1 text-2xl font-semibold tabular-nums text-[var(--text)] dark:text-[var(--text)]">{stats.totals?.failed ?? 0}</div>
          </div>
          <div className={card}>
            <div className={label}>Spam blocked</div>
            <div className="mt-1 text-2xl font-semibold tabular-nums text-[var(--text)] dark:text-[var(--text)]">{stats.totals?.spam ?? 0}</div>
          </div>
        </div>
      )}

      <div className="rounded-xl border border-[var(--border)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] shadow-[0_1px_2px_rgba(16,24,40,0.05)] overflow-x-auto">
        <table className="w-full text-sm [&_thead_th]:bg-[var(--surface-muted)] [&_thead_th]:dark:bg-[var(--surface)]/5 [&_thead_th]:px-5 [&_thead_th]:py-3 [&_thead_th]:text-[11px] [&_thead_th]:font-semibold [&_thead_th]:uppercase [&_thead_th]:tracking-wide [&_thead_th]:text-[var(--text-muted)] [&_thead_th:not(.text-right)]:text-left [&_tbody_td]:px-5 [&_tbody_td]:py-3.5 [&_tbody_tr]:border-t [&_tbody_tr]:border-[var(--border)] [&_tbody_tr]:dark:border-white/5 [&_tbody_tr]:transition-colors [&_tbody_tr:hover]:bg-[var(--surface-muted)] [&_tbody_tr:hover]:dark:bg-[var(--surface)]/5">
          <thead>
            <tr className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
              <th>Mailbox</th>
              <th>Sent today</th>
              <th className="hidden sm:table-cell">This week</th>
              <th className="hidden sm:table-cell">This month</th>
              <th className="hidden sm:table-cell">Bounces today</th>
              <th className="hidden sm:table-cell">Bounce rate</th>
              <th>Delivery rate</th>
            </tr>
          </thead>
          <tbody>
            {loading && rows.length === 0 && (
              <tr>
                <td colSpan={7}>
                  <Loading />
                </td>
              </tr>
            )}
            {!loading && rows.length === 0 && (
              <tr>
                <td colSpan={7}>
                  <Empty text="No outbound activity recorded for this domain yet." />
                </td>
              </tr>
            )}
            {pager.pageItems.map((r, i) => (
              <tr key={`${r.email ?? i}`} className="text-sm text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                <td className="text-[13px] text-[var(--text)] dark:text-[var(--text)] break-all">{r.email ?? '—'}</td>
                <td className="tabular-nums">{r.sent_today ?? 0}</td>
                <td className="hidden sm:table-cell tabular-nums">{r.sent_this_week ?? 0}</td>
                <td className="hidden sm:table-cell tabular-nums">{r.sent_this_month ?? 0}</td>
                <td className="hidden sm:table-cell tabular-nums">{r.bounces_today ?? 0}</td>
                <td className="hidden sm:table-cell tabular-nums">{r.bounce_rate_pct ?? 0}%</td>
                <td className="tabular-nums">{r.delivery_success_pct ?? 0}%</td>
              </tr>
            ))}
            {rows.length > 0 && (
              <tr className="border-t-2 border-[var(--border)] dark:border-[var(--border)] text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">
                <td>Totals</td>
                <td className="tabular-nums sm:hidden">{totals.sent ?? 0} sent</td>
                <td colSpan={3} className="hidden tabular-nums sm:table-cell">{totals.sent ?? 0} sent</td>
                <td className="tabular-nums sm:hidden">
                  {totals.successRatePct !== null && totals.successRatePct !== undefined ? `${totals.successRatePct}% success` : '—'}
                </td>
                <td colSpan={3} className="hidden tabular-nums sm:table-cell">
                  {totals.bounced ?? 0} bounced
                  {totals.successRatePct !== null && totals.successRatePct !== undefined ? ` · ${totals.successRatePct}% success` : ''}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
      <TablePager pager={pager} label="Sent report" />
    </div>
  );
};

/* ---------------------------------------------------------- Security */

const TwoFaCard: React.FC<{
  mailboxId: string;
  onNotify: ClientPanelProps['onNotify'];
  onChanged: () => void;
}> = ({ mailboxId, onNotify, onChanged }) => {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [phase, setPhase] = useState<'idle' | 'setup' | 'recovery'>('idle');
  const [secret, setSecret] = useState('');
  const [otpauthUrl, setOtpauthUrl] = useState('');
  const [codes, setCodes] = useState<string[]>([]);
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const r = await apiFetch<{ enabled?: boolean }>(`/client/mailboxes/${enc(mailboxId)}/2fa`);
      setEnabled(Boolean(r?.enabled));
    } catch (e) {
      onNotify(errMsg(e), 'error');
    }
  }, [mailboxId, onNotify]);

  useEffect(() => {
    setPhase('idle');
    setCode('');
    setCodes([]);
    setSecret('');
    setOtpauthUrl('');
    void load();
  }, [load]);

  const setup = async () => {
    setBusy(true);
    try {
      const r = await apiFetch<{ secret?: string; otpauth_url?: string }>(`/client/mailboxes/${enc(mailboxId)}/2fa/setup`, {
        method: 'POST',
      });
      setSecret(r?.secret ?? '');
      setOtpauthUrl(r?.otpauth_url ?? '');
      setPhase('setup');
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const enable = async () => {
    if (!code.trim()) {
      onNotify('Enter the 6-digit code from your authenticator app', 'error');
      return;
    }
    setBusy(true);
    try {
      const r = await apiFetch<{ recovery_codes?: string[] }>(`/client/mailboxes/${enc(mailboxId)}/2fa/enable`, {
        method: 'POST',
        body: { code: code.trim() },
      });
      setCodes(Array.isArray(r?.recovery_codes) ? r.recovery_codes : []);
      setPhase('recovery');
      onNotify('2FA enabled — save your recovery codes now', 'success');
      onChanged();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const disable = async () => {
    if (!code.trim()) {
      onNotify('Enter a TOTP code or a recovery code', 'error');
      return;
    }
    setBusy(true);
    try {
      await apiFetch(`/client/mailboxes/${enc(mailboxId)}/2fa/disable`, {
        method: 'POST',
        body: { code: code.trim() },
      });
      onNotify('2FA disabled', 'success');
      setPhase('idle');
      setCode('');
      onChanged();
      await load();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={card}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">Two-factor authentication</h4>
        {enabled === null ? (
          <Badge tone="muted">…</Badge>
        ) : enabled ? (
          <Badge tone="ok">Enabled</Badge>
        ) : (
          <Badge tone="muted">Not enabled</Badge>
        )}
      </div>

      {phase === 'idle' && !enabled && (
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <button onClick={() => void setup()} disabled={busy} className={btnPrimary}>
            <ShieldCheck aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
            Set up 2FA
          </button>
          <span className={label}>Works with any TOTP app (Google Authenticator, Authy…).</span>
        </div>
      )}

      {phase === 'setup' && (
        <div className="mt-3 space-y-3">
          <div>
            <div className="flex items-center gap-1">
              <span className={label}>Secret key</span>
              <CopyBtn text={secret} onNotify={onNotify} />
            </div>
            <p className="mt-1 font-mono text-sm break-all text-[var(--text)] dark:text-[var(--text)]">{secret || '—'}</p>
          </div>
          <div>
            <div className="flex items-center gap-1">
              <span className={label}>otpauth URL</span>
              <CopyBtn text={otpauthUrl} onNotify={onNotify} />
            </div>
            <p className="mt-1 text-[13px] break-all text-[var(--text-secondary)] dark:text-[var(--text-muted)]">{otpauthUrl || '—'}</p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <input
              aria-label="2FA code"
              className={`${inputCls} max-w-40`}
              value={code}
              onChange={(e) => setCode(e.target.value)}
              placeholder="123456"
              inputMode="numeric"
            />
            <button onClick={() => void enable()} disabled={busy} className={btnPrimary}>
              <Check aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              Verify and enable
            </button>
            <button
              onClick={() => {
                setPhase('idle');
                setCode('');
              }}
              className={btnGhost}
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {phase === 'recovery' && (
        <div className="mt-3 space-y-2">
          <p className="text-xs text-[var(--warning-text)] dark:text-[var(--warning)]">
            Recovery codes are shown once. Copy them somewhere safe — they will not be shown again.
          </p>
          <div className="flex items-center gap-1">
            <CopyBtn text={codes.join('\n')} onNotify={onNotify} />
            <span className={label}>Copy all {codes.length} codes</span>
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-5 gap-1 text-[13px] text-[var(--text)] dark:text-[var(--text)]">
            {codes.map((c) => (
              <span key={c} className="rounded bg-[var(--surface-muted)] dark:bg-[var(--surface-muted)] px-2 py-1">
                {c}
              </span>
            ))}
          </div>
          <button
            onClick={() => {
              setPhase('idle');
              setCode('');
            }}
            className={`${btnGhost} mt-1`}
          >
            Done
          </button>
        </div>
      )}

      {phase === 'idle' && enabled && (
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <input
            aria-label="TOTP or recovery code"
            className={`${inputCls} max-w-40`}
            value={code}
            onChange={(e) => setCode(e.target.value)}
            placeholder="TOTP or recovery code"
          />
          <button onClick={() => void disable()} disabled={busy} className={btnDanger}>
            <X aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
            Disable 2FA
          </button>
        </div>
      )}
    </div>
  );
};

const ListEditor: React.FC<{
  title: string;
  mailboxId: string;
  kind: 'whitelist' | 'blacklist';
  onNotify: ClientPanelProps['onNotify'];
}> = ({ title, mailboxId, kind, onNotify }) => {
  const [rows, setRows] = useState<ListEntry[]>([]);
  const pager = usePagination(rows);
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const r = await apiFetch<{ whitelist?: ListEntry[]; blacklist?: ListEntry[] }>(
        `/client/mailboxes/${enc(mailboxId)}/${kind}`
      );
      setRows(Array.isArray(kind === 'whitelist' ? r?.whitelist : r?.blacklist) ? ((kind === 'whitelist' ? r?.whitelist : r?.blacklist) as ListEntry[]) : []);
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setLoading(false);
    }
  }, [mailboxId, kind, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const add = async () => {
    const v = value.trim().toLowerCase();
    if (!v) {
      onNotify('Enter an email or domain', 'error');
      return;
    }
    setBusy(true);
    try {
      await apiFetch(`/client/mailboxes/${enc(mailboxId)}/${kind}`, { method: 'POST', body: { value: v } });
      setValue('');
      await load();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (entry: ListEntry) => {
    setBusy(true);
    try {
      await apiFetch(`/client/mailboxes/${enc(mailboxId)}/${kind}/${enc(entry.id)}`, { method: 'DELETE' });
      await load();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={card}>
      <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">{title}</h4>
      <div className="mt-2 flex flex-wrap items-center gap-2">
        <input
          aria-label="Sender email or domain"
          className={`${inputCls} max-w-xs`}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder="sender@example.com or example.com"
        />
        <button onClick={() => void add()} disabled={busy} className={btnPrimary}>
          <Plus aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
          Add
        </button>
      </div>
      {loading ? (
        <Loading />
      ) : rows.length === 0 ? (
        <Empty text={`Nothing ${kind}ed yet.`} />
      ) : (
        <div className="mt-2 divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)]">
          {pager.pageItems.map((r) => (
            <div key={r.id} className="flex items-center justify-between gap-2 py-1.5">
              <span className="min-w-0 flex-1 truncate text-[13px] text-[var(--text)] dark:text-[var(--text)]" title={r.value}>{r.value}</span>
              <button onClick={() => void remove(r)} disabled={busy} className="btn btn-ghost btn-xs h-10 w-10 text-[var(--danger)] dark:text-[var(--danger)]" title="Remove" aria-label="Remove">
                <Trash2 className="w-4 h-4 stroke-[1.5]" />
              </button>
            </div>
          ))}
        </div>
      )}
      <TablePager pager={pager} label={kind === "whitelist" ? "Whitelist" : "Blacklist"} />
    </div>
  );
};

const SecuritySection: React.FC<{
  domains: Domain[];
  userEmail: string;
  onNotify: ClientPanelProps['onNotify'];
}> = ({ domains, onNotify }) => {
  const [allMailboxes, setAllMailboxes] = useState<ClientMailbox[]>([]);
  const [selectedId, setSelectedId] = useState('');
  const [loadingList, setLoadingList] = useState(domains.length > 0);

  const [logins, setLogins] = useState<LoginEntry[]>([]);
  const [sessions, setSessions] = useState<SessionEntry[]>([]);
  const [quarantine, setQuarantine] = useState<QuarantineEntry[]>([]);
  const [audit, setAudit] = useState<AuditEntry[]>([]);
  const [auditLoading, setAuditLoading] = useState(true);
  const [secLoading, setSecLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmRevokeAll, setConfirmRevokeAll] = useState(false);
  const [confirmDeleteQuar, setConfirmDeleteQuar] = useState<string | null>(null);

  // Build the mailbox selector from every domain's mailbox list.
  useEffect(() => {
    let cancelled = false;
    (async () => {
      if (domains.length === 0) {
        setAllMailboxes([]);
        setLoadingList(false);
        return;
      }
      setLoadingList(true);
      const results = await Promise.allSettled(
        domains.map((d) => apiFetch<{ mailboxes?: ClientMailbox[] }>(`/client/domains/${enc(d.domain)}/mailboxes`))
      );
      if (cancelled) return;
      const list: ClientMailbox[] = [];
      results.forEach((r) => {
        if (r.status === 'fulfilled' && Array.isArray(r.value?.mailboxes)) list.push(...r.value.mailboxes);
      });
      setAllMailboxes(list);
      setLoadingList(false);
    })();
    return () => {
      cancelled = true;
    };
  }, [domains]);

  // Auto-select the first mailbox so the section never opens as a dead end.
  useEffect(() => {
    if (!selectedId && allMailboxes.length > 0) setSelectedId(allMailboxes[0].id);
  }, [allMailboxes, selectedId]);

  const loadSecurity = useCallback(async () => {
    if (!selectedId) return;
    setSecLoading(true);
    const base = `/client/mailboxes/${enc(selectedId)}`;
    const [lh, ss, q] = await Promise.allSettled([
      apiFetch<{ logins?: LoginEntry[] }>(`${base}/login-history`),
      apiFetch<{ sessions?: SessionEntry[] }>(`${base}/sessions`),
      apiFetch<{ messages?: QuarantineEntry[] }>(`${base}/quarantine`),
    ]);
    setLogins(lh.status === 'fulfilled' ? (Array.isArray(lh.value?.logins) ? lh.value.logins : []) : []);
    setSessions(ss.status === 'fulfilled' ? (Array.isArray(ss.value?.sessions) ? ss.value.sessions : []) : []);
    setQuarantine(q.status === 'fulfilled' ? (Array.isArray(q.value?.messages) ? q.value.messages : []) : []);
    if (lh.status === 'rejected') onNotify(errMsg(lh.reason), 'error');
    if (ss.status === 'rejected') onNotify(errMsg(ss.reason), 'error');
    if (q.status === 'rejected') onNotify(errMsg(q.reason), 'error');
    setSecLoading(false);
  }, [selectedId, onNotify]);

  useEffect(() => {
    void loadSecurity();
  }, [loadSecurity]);

  // Audit log is client-wide; load once when the section is shown.
  useEffect(() => {
    let cancelled = false;
    (async () => {
      setAuditLoading(true);
      try {
        const r = await apiFetch<{ entries?: AuditEntry[] }>('/client/audit-log');
        if (!cancelled) setAudit(Array.isArray(r?.entries) ? r.entries : []);
      } catch (e) {
        if (!cancelled) onNotify(errMsg(e), 'error');
      } finally {
        if (!cancelled) setAuditLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [onNotify]);

  const revoke = async (sid: string) => {
    setBusy(true);
    try {
      await apiFetch(`/client/mailboxes/${enc(selectedId)}/sessions/${enc(sid)}`, { method: 'DELETE' });
      onNotify('Session revoked', 'success');
      await loadSecurity();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const revokeAll = async () => {
    setConfirmRevokeAll(true);
  };

  const release = async (mid: string) => {
    setBusy(true);
    try {
      await apiFetch(`/client/mailboxes/${enc(selectedId)}/quarantine/${enc(mid)}/release`, { method: 'POST' });
      onNotify('Message released', 'success');
      await loadSecurity();
    } catch (e) {
      onNotify(errMsg(e), 'error');
    } finally {
      setBusy(false);
    }
  };

  const deleteQuarantined = async (mid: string) => {
    setConfirmDeleteQuar(mid);
  };

  const selected = allMailboxes.find((m) => m.id === selectedId);

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-xl font-semibold tracking-tight text-[var(--text)] dark:text-[var(--text)]">Security</h3>
          <p className="mt-1 text-[13px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            Per-mailbox login history, sessions, quarantine, sender lists and 2FA.
          </p>
        </div>
        <label className="flex items-center gap-2 text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
          Mailbox
          <select
            className="h-10 rounded-lg border border-[var(--border-strong)] dark:border-white/10 bg-[var(--surface)] dark:bg-[var(--surface)] px-3 text-sm text-[var(--text)] dark:text-[var(--text)] focus:border-[var(--accent)] focus:outline-none disabled:opacity-40 w-full max-w-64"
            value={selectedId}
            onChange={(e) => setSelectedId(e.target.value)}
            disabled={loadingList}
          >
            <option value="">{loadingList ? 'Loading mailboxes…' : 'Select a mailbox'}</option>
            {allMailboxes.map((m) => (
              <option key={m.id} value={m.id}>
                {m.email}
              </option>
            ))}
          </select>
        </label>
      </div>

      {!selectedId ? (
        <Empty text="Select a mailbox to view its security details." />
      ) : (
        <>
          <div className="grid grid-cols-1 xl:grid-cols-2 gap-4">
            {/* Login history — F-089 */}
            <div className={card}>
              <div className="flex items-center justify-between">
                <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">Login history</h4>
                <span className={label}>Last 100 events</span>
              </div>
              {secLoading ? (
                <Loading />
              ) : logins.length === 0 ? (
                <Empty text="No logins recorded for this mailbox yet." />
              ) : (
                <div className="mt-2 divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] max-h-72 overflow-y-auto">
                  {logins.map((l, i) => (
                    <div key={`${l.ts ?? i}-${i}`} className="py-2 text-xs">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">{fmtWhen(l.ts)}</span>
                        <Badge tone={l.success ? 'ok' : 'bad'}>{l.success ? 'Success' : 'Failed'}</Badge>
                        <Badge tone="muted">{l.protocol || 'Unknown'}</Badge>
                      </div>
                      <div className="mt-0.5 break-words text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                        {l.ip || '—'}
                        {l.geo_city || l.geo_country ? ` · ${[l.geo_city, l.geo_country].filter(Boolean).join(', ')}` : ''}
                        {l.user_agent ? ` · ${l.user_agent}` : ''}
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Active sessions — F-090 */}
            <div className={card}>
              <div className="flex items-center justify-between">
                <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">Active sessions</h4>
                {sessions.length > 0 && (
                  <button onClick={() => void revokeAll()} disabled={busy} className={btnGhost}>
                    <LogOut aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                    Revoke all
                  </button>
                )}
              </div>
              {secLoading ? (
                <Loading />
              ) : sessions.length === 0 ? (
                <Empty text="No active sessions for this mailbox." />
              ) : (
                <div className="mt-2 divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] max-h-72 overflow-y-auto">
                  {sessions.map((s) => (
                    <div key={s.id} className="flex flex-wrap items-center justify-between gap-2 py-2 text-xs">
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <Badge tone="muted">{s.protocol || 'session'}</Badge>
                          <span className="text-[var(--text)] dark:text-[var(--text)] font-medium">{s.ip || '—'}</span>
                        </div>
                        <div className="mt-0.5 break-words text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                          Started {fmtWhen(s.started_at)}
                          {s.idle_seconds !== null && s.idle_seconds !== undefined ? ` · idle ${Math.round(s.idle_seconds / 60)} min` : ''}
                          {s.user_agent ? ` · ${s.user_agent}` : ''}
                        </div>
                      </div>
                      <button onClick={() => void revoke(s.id)} disabled={busy} className={btnDanger}>
                        <LogOut aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                        Revoke
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Quarantine — F-091 */}
            <div className={card}>
              <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">Quarantine</h4>
              {secLoading ? (
                <Loading />
              ) : quarantine.length === 0 ? (
                <Empty text="No messages in quarantine." />
              ) : (
                <div className="mt-2 divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] max-h-72 overflow-y-auto">
                  {quarantine.map((q) => (
                    <div key={q.id} className="flex flex-wrap items-center justify-between gap-2 py-2 text-xs">
                      <div className="min-w-0">
                        <div className="font-medium text-[var(--text)] dark:text-[var(--text)] truncate">{q.subject || '(no subject)'}</div>
                        <div className="mt-0.5 break-words text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                          {q.sender || '—'} · score {q.spam_score ?? '—'} · {fmtWhen(q.received_at)} · {fmtBytes(q.size_bytes)}
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-1">
                        <button onClick={() => void release(q.id)} disabled={busy} className={btnGhost}>
                          <MailCheck aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                          Release
                        </button>
                        <button onClick={() => void deleteQuarantined(q.id)} disabled={busy} className="btn btn-ghost btn-xs h-10 w-10 text-[var(--danger)] dark:text-[var(--danger)]" title="Delete permanently" aria-label="Delete permanently">
                          <Trash2 className="w-4 h-4 stroke-[1.5]" />
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Whitelist / blacklist — F-092 */}
            <div className="space-y-5">
              <ListEditor title="Whitelist — always deliver" mailboxId={selectedId} kind="whitelist" onNotify={onNotify} />
              <ListEditor title="Blacklist — always reject" mailboxId={selectedId} kind="blacklist" onNotify={onNotify} />
            </div>
          </div>

          {/* 2FA — F-085 */}
          <TwoFaCard mailboxId={selectedId} onNotify={onNotify} onChanged={() => void loadSecurity()} />

          {/* Audit log — F-095 */}
          <div className={card}>
            <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">Audit log</h4>
            <p className="mt-0.5 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
              Recent actions taken on this workspace by client admins and the platform.
            </p>
            {auditLoading ? (
              <Loading />
            ) : audit.length === 0 ? (
              <Empty text="No audit entries yet." />
            ) : (
              <div className="mt-2 divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] max-h-80 overflow-y-auto">
                {audit.map((a) => (
                  <div key={a.id} className="flex flex-wrap items-center justify-between gap-2 py-2 text-xs">
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">{a.action || 'action'}</span>
                        <Badge tone="muted">{a.target_type || '—'}</Badge>
                      </div>
                      <div className="mt-0.5 text-[var(--text-secondary)] dark:text-[var(--text-muted)] truncate">
                        {a.actor || '—'}
                        {a.target_id ? ` → ${a.target_id}` : ''}
                        {a.details ? ` · ${typeof a.details === 'string' ? a.details : JSON.stringify(a.details)}` : ''}
                        {a.ip ? ` · ${a.ip}` : ''}
                      </div>
                    </div>
                    <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)]">{fmtWhen(a.created_at)}</span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </>
      )}

      <ConfirmDialog
        open={confirmRevokeAll}
        message="Revoke every active session for this mailbox? Users will need to sign in again."
        actionText="Revoke all"
        onConfirm={async () => {
          setConfirmRevokeAll(false);
          setBusy(true);
          try {
            await apiFetch(`/client/mailboxes/${enc(selectedId)}/sessions`, { method: 'POST' });
            onNotify('All sessions revoked', 'success');
            await loadSecurity();
          } catch (e) {
            onNotify(errMsg(e), 'error');
          } finally {
            setBusy(false);
          }
        }}
        onCancel={() => setConfirmRevokeAll(false)}
      />

      <ConfirmDialog
        open={confirmDeleteQuar !== null}
        message="Delete this quarantined message permanently?"
        actionText="Delete"
        onConfirm={async () => {
          const mid = confirmDeleteQuar;
          setConfirmDeleteQuar(null);
          if (!mid) return;
          setBusy(true);
          try {
            await apiFetch(`/client/mailboxes/${enc(selectedId)}/quarantine/${enc(mid)}`, { method: 'DELETE' });
            onNotify('Message deleted', 'success');
            await loadSecurity();
          } catch (e) {
            onNotify(errMsg(e), 'error');
          } finally {
            setBusy(false);
          }
        }}
        onCancel={() => setConfirmDeleteQuar(null)}
      />
    </div>
  );
};

/* ------------------------------------------------------------- Panel */

const NAV: { id: Section; label: string; icon: React.ComponentType<{ className?: string }> }[] = [
  { id: 'dashboard', label: 'Dashboard', icon: LayoutDashboard },
  { id: 'mailboxes', label: 'Mailboxes', icon: MailboxIcon },
  { id: 'aliases', label: 'Aliases', icon: AtSign },
  { id: 'lists', label: 'Distribution lists', icon: Users },
  { id: 'settings', label: 'Domain settings', icon: KeyRound },
  { id: 'reports', label: 'Reports', icon: BarChart3 },
  { id: 'security', label: 'Security', icon: ShieldCheck },
];

export const ClientPanel: React.FC<ClientPanelProps> = ({ userEmail, onNotify, onBack }) => {
  const [section, setSection] = useState<Section>('dashboard');
  const [domains, setDomains] = useState<Domain[]>([]);
  const [domainsLoaded, setDomainsLoaded] = useState(false);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const r = await listDomains();
        if (!cancelled) setDomains(Array.isArray(r?.domains) ? r.domains : []);
      } catch (e) {
        if (!cancelled) onNotify(errMsg(e), 'error');
      } finally {
        if (!cancelled) setDomainsLoaded(true);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [onNotify]);

  return (
    <div className="adm-root flex h-dvh w-full overflow-hidden bg-[var(--canvas)] text-[var(--text)] dark:bg-[var(--canvas)] dark:text-[var(--text)]">
      {/* Left section nav — AffinMail Console ink sidebar */}
      <nav className="adm-sidebar hidden w-[248px] shrink-0 flex-col p-4 text-[var(--primary-text)] md:flex">
        <div className="flex items-center gap-3 px-1 py-2">
          <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-[var(--primary)]">
            <Globe aria-hidden="true" className="h-5 w-5 stroke-[1.5] text-[var(--primary-text)]" />
          </span>
          <div className="min-w-0">
            <div className="truncate text-sm font-semibold leading-5">Workspace Admin</div>
            <div className="text-[11px] leading-4 text-[var(--primary-text)]/50">AffinMail self-service</div>
          </div>
        </div>
        <div className="mt-6 px-2 text-[11px] font-semibold uppercase tracking-[0.12em] text-[var(--primary-text)]/40">
          Manage
        </div>
        <div className="mt-2 flex flex-col gap-1">
          {NAV.map(({ id, label: lbl, icon: Icon }) => (
            <button
              key={id}
              onClick={() => setSection(id)}
              aria-current={section === id ? 'page' : undefined}
              className={`relative flex items-center gap-3 rounded-lg px-3 py-2 text-sm transition-colors ${
                section === id
                  ? 'bg-[var(--surface)]/10 font-medium text-white'
                  : 'text-white/65 hover:bg-[var(--surface)]/5 hover:text-white'
              }`}
            >
              {section === id && (
                <span className="absolute left-0 top-1/2 h-5 w-[3px] -translate-y-1/2 rounded-full bg-[var(--accent)]" />
              )}
              <Icon aria-hidden="true" className="h-[18px] w-[18px] shrink-0 stroke-[1.5]" />
              {lbl}
            </button>
          ))}
        </div>
        <div className="flex-1" />
        <div className="border-t border-white/10 pt-3">
          <div className="flex items-center gap-2.5 px-1">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-[var(--primary)] text-xs font-semibold text-[var(--primary-text)]">
              {(userEmail || '?').charAt(0).toUpperCase()}
            </span>
            <p className="min-w-0 flex-1 truncate text-xs text-white/70">{userEmail}</p>
          </div>
          <button
            onClick={onBack}
            className="mt-3 flex w-full items-center gap-2 rounded-lg border border-white/15 px-3 py-2 text-[13px] font-medium text-white/80 transition-colors hover:bg-[var(--surface)]/5 hover:text-white"
          >
            <ArrowLeft aria-hidden="true" className="h-4 w-4 stroke-[1.5]" />
            Back to webmail
          </button>
        </div>
      </nav>

      <div className="flex-1 flex flex-col min-w-0">
        {/* Mobile top bar */}
        <div className="md:hidden flex items-center justify-between gap-2 px-3 py-2 border-b border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface)]">
          <div className="flex items-center gap-2 min-w-0">
            <Globe aria-hidden="true" className="w-4 h-4 stroke-[1.5] text-[var(--accent)] shrink-0" />
            <span className="text-sm font-semibold truncate">Workspace Admin</span>
          </div>
          <button onClick={onBack} className={btnGhost}>
            <ArrowLeft aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
            Back
          </button>
        </div>
        {/* Mobile section switcher */}
        <div className="md:hidden flex flex-col gap-2 px-2 py-2 border-b border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface)]">
          {NAV.map(({ id, label: lbl, icon: Icon }) => (
            <button
              key={id}
              onClick={() => setSection(id)}
              aria-current={section === id ? 'page' : undefined}
              className={`flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs ${
                section === id
                  ? 'bg-[var(--accent-soft)] dark:bg-[var(--success-soft)] text-[var(--accent)] dark:text-[var(--accent)] font-medium'
                  : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)]'
              }`}
            >
              <Icon aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              {lbl}
            </button>
          ))}
        </div>

        <main className="flex-1 overflow-y-auto p-4 sm:p-6 lg:p-8 [&>*]:mx-auto [&>*]:w-full [&>*]:max-w-[1120px]">
          {!domainsLoaded ? (
            <Loading text="Loading domains…" />
          ) : (
            <>
              {section === 'dashboard' && <DashboardSection domains={domains} onNotify={onNotify} onNavigate={setSection} />}
              {section === 'mailboxes' && <MailboxSection domains={domains} onNotify={onNotify} />}
              {section === 'aliases' && <AliasSection domains={domains} onNotify={onNotify} />}
              {section === 'lists' && <ListSection domains={domains} onNotify={onNotify} />}
              {section === 'settings' && <SettingsSection domains={domains} onNotify={onNotify} />}
              {section === 'reports' && <ReportsSection domains={domains} onNotify={onNotify} />}
              {section === 'security' && <SecuritySection domains={domains} userEmail={userEmail} onNotify={onNotify} />}
            </>
          )}
        </main>
      </div>
    </div>
  );
};
