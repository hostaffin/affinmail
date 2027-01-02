import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Globe,
  Users,
  HardDrive,
  ShieldCheck,
  Languages,
  Activity,
  Plus,
  Database,
  ArrowRight,
  Sun,
  Moon,
  CheckCircle,
  AlertTriangle,
  Eye,
  EyeOff,
  RotateCw,
  Layers,
  Terminal,
  Menu,
  X,
  LogIn,
  Key,
  KeyRound,
  Gauge,
  Forward,
  ListOrdered,
  Route,
  Copy,
  Search,
  Trash2,
  Play,
  Power,
  Inbox,
  ScrollText,
  Bell,
  Server,
  Thermometer,
  RefreshCcwDot,
  ShieldAlert,
  Timer,
  Shuffle,
  Network,
  ArrowLeftRight,
  FileCode2,
  Ban,
  MousePointerClick,
  Lock,
  User,
} from 'lucide-react';
import { AffinMailLogo } from './AffinMailLogo';
import {
  AuthSplit,
  authButtonClass,
  authErrorClass,
  authFieldClass,
  authHeadingClass,
  authIconButtonClass,
  authInputClass,
  authLabelClass,
  authLeadClass,
  authNoteClass,
} from './AuthSplit';
import { ConfirmDialog } from './ConfirmDialog';
import { TablePager, usePagination } from '../lib/pagination';
import { formatBytes as fmtBytes } from '../lib/format';
import { useFocusTrap } from '../lib/useFocusTrap';
import { storePasswordCredential } from '../lib/credentialStore';
import { adminPathForTab, adminTabFromPath, cpsessFromPath } from '../lib/adminRoute';
import {
  type ServerInfo,
  formatBytes,
  formatUptime,
  getServerInfo,
  hostnameLabel,
  serverAdminTitle,
} from '../lib/serverInfo';
import {
  type Domain,
  type Mailbox,
  type IpPool,
  type StorageStatus,
  type Health,
  getToken,
  getSecurityToken,
  clearToken,
  adminLogin,
  adminLogout,
  changePassword,
  createSsoLink,
  createDomainSsoLink,
  setMailboxQuota,
  setMailboxPassword,
  type Alias,
  listAliases,
  createAlias,
  deleteAlias,
  type QueuedMessage,
  type AdminStats,
  type MailDay,
  getStats,
  getQueue,
  deleteQueuedMessage,
  retryQueuedMessage,
  type Deliverability,
  getDeliverability,
  type BounceDomain,
  type BouncesReport,
  getAdminBounces,
  type DomainTriggerResult,
  type DomainSuspension,
  type SuspensionRecord,
  type AutoSuspendEvaluateResponse,
  evaluateAutoSuspend,
  getDomainSuspension,
  unsuspendDomain,
  setCatchAll,
  rotateDkim,
  trackMail,
  getSystemLogs,
  health as apiHealth,
  listDomains,
  createDomain,
  deleteDomain,
  listMailboxes,
  createMailbox,
  setMailboxStatus,
  deleteMailbox,
  listIpPools,
  createIpPool,
  assignIpPool,
  getStorage,
  triggerBackup,
  restartSystem,
  type ServerNode,
  listServers,
  createServer,
  setServerStatus,
  listWarmups,
  startWarmup,
  pauseWarmup,
  resumeWarmup,
  type Warmup,
  getRotation,
  setRotation,
  pickRotation,
  type RotationPool,
  listIps,
  type MailboxActivityDay,
  assignIpToDomain,
  getRdns,
  setRdns,
  type RdnsInfo,
  type IpDetail,
  getBlacklist,
  type BlacklistIp,
  type BlacklistEvent,
  getLoginLog,
  revokeSession,
  type LoginEventRow,
  type AdminSessionRow,
  getNotifications,
  markNotifRead,
  dismissNotif,
  setNotifRules,
  type NotifItem,
  type NotifRules,
  getRateLimits,
  type RateLimits,
  getMtaTemplates,
  applyMtaTemplate,
  type MtaTemplate,
  type MtaVersionInfo,
  listMigrations,
  createMigration,
  type MigrationJobRow,
  type ApiKeyRow,
  listApiKeys,
  createApiKey,
  deleteApiKey,
  rotateApiKey,
  getApiKeyUsage,
  getSecurityDkim,
  rotateSecurityDkim,
  getSecurityDmarc,
  getSecurityMtaSts,
  getSecurityTlsRpt,
  getSecurityArc,
  getSecurityCertificates,
  getSecuritySpam,
  getSecurityBruteforce,
  type SecurityDkim,
  type SecurityDmarc,
  type SecurityMtaSts,
  type SecurityTlsRpt,
  type SecurityLive,
  type SecurityCerts,
  type SecuritySpam,
  type SecurityBruteforce,
} from '../lib/adminApi';
import { useI18n } from '../i18n';

interface AdminPanelProps {
  theme: 'light' | 'dark';
  onToggleTheme: () => void;
  onSwitchToWebmail: () => void;
  onNotify: (msg: string, type?: 'success' | 'error' | 'info') => void;
}

type AdminTab =
  | 'dashboard'
  | 'domains'
  | 'mailboxes'
  | 'aliases'
  | 'queue'
  | 'track'
  | 'ippools'
  | 'servers'
  | 'deliverability'
  | 'bounces'
  | 'suspensions'
  | 'activity'
  | 'notifications'
  | 'ratelimits'
  | 'mta'
  | 'storage'
  | 'system'
  | 'apikeys'
  | 'security'
  | 'account';

interface DomainRow {
  id: string;
  name: string;
  mailboxesCount: number;
  diskUsed: string;
  diskLimit: string;
  ipType: string;
  assignedIp: string | null;
  dkimStatus: string;
  status: string;
}

interface MailboxRow {
  id: string;
  email: string;
  domain: string;
  quota: string;
  quotaMb: number;
  used: string;
  route: string;
  status: string;
  isServerOnly: boolean;
}

interface IpPoolRow {
  id: string;
  ip: string;
  type: string;
  rdns: string;
  domainsCount: number;
  rblClean: boolean;
  warmupDay: number;
}


function pctOf(used: number, total: number): number {
  return total > 0 ? Math.min(100, Math.round((used / total) * 100)) : 0;
}

function fmtUptime(sec: number): string {
  if (!sec || sec <= 0) return '—';
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  return d > 0 ? `${d}d ${h}h` : `${h}h ${m}m`;
}

function fmtWhen(s: string): string {
  if (!s) return '—';
  const d = new Date(s.includes('T') ? s : s.replace(' ', 'T'));
  if (Number.isNaN(d.getTime())) return s.replace('T', ' ').slice(0, 16);
  return d.toLocaleString([], { day: 'numeric', month: 'short', year: 'numeric', hour: 'numeric', minute: '2-digit' });
}

function qStr(v: unknown): string {
  return typeof v === 'string' ? v : typeof v === 'number' ? String(v) : '';
}

function queueSender(item: QueuedMessage): string {
  const env = item.envelope as { mailFrom?: unknown } | undefined;
  return qStr(item.mailFrom) || qStr(item.from) || qStr(env?.mailFrom) || '—';
}

function queueRecipients(item: QueuedMessage): string {
  const raw = (item.recipients ?? item.rcpts ?? item.rcptTo ?? item.recipient) as unknown;
  const one = (v: unknown): string =>
    typeof v === 'string'
      ? v
      : v && typeof v === 'object'
        ? qStr((v as { email?: unknown }).email) || qStr((v as { address?: unknown }).address)
        : '';
  if (Array.isArray(raw)) return raw.map(one).filter(Boolean).join(', ') || '—';
  return one(raw) || '—';
}

function isAuthError(e: unknown): boolean {
  const msg = e instanceof Error ? e.message : String(e);
  return msg === 'unauthorized' || msg.includes('401');
}

/* ---------------------------------------------------------- shared bits */
/* AffinMail Console — fully custom visual system (Lily, 2026-11-24).
   Ink sidebar, paper content, hairline borders, tinted status pills,
   9-10px radii, soft single-layer shadows on surfaces only. No DaisyUI
   component classes, no WHM chrome. */

const PANEL = 'rounded-lg border border-[var(--border)] bg-[var(--surface)] shadow-none';
const PANEL_HD =
  'flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3.5 dark:border-[var(--border)]';
const INPUT =
  'h-10 w-full rounded-md border border-[var(--border-strong)] bg-[var(--surface)] px-3 text-sm text-[var(--text)] placeholder:text-[var(--text-muted)] transition focus:border-[var(--primary)] focus:outline-none focus:ring-[3px] focus:ring-[var(--focus-ring)] dark:border-[var(--border-strong)] dark:bg-[var(--surface)] dark:text-[var(--text)] dark:placeholder:text-[var(--text-muted)]';
const LABEL = 'block text-[13px] font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] mb-1.5';
const MUTED = 'text-[var(--text-muted)] dark:text-[var(--text-muted)]';

type BtnVariant = 'primary' | 'outline' | 'ghost' | 'danger';
const BTN: Record<BtnVariant, string> = {
  primary:
    'bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] border-transparent shadow-none',
  outline:
    'bg-[var(--surface)] hover:bg-[var(--canvas)] text-[var(--text-secondary)] border-[var(--border-strong)] dark:bg-[var(--surface)] dark:hover:bg-[var(--surface-muted)] dark:text-[var(--text-secondary)] dark:border-[var(--border-strong)]',
  ghost:
    'bg-transparent hover:bg-[var(--surface-muted)] text-[var(--text-secondary)] border-transparent dark:hover:bg-[var(--surface)]/5 dark:text-[var(--text-secondary)]',
  danger:
    'bg-transparent hover:bg-[var(--danger-soft)] text-[var(--danger)] border-transparent dark:hover:bg-[var(--danger)]/10 dark:text-[var(--danger)]',
};
const btn = (variant: BtnVariant = 'outline', size: 'sm' | 'xs' = 'sm'): string =>
  `inline-flex items-center justify-center gap-1.5 rounded-md border font-medium whitespace-nowrap transition-[background-color,color,border-color,transform,opacity] duration-150 ease-out active:scale-[0.98] disabled:opacity-50 disabled:pointer-events-none ${
    size === 'sm' ? 'h-9 px-3.5 text-[13px]' : 'h-8 px-2.5 text-[13px]'
  } ${BTN[variant]}`;
const btnIcon = (variant: BtnVariant = 'ghost'): string =>
  `inline-flex items-center justify-center h-9 w-9 rounded-md border shrink-0 transition disabled:opacity-50 ${BTN[variant]}`;

const BADGE =
  'inline-flex shrink-0 items-center gap-1.5 rounded-md px-1.5 py-[3px] text-xs font-medium leading-none whitespace-nowrap';
const BADGE_OK = `${BADGE} bg-[var(--success-soft)] text-[var(--success-text)] dark:bg-[var(--success-text)]/15 dark:text-[var(--success)]`;
const BADGE_WARN = `${BADGE} bg-[var(--warning-soft)] text-[var(--warning-text)] dark:bg-[var(--warning-text)]/15 dark:text-[var(--warning)]`;
const BADGE_BAD = `${BADGE} bg-[var(--danger-soft)] text-[var(--danger-text)] dark:bg-[var(--danger-text)]/15 dark:text-[var(--danger)]`;
const BADGE_NEUTRAL = `${BADGE} bg-[var(--surface-muted)] text-[var(--text-secondary)] dark:bg-[var(--surface)]/5 dark:text-[var(--text-secondary)]`;
const NAVCOUNT =
  'text-xs font-medium text-[var(--text-muted)] tabular-nums dark:text-[var(--text-muted)]';
const NAVCOUNT_WARN =
  'inline-flex h-5 min-w-5 items-center justify-center rounded-md bg-[var(--warning-soft)] px-1.5 text-[11px] font-semibold text-[var(--warning-text)] tabular-nums dark:bg-[var(--warning)]/20 dark:text-[var(--warning)]';

const Bar: React.FC<{ value: number }> = ({ value }) => (
  <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--surface-muted)] dark:bg-[var(--surface-muted)]">
    <div
      className="h-full rounded-full bg-[var(--primary)] transition-[width] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] dark:bg-[var(--accent)]"
      style={{ width: `${Math.max(0, Math.min(100, value))}%` }}
    />
  </div>
);

type ChartSeries = { label: string; color: string; points: (number | null)[]; area?: boolean };

const LineChart: React.FC<{
  series: ChartSeries[];
  height?: number;
  yMax?: number;
  yMin?: number;
  formatY?: (v: number) => string;
  xLabels?: string[];
}> = ({ series, height = 128, yMax, yMin = 0, formatY, xLabels }) => {
  const W = 560;
  const H = height;
  const PADL = 36;
  const PADR = 10;
  const PADT = 10;
  const PADB = 20;
  const all = series.flatMap((s) => s.points).filter((v): v is number => v !== null);
  const rawMax = Math.max(1, ...all);
  const max = yMax ?? Math.max(2, Math.ceil(rawMax * 1.25));
  const min = yMin;
  const n = Math.max(1, ...series.map((s) => s.points.length));
  const x = (i: number) => PADL + (n <= 1 ? (W - PADL - PADR) / 2 : (i / (n - 1)) * (W - PADL - PADR));
  const y = (v: number) => PADT + (1 - (v - min) / (max - min || 1)) * (H - PADT - PADB);
  const gridVals = [min, min + (max - min) / 2, max];
  const fmt = (v: number | null) => (v === null ? '—' : formatY ? formatY(v) : String(Math.round(v * 100) / 100));
  return (
    <figure className="m-0">
    <svg viewBox={`0 0 ${W} ${H}`} className="block h-auto w-full" role="img" aria-label={series.map((s) => s.label).join(", ") + " chart"}>
      {gridVals.map((gv, i) => (
        <g key={i}>
          <line x1={PADL} x2={W - PADR} y1={y(gv)} y2={y(gv)} strokeWidth="1" className="stroke-[var(--border)] dark:stroke-[var(--border)]" />
          <text x={PADL - 6} y={y(gv) + 3} textAnchor="end" className="fill-[var(--text-muted)] text-[11px]">
            {formatY ? formatY(gv) : Math.round(gv)}
          </text>
        </g>
      ))}
      {series.map((s) => {
        const pts = s.points
          .map((v, i) => (v === null ? null : ([x(i), y(v)] as const)))
          .filter((p): p is readonly [number, number] => p !== null);
        if (pts.length === 0) return null;
        const line = pts.map((p) => `${p[0]},${p[1]}`).join(' ');
        return (
          <g key={s.label}>
            {s.area && pts.length > 1 && (
              <polygon points={`${pts[0][0]},${y(min)} ${line} ${pts[pts.length - 1][0]},${y(min)}`} fill={s.color} opacity="0.12" />
            )}
            {pts.length > 1 && (
              <polyline points={line} fill="none" stroke={s.color} strokeWidth="1.5" strokeLinejoin="round" strokeLinecap="round" />
            )}
            {pts.map((p, i) => (
              <circle key={i} cx={p[0]} cy={p[1]} r="2.4" fill={s.color}>
                <title>{`${s.label}${xLabels?.[i] ? ` · ${xLabels[i]}` : ''}: ${formatY ? formatY(s.points[i] ?? 0) : s.points[i]}`}</title>
              </circle>
            ))}
          </g>
        );
      })}
      {xLabels &&
        xLabels.map(
          (lb, i) =>
            (i === 0 || i === xLabels.length - 1 || i === Math.floor(xLabels.length / 2)) && (
              <text
                key={i}
                x={x(i)}
                y={H - 5}
                textAnchor={i === 0 ? 'start' : i === xLabels.length - 1 ? 'end' : 'middle'}
                className="fill-[var(--text-muted)] text-[11px]"
              >
                {lb}
              </text>
            ),
        )}
    </svg>
    <figcaption className="mt-1 flex flex-wrap gap-x-4 gap-y-1" aria-label="Chart legend">
      {series.map((s) => (
        <span key={s.label} className="inline-flex items-center gap-1.5 text-[12px] text-[var(--text-secondary)]">
          <span aria-hidden="true" className="h-2 w-2 rounded-full" style={{ background: s.color }} />
          {s.label}
        </span>
      ))}
    </figcaption>
    <details className="mt-1">
      <summary className="cursor-pointer text-[12px] font-medium text-[var(--accent)]">Data table</summary>
      <div className="am-table-scroll mt-2 max-h-56 overflow-y-auto">
        <table className="w-full text-left text-[12px] tabular-nums">
          <caption className="sr-only">{series.map((s) => s.label).join(', ')} values</caption>
          <thead><tr><th scope="col" className="px-2 py-1 font-medium text-[var(--text-muted)]">Point</th>{series.map((s) => <th key={s.label} scope="col" className="px-2 py-1 font-medium text-[var(--text-muted)]">{s.label}</th>)}</tr></thead>
          <tbody>
            {Array.from({ length: n }).map((_, i) => (
              <tr key={i} className="border-t border-[var(--border)]">
                <th scope="row" className="px-2 py-1 font-normal text-[var(--text-secondary)]">{xLabels?.[i] ?? i + 1}</th>
                {series.map((s) => <td key={s.label} className="px-2 py-1 text-[var(--text)]">{fmt(s.points[i] ?? null)}</td>)}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
    </figure>
  );
};

const ChartLegend: React.FC<{ items: { label: string; color: string; value?: string }[] }> = ({ items }) => (
  <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
    {items.map((it) => (
      <span key={it.label} className="inline-flex items-center gap-1.5 text-[12px] text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
        <span className="h-2 w-2 rounded-full" style={{ background: it.color }} />
        {it.label}
        {it.value && <span className="font-semibold text-[var(--text)] dark:text-white">{it.value}</span>}
      </span>
    ))}
  </div>
);

/** Seven chart days ending at the last day present in the data (zeros filled). */
function last7Days(mailDaily: MailDay[]): MailDay[] {
  const byDay = new Map(mailDaily.map((d) => [d.day, d]));
  const end = mailDaily.length > 0 ? mailDaily[mailDaily.length - 1].day : new Date().toISOString().slice(0, 10);
  const [yy, mm, dd] = end.split('-').map(Number);
  const endTs = Date.UTC(yy, (mm || 1) - 1, dd || 1);
  const out: MailDay[] = [];
  for (let i = 6; i >= 0; i--) {
    const key = new Date(endTs - i * 86400000).toISOString().slice(0, 10);
    out.push(byDay.get(key) ?? { day: key, queued: 0, delivered: 0, failed: 0, deferred: 0, spam: 0, rate: null });
  }
  return out;
}

function localTimeLabel(ts: string): string {
  const d = new Date(ts);
  return Number.isNaN(d.getTime())
    ? ts.slice(11, 16)
    : d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
}

function dayLabel(day: string): string {
  const [yy, mm, dd] = day.split('-').map(Number);
  return new Date(Date.UTC(yy, (mm || 1) - 1, dd || 1)).toLocaleDateString('en-GB', {
    day: 'numeric',
    month: 'short',
    timeZone: 'UTC',
  });
}

const PageHeader: React.FC<{
  title: string;
  description?: string;
  actions?: React.ReactNode;
}> = ({ title, description, actions }) => (
  <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
    <div className="min-w-0">
      <h1 className="text-xl font-semibold leading-tight tracking-[-0.01em] text-[var(--text)] dark:text-white">{title}</h1>
      {description && <p className={`text-[13px] mt-1 ${MUTED}`}>{description}</p>}
    </div>
    {actions && <div className="flex flex-wrap items-center gap-2 shrink-0">{actions}</div>}
  </div>
);

const SectionTitle: React.FC<{
  children: React.ReactNode;
  actions?: React.ReactNode;
  inset?: boolean;
}> = ({ children, actions, inset }) => (
  <div
    className={
      inset ? 'flex flex-wrap items-center justify-between gap-2' : PANEL_HD
    }
  >
    <h2 className="text-sm font-semibold text-[var(--text)] dark:text-[var(--text)]">{children}</h2>
    {actions}
  </div>
);

const EmptyState: React.FC<{
  icon: React.ReactNode;
  title: string;
  description?: string;
}> = ({ icon, title, description }) => (
  <div className={`flex max-w-[calc(100vw-3rem)] flex-col items-start justify-center gap-1.5 px-5 py-10 text-left sm:mx-auto sm:max-w-none sm:items-center sm:text-center ${MUTED}`}>
    <span className="mb-1 text-[var(--text-muted)]">{icon}</span>
    <p className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">{title}</p>
    {description && <p className="text-[13px] max-w-sm leading-relaxed">{description}</p>}
  </div>
);

const SkeletonRows: React.FC<{ cols: number; rows?: number }> = ({ cols, rows = 6 }) => (
  <>
    {Array.from({ length: rows }).map((_, r) => (
      <tr key={r} className="border-t border-[var(--border)] dark:border-[var(--border)]">
        <td colSpan={cols} className="px-4 py-3">
          <div className="h-3 w-full animate-pulse rounded-md bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5" />
        </td>
      </tr>
    ))}
  </>
);

const AdminModal: React.FC<{
  title: string;
  description?: string;
  onClose: () => void;
  children: React.ReactNode;
  wide?: boolean;
}> = ({ title, description, onClose, children, wide = false }) => {
  const dialogRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useFocusTrap(dialogRef, true, () => closeRef.current());

  return (
    <div
      className="am-fade fixed inset-0 z-50 flex items-end justify-center overflow-y-auto bg-black/50 p-0 sm:items-center sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-label={title}
    >
      <div
        ref={dialogRef}
        className={`am-sheet sm:am-pop my-auto max-h-[92dvh] w-full overflow-y-auto overscroll-contain ${wide ? 'sm:max-w-3xl' : 'sm:max-w-md'} rounded-t-lg border border-[var(--border)] bg-[var(--surface)] shadow-[0_8px_24px_rgba(9,9,11,0.08)] dark:border-[var(--border)] dark:bg-[var(--surface)] sm:rounded-lg`}
      >
        <div className="flex items-start justify-between gap-3 px-5 pt-5">
          <div className="min-w-0">
            <h3 className="text-sm font-semibold tracking-[-0.01em] break-words text-[var(--text)] dark:text-white">{title}</h3>
            {description && <p className={`text-[13px] mt-1 break-words ${MUTED}`}>{description}</p>}
          </div>
          <button
            type="button"
            onClick={onClose}
            className={btnIcon('ghost')}
            aria-label="Close dialog"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="max-h-[80dvh] overflow-y-auto p-5 pt-4">{children}</div>
      </div>
    </div>
  );
};

const StatusBadge: React.FC<{ active: boolean }> = ({ active }) => (
  <span className={active ? BADGE_OK : BADGE_BAD}>{active ? 'Active' : 'Suspended'}</span>
);

/* Change password form for the signed-in panel admin (POST /api/v1/auth/change-password). */
interface ChangePasswordNotify {
  (msg: string, type?: 'success' | 'error' | 'info'): void;
}

const ChangePasswordForm: React.FC<{ onNotify: ChangePasswordNotify }> = ({ onNotify }) => {
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [busy, setBusy] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!currentPassword) {
      onNotify('Current password is required', 'error');
      return;
    }
    if (newPassword.length < 10) {
      onNotify('New password must be at least 10 characters', 'error');
      return;
    }
    if (newPassword !== confirmPassword) {
      onNotify('New passwords do not match', 'error');
      return;
    }
    setBusy(true);
    try {
      await changePassword({ current_password: currentPassword, new_password: newPassword });
      onNotify('Password changed', 'success');
      setCurrentPassword('');
      setNewPassword('');
      setConfirmPassword('');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Password change failed', 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={`${PANEL} overflow-hidden`}>
      <SectionTitle>Change password</SectionTitle>
      <form className="max-w-md space-y-4 px-5 py-5" onSubmit={(e) => void handleSubmit(e)}>
        <div>
          <label className={LABEL} htmlFor="cp-current-password">
            Current password
          </label>
          <input
            id="cp-current-password"
            type="password"
            autoComplete="current-password"
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            className={INPUT}
          />
        </div>
        <div>
          <label className={LABEL} htmlFor="cp-new-password">
            New password
          </label>
          <input
            id="cp-new-password"
            type="password"
            autoComplete="new-password"
            value={newPassword}
            onChange={(e) => setNewPassword(e.target.value)}
            className={INPUT}
          />
        </div>
        <div>
          <label className={LABEL} htmlFor="cp-confirm-password">
            Confirm new password
          </label>
          <input
            id="cp-confirm-password"
            type="password"
            autoComplete="new-password"
            value={confirmPassword}
            onChange={(e) => setConfirmPassword(e.target.value)}
            className={INPUT}
          />
        </div>
        <p className="text-[12px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">New password must be at least 10 characters.</p>
        <div>
          <button type="submit" className={btn('primary')} disabled={busy}>
            {busy ? 'Changing…' : 'Change password'}
          </button>
        </div>
      </form>
    </div>
  );
};

/* Custom table: hairline row rules, no zebra, generous cells; narrow
   screens hide low-priority columns and wrap the rest instead of scrolling. */
const T = {
  row: 'border-t border-[var(--border)] transition-colors hover:bg-[var(--surface-muted)]/60 dark:border-[var(--border)] dark:hover:bg-[var(--surface)]/[0.03]',
  primary: 'text-[var(--text)]',
  cell: 'px-5 py-3 align-middle',
  actions: 'px-5 py-3 text-right align-middle',
};
const TABLE =
  'w-full border-collapse text-left text-sm text-[var(--text)] dark:text-[var(--text-secondary)]';
/* For small tables inside half-width panels: fit the panel, never clip. */
const TABLE_FIT =
  'am-table-fit w-full border-collapse text-left text-sm text-[var(--text)] dark:text-[var(--text-secondary)]';
const TH = 'border-b border-[var(--border)] bg-[var(--surface)] px-5 py-2.5 first:pl-5 text-[11px] font-medium tracking-[0.01em] text-[var(--text-muted)] dark:border-[var(--border)] dark:text-[var(--text-muted)]';
const TD = 'px-5 py-3 align-middle break-words text-sm';
const CODE = 'font-mono text-[13px] tabular-nums';

export const AdminPanel: React.FC<AdminPanelProps> = ({
  theme,
  onToggleTheme,
  onSwitchToWebmail,
  onNotify,
}) => {
  const [activeTab, setActiveTabState] = useState<AdminTab>(
    () => adminTabFromPath(window.location.pathname) as AdminTab,
  );
  // Section switches are real URLs (deep-link, refresh, back/forward).
  const setActiveTab = useCallback((tab: AdminTab) => {
    setActiveTabState(tab);
    const path = adminPathForTab(tab, getSecurityToken());
    if (window.location.pathname !== path) {
      window.history.pushState({}, '', path);
    }
  }, []);
  useEffect(() => {
    const onPop = () =>
      setActiveTabState(adminTabFromPath(window.location.pathname) as AdminTab);
    window.addEventListener('popstate', onPop);
    return () => window.removeEventListener('popstate', onPop);
  }, []);
  const { locale, setLocale, t } = useI18n();
  const [isMobileNavOpen, setIsMobileNavOpen] = useState(false);

  // Mobile nav drawer a11y: Escape closes, initial focus moves inside,
  // focus returns to opener on close.
  const mobileNavDialogRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!isMobileNavOpen) return;
    const opener = document.activeElement as HTMLElement | null;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setIsMobileNavOpen(false);
    };
    document.addEventListener('keydown', onKey);
    const prevOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    const first = mobileNavDialogRef.current?.querySelector<HTMLElement>(
      'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
    );
    first?.focus();
    return () => {
      document.removeEventListener('keydown', onKey);
      document.body.style.overflow = prevOverflow;
      if (opener && document.contains(opener)) opener.focus();
    };
  }, [isMobileNavOpen]);

  // Auth gate
  const [authed, setAuthed] = useState(() => !!getToken());
  const [serverInfo, setServerInfo] = useState<ServerInfo | null>(null);
  // WHM-style tab title: [node] Server Admin · AffinMail. Before login the
  // URL host label stands in; after login the real server hostname wins.
  useEffect(() => {
    document.title = serverAdminTitle(
      serverInfo?.hostnameLabel ?? hostnameLabel(window.location.hostname),
    );
  }, [serverInfo]);
  // cpsess URL must match this session's security token; a wrong/old
  // token sends the user back to sign-in. No prefix: add it in place.
  useEffect(() => {
    if (!authed) return;
    const sec = getSecurityToken();
    if (!sec) return;
    const urlTok = cpsessFromPath(window.location.pathname);
    if (urlTok && urlTok !== sec) {
      clearToken();
      setAuthed(false);
      window.history.replaceState({}, '', '/overview');
      return;
    }
    if (!urlTok) {
      window.history.replaceState(
        {},
        '',
        adminPathForTab(adminTabFromPath(window.location.pathname), sec),
      );
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [authed]);
  useEffect(() => {
    if (!authed) return;
    let cancelled = false;
    const load = () =>
      getServerInfo()
        .then((info) => { if (!cancelled && info) setServerInfo(info); })
        .catch(() => { /* card simply stays hidden */ });
    void load();
    const id = window.setInterval(load, 30000);
    return () => { cancelled = true; window.clearInterval(id); };
  }, [authed]);
  const [usernameInput, setUsernameInput] = useState('');
  const [passwordInput, setPasswordInput] = useState('');
  const [authError, setAuthError] = useState('');
  const [authBusy, setAuthBusy] = useState(false);
  const [showAdminPassword, setShowAdminPassword] = useState(false);

  // Data
  const [loading, setLoading] = useState(false);
  const [domains, setDomains] = useState<DomainRow[]>([]);
  const [mailboxes, setMailboxes] = useState<MailboxRow[]>([]);
  const [mailboxFilter, setMailboxFilter] = useState('');
  const [domainFilter, setDomainFilter] = useState('');
  const [ipPools, setIpPools] = useState<IpPoolRow[]>([]);
  const [storage, setStorage] = useState<StorageStatus | null>(null);
  const [healthData, setHealthData] = useState<Health | null>(null);
  const [stats, setStats] = useState<AdminStats | null>(null);
  const [apiKeys, setApiKeys] = useState<ApiKeyRow[]>([]);
  const [apiKeyName, setApiKeyName] = useState('');
  const [apiKeyScopes, setApiKeyScopes] = useState<string[]>([]);
  const [apiKeyBusy, setApiKeyBusy] = useState(false);

  // Destructive-action confirm dialog: holds the pending action and its copy.
  const [confirmRequest, setConfirmRequest] = useState<{
    message: string;
    description?: string;
    actionText?: string;
    run: () => Promise<void>;
  } | null>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);
  const [domainError, setDomainError] = useState('');

  // Modals
  const [showAddDomainModal, setShowAddDomainModal] = useState(false);
  const [newDomainName, setNewDomainName] = useState('');
  const [newDomainIp, setNewDomainIp] = useState('');
  // One-time owner credential from the last domain create. Shown once, kept in
  // memory only, never re-fetched — cleared on dismiss.
  const [ownerCredential, setOwnerCredential] = useState<{
    domain: string;
    email: string;
    password: string;
  } | null>(null);

  const [selectedDnsDomain, setSelectedDnsDomain] = useState<string | null>(null);
  const [deliv, setDeliv] = useState<Deliverability | null>(null);
  const [delivLoading, setDelivLoading] = useState(false);
  const [bounces, setBounces] = useState<BouncesReport | null>(null);
  const [bouncesLoading, setBouncesLoading] = useState(false);
  const [suspensions, setSuspensions] = useState<DomainSuspension[]>([]);
  const [suspensionsLoading, setSuspensionsLoading] = useState(false);
  const [suspendEvalResult, setSuspendEvalResult] = useState<AutoSuspendEvaluateResponse | null>(null);
  const [catchAllInput, setCatchAllInput] = useState('');

  const [showAddMailboxModal, setShowAddMailboxModal] = useState(false);
  const [newMailboxUser, setNewMailboxUser] = useState('');
  const [newMailboxDomain, setNewMailboxDomain] = useState('');
  const [newMailboxPass, setNewMailboxPass] = useState('');
  const [newMailboxQuota, setNewMailboxQuota] = useState('5120');

  const [showAddIpModal, setShowAddIpModal] = useState(false);
  const [newIpAddress, setNewIpAddress] = useState('');
  const [newIpRdns, setNewIpRdns] = useState('');
  const [newIpType, setNewIpType] = useState<'shared' | 'dedicated'>('shared');
  const [assignModal, setShowAssignModal] = useState<{ domain: string; ip: string } | null>(null);

  const logout = useCallback((msg?: string) => {
    void adminLogout();
    clearToken();
    window.history.replaceState({}, '', '/overview');
    setAuthed(false);
    setDomains([]);
    setMailboxes([]);
    setIpPools([]);
    setStorage(null);
    setHealthData(null);
    if (msg) onNotify(msg, 'error');
  }, [onNotify]);

  const fail = useCallback((e: unknown) => {
    if (isAuthError(e)) {
      logout('Session expired — sign in again');
    } else {
      onNotify(e instanceof Error ? e.message : 'Request failed', 'error');
    }
  }, [logout, onNotify]);

  const loadData = useCallback(async () => {
    setLoading(true);
    try {
      const [d, m, ip, st, h, keys] = await Promise.all([
        listDomains(),
        listMailboxes(),
        listIpPools(),
        getStorage(),
        apiHealth(),
        listApiKeys(),
      ]);
      const poolById = new Map(ip.ipPools.map((p) => [p.id, p]));
      setDomains(
        d.domains.map((dom: Domain): DomainRow => {
          const pool = dom.assignedIpId ? poolById.get(dom.assignedIpId) : undefined;
          return {
            id: dom.domain,
            name: dom.domain,
            mailboxesCount: dom.mailboxCount ?? m.mailboxes.filter((mb) => (mb.domain ?? mb.email.split('@')[1]) === dom.domain).length,
            diskUsed: fmtBytes(m.mailboxes.filter((mb) => (mb.domain ?? mb.email.split('@')[1]) === dom.domain).reduce((sum, mb) => sum + (mb.quotaUsedBytes || 0), 0)),
            diskLimit: fmtBytes(dom.diskQuotaMb * 1024 * 1024),
            ipType: pool?.pool_type ?? 'shared',
            assignedIp: pool?.ip_address ?? null,
            dkimStatus: dom.dkimPublicKey ? 'active' : 'missing',
            status: dom.isActive ? 'active' : 'inactive',
          };
        })
      );
      setMailboxes(
        m.mailboxes.map((mb: Mailbox): MailboxRow => ({
          id: mb.id,
          email: mb.email,
          domain: mb.domain ?? mb.email.split('@')[1] ?? '',
          quota: mb.quotaLimitMb > 0 ? (mb.quotaLimitMb >= 1024 ? `${(mb.quotaLimitMb / 1024).toFixed(mb.quotaLimitMb % 1024 === 0 ? 0 : 1)} GB` : `${mb.quotaLimitMb} MB`) : 'Unlimited',
          quotaMb: mb.quotaLimitMb,
          isServerOnly: mb.id.startsWith('stalwart:'),
          used: fmtBytes(mb.quotaUsedBytes),
          route: mb.outboundRoute || 'direct',
          status: (mb.status || 'active').toLowerCase(),
        }))
      );
      setIpPools(
        ip.ipPools.map((p: IpPool): IpPoolRow => ({
          id: p.id,
          ip: p.ip_address,
          type: p.pool_type,
          rdns: p.rdns_hostname,
          domainsCount: p.current_allocations,
          rblClean: !p.is_blacklisted,
          warmupDay: 0,
        }))
      );
      setStorage(st);
      setHealthData(h);
      setApiKeys(keys.map((k: ApiKeyRow) => k));
      void getStats()
        .then(setStats)
        .catch(() => {});
      setNewMailboxDomain((prev) => prev || d.domains[0]?.domain || '');
    } catch (e) {
      fail(e);
    } finally {
      setLoading(false);
    }
  }, [fail]);

  useEffect(() => {
    if (authed) void loadData();
  }, [authed, loadData]);

  useEffect(() => {
    if (!selectedDnsDomain) return;
    let cancelled = false;
    setDelivLoading(true);
    setDeliv(null);
    getDeliverability(selectedDnsDomain)
      .then((r) => {
        if (!cancelled) {
          setDeliv(r);
          setCatchAllInput(r.catchAllAddress ?? '');
        }
      })
      .catch((e) => {
        if (!cancelled) fail(e);
      })
      .finally(() => {
        if (!cancelled) setDelivLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedDnsDomain, fail]);

  const loadBounces = useCallback(async () => {
    setBouncesLoading(true);
    setBounces(null);
    try {
      const r = await getAdminBounces();
      setBounces(r);
    } catch (e) {
      fail(e);
    } finally {
      setBouncesLoading(false);
    }
  }, [fail]);

  const loadSuspensions = useCallback(async () => {
    setSuspensionsLoading(true);
    setSuspensions([]);
    try {
      const list = await listDomains();
      const results = await Promise.all(
        list.domains.map((d) => getDomainSuspension(d.domain))
      );
      setSuspensions(results.filter((r) => r.outbound_suspended));
    } catch (e) {
      fail(e);
    } finally {
      setSuspensionsLoading(false);
    }
  }, [fail]);

  const handleEvaluateAutoSuspend = useCallback(async () => {
    setSuspensionsLoading(true);
    try {
      const r = await evaluateAutoSuspend();
      setSuspendEvalResult(r);
      onNotify(
        `Evaluated: ${(r.suspended_domains ?? []).length} suspended, ` +
        `${(r.manual_review_domains ?? []).length} manual review`,
        'info'
      );
      await loadSuspensions();
    } catch (e) {
      fail(e);
    } finally {
      setSuspensionsLoading(false);
    }
  }, [fail, onNotify, loadSuspensions]);

  const handleUnsuspendDomain = useCallback(async (domain: string) => {
    setConfirmRequest({
      message: `Unsuspend domain ${domain}? Outbound sending will resume immediately.`,
      actionText: 'Unsuspend',
      run: async () => {
        try {
          await unsuspendDomain(domain);
          onNotify(`Domain ${domain} unsuspended`, 'success');
          await loadSuspensions();
        } catch (e) {
          fail(e);
        }
      },
    });
  }, [fail, onNotify, loadSuspensions]);

  useEffect(() => {
    if (authed && activeTab === 'bounces') void loadBounces();
  }, [authed, activeTab, loadBounces]);

  useEffect(() => {
    if (authed && activeTab === 'suspensions') void loadSuspensions();
  }, [authed, activeTab, loadSuspensions]);

  const handleLogin = async () => {
    const username = usernameInput.trim();
    if (!username || !passwordInput) {
      setAuthError('Enter the server administrator username and password');
      document.getElementById(!username ? 'admin-username' : 'admin-password')?.focus();
      return;
    }
    setAuthBusy(true);
    setAuthError('');
    try {
      await adminLogin(username, passwordInput);
      await storePasswordCredential(username, passwordInput);
      setPasswordInput('');
      window.history.replaceState(
        {},
        '',
        adminPathForTab(activeTab, getSecurityToken()),
      );
      setAuthed(true);
    } catch (e) {
      setAuthError(e instanceof Error ? e.message : 'Sign-in failed');
      document.getElementById('admin-password')?.focus();
    } finally {
      setAuthBusy(false);
    }
  };

  const handleCreateDomain = async () => {
    if (!newDomainName.trim() || !/^([a-z0-9-]+\.)+[a-z]{2,}$/i.test(newDomainName.trim())) {
      setDomainError('Enter a valid domain name, for example acme-corp.com.');
      document.getElementById('new-domain')?.focus();
      return;
    }
    setDomainError('');
    const name = newDomainName.toLowerCase().trim();
    try {
      const result = await createDomain({ domain: name });
      if (newDomainIp) {
        await assignIpPool(name, newDomainIp);
      }
      setNewDomainName('');
      setNewDomainIp('');
      setShowAddDomainModal(false);
      if (result.ownerLogin) {
        setOwnerCredential({
          domain: name,
          email: result.ownerLogin.email,
          password: result.ownerLogin.temporary_password,
        });
        onNotify(`Domain ${name} provisioned with a one-time owner login`, 'success');
      } else {
        setOwnerCredential(null);
        onNotify(
          result.ownerExists
            ? `Domain ${name} provisioned — existing owner login kept`
            : `Domain ${name} provisioned with 2048-bit DKIM keys`,
          'success'
        );
      }
      await loadData();
    } catch (e) {
      fail(e);
    }
  };

  const handleDeleteDomain = async (name: string) => {
    setConfirmRequest({
      message: `Delete domain ${name}?`,
      description: 'All mailboxes and mail for this domain will be permanently deleted. This cannot be undone.',
      actionText: 'Delete',
      run: async () => {
        try {
          await deleteDomain(name);
          onNotify(`Domain ${name} removed`, 'success');
          await loadData();
        } catch (e) {
          fail(e);
        }
      },
    });
  };

  const handleAssignIp = async (name: string, ip: string) => {
    if (!ip) return;
    try {
      const r = await assignIpToDomain(name, ip);
      onNotify(
        r.previousDomainsOnIp > 0
          ? `IP ${ip} assigned to ${name} — ${r.previousDomainsOnIp} other domain(s) already use this IP`
          : `IP ${ip} assigned to ${name}`,
        'success'
      );
      setShowAssignModal(null);
      await loadData();
    } catch (e) {
      fail(e);
    }
  };

  const handleCreateMailbox = async () => {
    if (!newMailboxUser.trim() || !newMailboxPass.trim() || !newMailboxDomain) {
      onNotify('Username, domain, and password are required', 'error');
      return;
    }
    const fullEmail = `${newMailboxUser.trim()}@${newMailboxDomain}`;
    try {
      await createMailbox({
        email: fullEmail,
        password: newMailboxPass,
        quotaLimitMb: Number(newMailboxQuota) || 5120,
        outboundRoute: 'direct',
      });
      setNewMailboxUser('');
      setNewMailboxPass('');
      setShowAddMailboxModal(false);
      onNotify(`Mailbox ${fullEmail} created`, 'success');
      await loadData();
    } catch (e) {
      fail(e);
    }
  };

  const handleToggleMailboxStatus = async (mb: MailboxRow) => {
    if (mb.isServerOnly) {
      onNotify('This mailbox is managed on the mail server itself', 'error');
      return;
    }
    const next = mb.status === 'active' ? 'suspended' : 'active';
    try {
      await setMailboxStatus(mb.id, next);
      onNotify(`Mailbox ${mb.email} ${next}`, 'info');
      await loadData();
    } catch (e) {
      fail(e);
    }
  };

  const handleDeleteMailbox = async (mb: MailboxRow) => {
    if (mb.isServerOnly) {
      onNotify('This mailbox is managed on the mail server itself', 'error');
      return;
    }
    setConfirmRequest({
      message: `Delete mailbox ${mb.email}?`,
      description: 'All messages in this mailbox will be permanently deleted. This cannot be undone.',
      actionText: 'Delete',
      run: async () => {
        try {
          await deleteMailbox(mb.id);
          onNotify(`Mailbox ${mb.email} deleted`, 'success');
          await loadData();
        } catch (e) {
          fail(e);
        }
      },
    });
  };

  const handleCreateIpPool = async () => {
    if (!newIpAddress.trim() || !newIpRdns.trim()) {
      onNotify('IP address and rDNS hostname are required', 'error');
      return;
    }
    try {
      await createIpPool({
        ip_address: newIpAddress.trim(),
        pool_type: newIpType,
        rdns_hostname: newIpRdns.trim(),
      });
      setNewIpAddress('');
      setNewIpRdns('');
      setShowAddIpModal(false);
      onNotify(`Outbound IP ${newIpAddress.trim()} bound`, 'success');
      await loadData();
    } catch (e) {
      fail(e);
    }
  };

  // Aliases
  const [aliases, setAliases] = useState<Alias[]>([]);
  const [newAliasSource, setNewAliasSource] = useState('');
  const [newAliasDest, setNewAliasDest] = useState('');

  const loadAliases = useCallback(async () => {
    try {
      const r = await listAliases();
      setAliases(r.aliases);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'aliases') void loadAliases();
  }, [authed, activeTab, loadAliases]);

  const handleCreateAlias = async () => {
    const source = newAliasSource.trim().toLowerCase();
    const destination = newAliasDest.trim().toLowerCase();
    if (!source || !destination) {
      onNotify('Source and destination addresses are required', 'error');
      return;
    }
    try {
      await createAlias(source, destination);
      setNewAliasSource('');
      setNewAliasDest('');
      onNotify(`Alias ${source} → ${destination} created`, 'success');
      await loadAliases();
    } catch (e) {
      fail(e);
    }
  };

  const handleDeleteAlias = async (a: Alias) => {
    setConfirmRequest({
      message: `Delete alias ${a.source_address}?`,
      description: 'Mail sent to this alias will no longer be delivered.',
      actionText: 'Delete',
      run: async () => {
        try {
          await deleteAlias(a.id);
          onNotify(`Alias ${a.source_address} removed`, 'success');
          await loadAliases();
        } catch (e) {
          fail(e);
        }
      },
    });
  };

  // API keys
  const handleCreateApiKey = async () => {
    const name = apiKeyName.trim();
    if (!name) {
      onNotify('Key name is required', 'error');
      return;
    }
    setApiKeyBusy(true);
    try {
      await createApiKey({ name, scopes: apiKeyScopes.length ? apiKeyScopes : ['mailbox:read'] });
      setApiKeyName('');
      setApiKeyScopes([]);
      onNotify(`API key ${name} created`, 'success');
      const keys = await listApiKeys();
      setApiKeys(keys);
    } catch (e) {
      fail(e);
    } finally {
      setApiKeyBusy(false);
    }
  };

  const handleDeleteApiKey = async (id: string) => {
    setConfirmRequest({
      message: `Delete API key ${apiKeys.find((k) => k.id === id)?.name ?? id}?`,
      description: 'Tools using this key will stop working immediately.',
      actionText: 'Delete',
      run: async () => {
        try {
          await deleteApiKey(id);
          onNotify('API key removed', 'success');
          const keys = await listApiKeys();
          setApiKeys(keys);
        } catch (e) {
          fail(e);
        }
      },
    });
  };

  const handleRotateApiKey = async (id: string) => {
    setConfirmRequest({
      message: `Rotate API key ${apiKeys.find((k) => k.id === id)?.name ?? id}?`,
      description: 'The current key will stop working. Update your tools with the new key.',
      actionText: 'Rotate',
      run: async () => {
        try {
          await rotateApiKey(id);
          onNotify('API key rotated', 'success');
          const keys = await listApiKeys();
          setApiKeys(keys);
        } catch (e) {
          fail(e);
        }
      },
    });
  };

  // Mail queue
  const [queueItems, setQueueItems] = useState<QueuedMessage[]>([]);
  const [queueLoading, setQueueLoading] = useState(false);

  const loadQueue = useCallback(async () => {
    setQueueLoading(true);
    try {
      const r = await getQueue();
      setQueueItems(r.messages);
    } catch (e) {
      fail(e);
    } finally {
      setQueueLoading(false);
    }
  }, [fail]);

  useEffect(() => {
    if (authed) void loadQueue();
  }, [authed, loadQueue]);

  // Poll the notification badge while the panel is open (F-009).
  useEffect(() => {
    if (!authed) return;
    let stop = false;
    const tick = () => {
      getNotifications()
        .then((r) => {
          if (!stop) {
            setNotifUnread(r.unread);
            setNotifs(r.notifications);
            setNotifDelivery(r.delivery);
          }
        })
        .catch(() => {});
    };
    tick();
    const iv = window.setInterval(tick, 30000);
    return () => {
      stop = true;
      window.clearInterval(iv);
    };
  }, [authed]);

  const handleQueueDelete = async (item: QueuedMessage) => {
    setConfirmRequest({
      message: `Remove queued message ${item.id} from the queue?`,
      actionText: 'Remove',
      run: async () => {
        try {
          await deleteQueuedMessage(item.id);
          onNotify('Queued message removed', 'info');
          await loadQueue();
        } catch (e) {
          fail(e);
        }
      },
    });
  };

  const handleQueueRetry = async (item: QueuedMessage) => {
    try {
      await retryQueuedMessage(item.id);
      onNotify('Queued message rescheduled for immediate delivery', 'success');
      await loadQueue();
    } catch (e) {
      fail(e);
    }
  };

  /* ---------------------------------------- Module A + B: infra state */

  // F-011 servers
  const [servers, setServers] = useState<ServerNode[]>([]);
  const [showAddNodeModal, setShowAddNodeModal] = useState(false);
  const [nodeHostname, setNodeHostname] = useState('');
  const [nodeIp, setNodeIp] = useState('');
  const [nodeLocation, setNodeLocation] = useState('');
  const [nodeRole, setNodeRole] = useState('all-in-one');

  const loadServers = useCallback(async () => {
    try {
      const r = await listServers();
      setServers(r.servers);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'servers') void loadServers();
  }, [authed, activeTab, loadServers]);

  const handleCreateNode = async () => {
    if (!nodeHostname.trim() || !nodeIp.trim()) {
      onNotify('Hostname and primary IP are required', 'error');
      return;
    }
    try {
      const r = await createServer({
        hostname: nodeHostname.trim(),
        primary_ip: nodeIp.trim(),
        location: nodeLocation.trim() || undefined,
        role: nodeRole,
      });
      onNotify(r.note, 'info');
      setNodeHostname('');
      setNodeIp('');
      setNodeLocation('');
      setShowAddNodeModal(false);
      await loadServers();
    } catch (e) {
      fail(e);
    }
  };

  const handleNodeStatus = async (n: ServerNode, status: string) => {
    try {
      await setServerStatus(n.id, status);
      onNotify(`${n.hostname} → ${status}`, 'info');
      await loadServers();
    } catch (e) {
      fail(e);
    }
  };

  // F-013 warmup
  const [warmups, setWarmups] = useState<Warmup[]>([]);
  const [warmupDomain, setWarmupDomain] = useState('');
  const [warmupIp, setWarmupIp] = useState('');
  const [warmupPlan, setWarmupPlan] = useState<'conservative' | 'standard' | 'aggressive'>('standard');

  const loadWarmups = useCallback(async () => {
    try {
      const r = await listWarmups();
      setWarmups(r.warmups);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'deliverability') void loadWarmups();
  }, [authed, activeTab, loadWarmups]);

  const handleStartWarmup = async () => {
    if (!warmupDomain.trim() || !warmupIp.trim()) {
      onNotify('Domain and IP are required', 'error');
      return;
    }
    try {
      await startWarmup({
        domain: warmupDomain.trim(),
        ip_address: warmupIp.trim(),
        plan: warmupPlan,
      });
      onNotify(`Warmup started for ${warmupDomain.trim()} on ${warmupIp.trim()}`, 'success');
      setWarmupDomain('');
      setWarmupIp('');
      await loadWarmups();
    } catch (e) {
      fail(e);
    }
  };

  const handleWarmupPauseResume = async (w: Warmup) => {
    try {
      if (w.completed) {
        await resumeWarmup(w.id);
        onNotify(`Warmup ${w.domain} resumed`, 'success');
      } else {
        await pauseWarmup(w.id);
        onNotify(`Warmup ${w.domain} paused`, 'info');
      }
      await loadWarmups();
    } catch (e) {
      fail(e);
    }
  };

  // F-015 rotation
  const [rotationPools, setRotationPools] = useState<RotationPool[]>([]);
  const [pickDomain, setPickDomain] = useState('');
  const [pickResult, setPickResult] = useState<string | null>(null);

  const loadRotation = useCallback(async () => {
    try {
      const r = await getRotation();
      setRotationPools(r.pools);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'ippools') void loadRotation();
  }, [authed, activeTab, loadRotation]);

  const handleSetStrategy = async (pool: string, strategy: string) => {
    try {
      const r = await setRotation({ pool, strategy });
      onNotify(r.note, 'info');
      await loadRotation();
    } catch (e) {
      fail(e);
    }
  };

  const handlePickIp = async () => {
    if (pickDomain.trim().length < 3) {
      onNotify('Enter a sender domain', 'error');
      return;
    }
    try {
      const r = await pickRotation({ sender_domain: pickDomain.trim() });
      setPickResult(`${r.senderDomain} → ${r.ip} (${r.strategy})`);
    } catch (e) {
      fail(e);
    }
  };

  // F-014 / F-017 IP details + rDNS
  const [ipDetails, setIpDetails] = useState<IpDetail[]>([]);
  const [rdnsEdit, setRdnsEdit] = useState<{ ip: string; info: RdnsInfo } | null>(null);
  const [rdnsValue, setRdnsValue] = useState('');

  const loadIpDetails = useCallback(async () => {
    try {
      const r = await listIps();
      setIpDetails(r.ips);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'deliverability') void loadIpDetails();
  }, [authed, activeTab, loadIpDetails]);

  const openRdns = async (ip: string) => {
    try {
      const info = await getRdns(ip);
      setRdnsEdit({ ip, info });
      setRdnsValue(info.rdns);
    } catch (e) {
      fail(e);
    }
  };

  const handleSaveRdns = async () => {
    if (!rdnsEdit) return;
    if (!rdnsValue.trim()) {
      onNotify('Enter an rDNS hostname', 'error');
      return;
    }
    try {
      const r = await setRdns(rdnsEdit.ip, rdnsValue.trim());
      if (r.warning) {
        onNotify(String(r.warning), 'error');
      } else {
        onNotify(`rDNS for ${rdnsEdit.ip} saved and forward-confirmed`, 'success');
      }
      setRdnsEdit(null);
      await loadIpDetails();
    } catch (e) {
      fail(e);
    }
  };

  // F-016 blacklist
  const [blIps, setBlIps] = useState<BlacklistIp[]>([]);
  const [blEvents, setBlEvents] = useState<BlacklistEvent[]>([]);

  const loadBlacklist = useCallback(async () => {
    try {
      const r = await getBlacklist();
      setBlIps(r.ips);
      setBlEvents(r.events);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'deliverability') void loadBlacklist();
  }, [authed, activeTab, loadBlacklist]);

  // Mail security (F-035..F-046)
  const [secDkim, setSecDkim] = useState<SecurityDkim | null>(null);
  const [secDmarc, setSecDmarc] = useState<SecurityDmarc | null>(null);
  const [secMtaSts, setSecMtaSts] = useState<SecurityMtaSts | null>(null);
  const [secTlsRpt, setSecTlsRpt] = useState<SecurityTlsRpt | null>(null);
  const [secArc, setSecArc] = useState<SecurityLive | null>(null);
  const [secCerts, setSecCerts] = useState<SecurityCerts | null>(null);
  const [secSpam, setSecSpam] = useState<SecuritySpam | null>(null);
  const [secBrute, setSecBrute] = useState<SecurityBruteforce | null>(null);
  const [secDomain, setSecDomain] = useState('');
  const [secBusy, setSecBusy] = useState(false);
  const [secMsg, setSecMsg] = useState('');

  const loadSecurityGlobal = useCallback(async () => {
    try {
      const [dkim, arc, certs, spam, brute] = await Promise.all([
        getSecurityDkim(),
        getSecurityArc(),
        getSecurityCertificates(),
        getSecuritySpam(),
        getSecurityBruteforce(),
      ]);
      setSecDkim(dkim);
      setSecArc(arc);
      setSecCerts(certs);
      setSecSpam(spam);
      setSecBrute(brute);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  const loadSecurityDomain = useCallback(
    async (domain: string) => {
      if (!domain) return;
      try {
        const [dmarc, mtasts, tlsrpt] = await Promise.all([
          getSecurityDmarc(domain),
          getSecurityMtaSts(domain),
          getSecurityTlsRpt(domain),
        ]);
        setSecDmarc(dmarc);
        setSecMtaSts(mtasts);
        setSecTlsRpt(tlsrpt);
      } catch (e) {
        fail(e);
      }
    },
    [fail],
  );

  useEffect(() => {
    if (authed && activeTab === 'security') {
      void loadSecurityGlobal();
      void loadSecurityDomain(secDomain || domains[0]?.name || '');
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [authed, activeTab, secDomain]);

  const handleSecRotateDkim = async () => {
    const domain = (secDomain || domains[0]?.name || '').trim();
    if (!domain) return;
    setSecBusy(true);
    setSecMsg('');
    try {
      const r = await rotateSecurityDkim(domain);
      setSecMsg(String(r.message ?? r.note ?? 'Rotation requested. Refresh to see the new key.'));
      await loadSecurityGlobal();
    } catch (e) {
      fail(e);
    } finally {
      setSecBusy(false);
    }
  };

  // F-008 login activity
  const [loginRows, setLoginRows] = useState<LoginEventRow[]>([]);
  const [sessionRows, setSessionRows] = useState<AdminSessionRow[]>([]);
  const [loginGeoNote, setLoginGeoNote] = useState('');

  const loadLoginLog = useCallback(async () => {
    try {
      const r = await getLoginLog();
      setLoginRows(r.logins);
      setSessionRows(r.sessions);
      setLoginGeoNote(r.note);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'activity') void loadLoginLog();
  }, [authed, activeTab, loadLoginLog]);

  const handleRevokeSession = (s: AdminSessionRow) => {
    setConfirmRequest({
      message: `Force logout ${s.username}?`,
      description: 'Their current admin session will end immediately and they will need to sign in again.',
      actionText: 'Force logout',
      run: async () => {
        await revokeSession(s.id);
        onNotify(`Session for ${s.username} revoked`, 'success');
        await loadLoginLog();
      },
    });
  };

  // F-009 notifications
  const [notifs, setNotifs] = useState<NotifItem[]>([]);
  const [notifUnread, setNotifUnread] = useState(0);
  const [notifDelivery, setNotifDelivery] = useState('');
  const [notifRules, setNotifRulesState] = useState<NotifRules | null>(null);
  const [ruleQueue, setRuleQueue] = useState('500');
  const [ruleDisk, setRuleDisk] = useState('80');
  const [ruleUptime, setRuleUptime] = useState('99');

  const loadNotifs = useCallback(async () => {
    try {
      const r = await getNotifications();
      setNotifs(r.notifications);
      setNotifUnread(r.unread);
      setNotifDelivery(r.delivery);
      setNotifRulesState(r.rules);
      setRuleQueue(String(r.rules.queue_warn));
      setRuleDisk(String(r.rules.disk_warn_pct));
      setRuleUptime(String(r.rules.uptime_warn_pct));
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'notifications') void loadNotifs();
  }, [authed, activeTab, loadNotifs]);

  const handleSaveRules = async () => {
    try {
      await setNotifRules({
        queue_warn: Number(ruleQueue) || 500,
        disk_warn_pct: Number(ruleDisk) || 80,
        uptime_warn_pct: Number(ruleUptime) || 99,
      });
      onNotify('Notification thresholds saved', 'success');
      await loadNotifs();
    } catch (e) {
      fail(e);
    }
  };

  // F-019 rate limits
  const [rateLimits, setRateLimits] = useState<RateLimits | null>(null);

  const loadRateLimits = useCallback(async () => {
    try {
      const r = await getRateLimits();
      setRateLimits(r);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'ratelimits') void loadRateLimits();
  }, [authed, activeTab, loadRateLimits]);

  // F-021 MTA templates
  const [mtaTemplates, setMtaTemplates] = useState<MtaTemplate[]>([]);
  const [mtaVersions, setMtaVersions] = useState<MtaVersionInfo[]>([]);
  const [mtaResult, setMtaResult] = useState<{
    template: string;
    rendered: string;
    diff: string[];
    note: string;
  } | null>(null);

  const loadMta = useCallback(async () => {
    try {
      const r = await getMtaTemplates();
      setMtaTemplates(r.templates);
      setMtaVersions(r.versions);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'mta') void loadMta();
  }, [authed, activeTab, loadMta]);

  const handleApplyTemplate = async (tpl: string) => {
    try {
      const r = await applyMtaTemplate({ template: tpl });
      setMtaResult({ template: r.template, rendered: r.rendered, diff: r.diff, note: r.note });
      onNotify(r.note, 'info');
      await loadMta();
    } catch (e) {
      fail(e);
    }
  };

  // F-022 migrations
  const [migrations, setMigrations] = useState<MigrationJobRow[]>([]);
  const [migDomain, setMigDomain] = useState('');
  const [migTarget, setMigTarget] = useState('');

  const loadMigrations = useCallback(async () => {
    try {
      const r = await listMigrations();
      setMigrations(r.migrations);
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'mta') void loadMigrations();
  }, [authed, activeTab, loadMigrations]);

  const handleCreateMigration = async () => {
    if (!migDomain.trim() || !migTarget) {
      onNotify('Domain and target node are required', 'error');
      return;
    }
    try {
      const r = await createMigration({ domain: migDomain.trim(), target_node: migTarget });
      onNotify(r.migration.note, 'info');
      setMigDomain('');
      await loadMigrations();
    } catch (e) {
      fail(e);
    }
  };

  // Track delivery
  const [trackQuery, setTrackQuery] = useState('');
  const [trackHours, setTrackHours] = useState(24);
  const [trackLines, setTrackLines] = useState<string[] | null>(null);
  const [trackBusy, setTrackBusy] = useState(false);

  const handleTrackSearch = async () => {
    const q = trackQuery.trim();
    if (q.length < 3) {
      onNotify('Enter at least 3 characters to search the mail log', 'error');
      return;
    }
    setTrackBusy(true);
    try {
      const r = await trackMail(q, trackHours);
      setTrackLines(Array.isArray(r.lines) ? r.lines : []);
    } catch (e) {
      fail(e);
    } finally {
      setTrackBusy(false);
    }
  };

  // Mail server log (System tab)
  const [logLines, setLogLines] = useState<string[]>([]);
  const [logsLoading, setLogsLoading] = useState(false);

  const loadLogs = useCallback(async () => {
    setLogsLoading(true);
    try {
      const r = await getSystemLogs(50);
      setLogLines(Array.isArray(r.lines) ? r.lines : []);
    } catch (e) {
      fail(e);
    } finally {
      setLogsLoading(false);
    }
  }, [fail]);

  useEffect(() => {
    if (authed && activeTab === 'system') void loadLogs();
  }, [authed, activeTab, loadLogs]);

  // Deliverability actions (DNS modal)
  const refreshDeliv = async () => {
    if (!selectedDnsDomain) return;
    try {
      const r = await getDeliverability(selectedDnsDomain);
      setDeliv(r);
      setCatchAllInput(r.catchAllAddress ?? '');
    } catch (e) {
      fail(e);
    }
  };

  const handleRotateDkim = async () => {
    if (!selectedDnsDomain) return;
    const domain = selectedDnsDomain;
    setConfirmRequest({
      message: `Rotate the DKIM key for ${domain}?`,
      description: 'A new DNS record must be published for the new selector, or outbound mail may fail DKIM checks.',
      actionText: 'Rotate',
      run: async () => {
        try {
          const r = await rotateDkim(domain);
          onNotify(`New DKIM selector ${r.selector} created — publish its DNS record`, 'success');
          await refreshDeliv();
        } catch (e) {
          fail(e);
        }
      },
    });
  };

  const handleSaveCatchAll = async () => {
    if (!selectedDnsDomain) return;
    try {
      const r = await setCatchAll(selectedDnsDomain, catchAllInput === '' ? null : catchAllInput);
      onNotify(
        r.catchAllAddress ? `Catch-all for ${selectedDnsDomain} now delivers to ${r.catchAllAddress}` : `Catch-all for ${selectedDnsDomain} removed`,
        'success'
      );
      await refreshDeliv();
    } catch (e) {
      fail(e);
    }
  };

  // Mailbox SSO + password + quota
  const [passwordTarget, setPasswordTarget] = useState<MailboxRow | null>(null);
  const [newPassword, setNewPassword] = useState('');
  const [quotaTarget, setQuotaTarget] = useState<MailboxRow | null>(null);
  const [newQuota, setNewQuota] = useState('');
  const handleOpenMailbox = async (mb: MailboxRow) => {
    try {
      const r = await createSsoLink(mb.email);
      window.open(r.ssoUrl, '_blank', 'noopener');
      onNotify(`Opening ${mb.email} in a new tab`, 'info');
    } catch (e) {
      fail(e);
    }
  };

  const handleOpenDomainPanel = async (domain: string) => {
    try {
      const r = await createDomainSsoLink(domain);
      window.open(r.ssoUrl, '_blank', 'noopener');
      onNotify(`Opening Workspace Admin for ${domain}`, 'info');
    } catch (e) {
      fail(e);
    }
  };

  const handleResetPassword = async () => {
    if (!passwordTarget) return;
    if (newPassword.length < 8) {
      onNotify('Password must be at least 8 characters', 'error');
      return;
    }
    try {
      await setMailboxPassword(passwordTarget.id, newPassword);
      onNotify(`Password updated for ${passwordTarget.email}`, 'success');
      setPasswordTarget(null);
      setNewPassword('');
    } catch (e) {
      fail(e);
    }
  };

  const handleSaveQuota = async () => {
    if (!quotaTarget) return;
    const mb = Number(newQuota);
    if (!Number.isFinite(mb) || mb < 1) {
      onNotify('Enter a quota of at least 1 MB', 'error');
      return;
    }
    try {
      await setMailboxQuota(quotaTarget.id, mb);
      onNotify(`Quota for ${quotaTarget.email} set to ${mb} MB`, 'success');
      setQuotaTarget(null);
      await loadData();
    } catch (e) {
      fail(e);
    }
  };

  const handleBackup = async () => {
    try {
      onNotify('Creating database backup…', 'info');
      const r = await triggerBackup();
      onNotify(`Backup ${r.file} (${fmtBytes(r.size_bytes)}) saved`, 'success');
    } catch (e) {
      fail(e);
    }
  };

  const handleRestart = async () => {
    setConfirmRequest({
      message: 'Restart the mail services?',
      description: 'Postfix and Dovecot restart together. Mail delivery pauses for a few seconds.',
      actionText: 'Restart',
      run: async () => {
        try {
          const r = await restartSystem();
          onNotify(`Restarting ${r.restarting}`, 'info');
        } catch (e) {
          fail(e);
        }
      },
    });
  };


  const filteredForPager = mailboxFilter.trim()
    ? mailboxes.filter((mb) => mb.email.toLowerCase().includes(mailboxFilter.trim().toLowerCase()) || mb.domain.toLowerCase().includes(mailboxFilter.trim().toLowerCase()))
    : mailboxes;
  const filteredDomains = domainFilter.trim()
    ? domains.filter((d) => d.name.toLowerCase().includes(domainFilter.trim().toLowerCase()))
    : domains;
  const domainsPager = usePagination(filteredDomains, domainFilter);
  const mailboxesPager = usePagination(filteredForPager, mailboxFilter);
  const aliasesPager = usePagination(aliases);
  const apiKeysPager = usePagination(apiKeys);
  const queuePager = usePagination(queueItems);
  const ipPoolsPager = usePagination(ipPools);
  const warmupsPager = usePagination(warmups);
  const ipDetailsPager = usePagination(ipDetails);
  const blPager = usePagination(blIps);
  const bouncePager = usePagination(bounces?.domains ?? []);
  const suspensionsPager = usePagination(suspensions);
  const dkimPager = usePagination(secDkim?.keys ?? []);
  const sessionsPager = usePagination(sessionRows);
  const loginsPager = usePagination(loginRows);
  const delivPager = usePagination(deliv?.checks ?? []);

  /* ---------------------------------------------------------------- auth gate */

  if (!authed) {
    return (
      <AuthSplit
        panelLabel="Admin console"
        pill="Admin console"
        badge="Server control"
        quote="Domains, mailboxes and delivery health — the whole server in one quiet console."
        attributionName="Server administrator"
        attributionRole="AffinMail admin console"
        avatarInitials="A"
        highlightTitle="3 of 3 services monitored"
        highlightText="PostgreSQL, Redis and the mail stack, checked at a glance."
        topRight={
          <button
            onClick={onToggleTheme}
            className={`${authIconButtonClass} border border-[var(--border)] bg-[var(--surface)] hover:border-[var(--border-strong)]`}
            title="Toggle theme"
            aria-label="Toggle theme"
          >
            {theme === 'light' ? <Moon aria-hidden="true" className="h-[18px] w-[18px] stroke-[1.8]" /> : <Sun aria-hidden="true" className="h-[18px] w-[18px] stroke-[1.8]" />}
          </button>
        }
      >
        <h1 className={authHeadingClass}>Admin sign in</h1>
<p className={authLeadClass}>Enter your administrator credentials to continue.</p>

        <form
          method="post"
          className="mt-8 space-y-4"
          onSubmit={(e) => {
            e.preventDefault();
            void handleLogin();
          }}
        >
          <div>
            <label className={authLabelClass} htmlFor="admin-username">
              Username
            </label>
            <div className={`${authFieldClass} ${authError ? 'auth-field-error' : ''}`}>
              <input
                id="admin-username"
                name="username"
                type="text"
                autoComplete="username"
                spellCheck={false}
                placeholder="admin"
                value={usernameInput}
                onChange={(e) => setUsernameInput(e.target.value)}
                className={authInputClass}
                aria-invalid={!!authError}
                aria-describedby={authError ? 'admin-login-error' : undefined}
              />
            </div>
          </div>

          <div>
            <label className={authLabelClass} htmlFor="admin-password">
              Password
            </label>
            <div className={`${authFieldClass} ${authError ? 'auth-field-error' : ''}`}>
              <input
                id="admin-password"
                name="password"
                type={showAdminPassword ? 'text' : 'password'}
                autoComplete="current-password"
                placeholder="Your password…"
                value={passwordInput}
                onChange={(e) => setPasswordInput(e.target.value)}
                className={authInputClass}
                aria-invalid={!!authError}
                aria-describedby={authError ? 'admin-login-error' : undefined}
              />
              <button
                type="button"
                onClick={() => setShowAdminPassword((v) => !v)}
                aria-label={showAdminPassword ? 'Hide password' : 'Show password'}
                title={showAdminPassword ? 'Hide password' : 'Show password'}
                className={`${authIconButtonClass} -mr-2`}
              >
                {showAdminPassword ? (
                  <EyeOff aria-hidden="true" className="h-[18px] w-[18px] stroke-[1.8]" />
                ) : (
                  <Eye aria-hidden="true" className="h-[18px] w-[18px] stroke-[1.8]" />
                )}
              </button>
            </div>
          </div>

          {authError && (
            <div id="admin-login-error" className={authErrorClass} role="alert" aria-live="polite">
              <AlertTriangle aria-hidden="true" className="mt-px h-4 w-4 shrink-0 stroke-[1.8]" />
              <span className="min-w-0 break-words">{authError}</span>
            </div>
          )}

          <button type="submit" disabled={authBusy} className={authButtonClass}>
            {authBusy ? (
              <>
                <span aria-hidden="true" className="h-4 w-4 animate-spin rounded-full border-2 border-[var(--primary-text)]/40 border-t-[var(--primary-text)]" />
                Signing in…
              </>
            ) : (
              'Sign in'
            )}
          </button>
        </form>

        <p className={authNoteClass}>
          Restricted to server administrators.{' '}
          <button
            type="button"
            onClick={onSwitchToWebmail}
            className="auth-link rounded-[8px] px-1 py-2 font-medium text-[var(--accent)] underline-offset-4 transition-[color,box-shadow] duration-150 hover:underline"
          >
            Back to webmail
          </button>
        </p>
      </AuthSplit>
    );
  }

  /* ---------------------------------------------------------------- panel */

  const storageUsed = storage ? fmtBytes(storage.used_bytes) : '—';
  const checks = healthData?.checks;
  const healthyCount = checks ? [checks.postgres, checks.redis, checks.mail].filter(Boolean).length : 0;

  const mailboxFilterTerm = mailboxFilter.trim().toLowerCase();
  const filteredMailboxes = mailboxFilterTerm
    ? mailboxes.filter(
        (mb) =>
          mb.email.toLowerCase().includes(mailboxFilterTerm) ||
          mb.domain.toLowerCase().includes(mailboxFilterTerm)
      )
    : mailboxes;

  const navGroups: Array<{
    label: string;
    items: Array<{ id: AdminTab; label: string; icon: React.ReactNode; trailing?: React.ReactNode }>;
  }> = [
    {
      label: t('groupOperations'),
      items: [
        { id: 'dashboard', label: t('navOverview'), icon: <Activity className="w-4 h-4" /> },
        {
          id: 'domains',
          label: t('navDomains'),
          icon: <Globe className="w-4 h-4" />,
          trailing: <span className={`${NAVCOUNT} tabular-nums`}>{domains.length}</span>,
        },
        {
          id: 'mailboxes',
          label: t('navMailboxes'),
          icon: <Users className="w-4 h-4" />,
          trailing: <span className={`${NAVCOUNT} tabular-nums`}>{mailboxes.length}</span>,
        },
        {
          id: 'aliases',
          label: t('navAliases'),
          icon: <Forward className="w-4 h-4" />,
          trailing: aliases.length > 0 ? <span className={NAVCOUNT}>{aliases.length}</span> : undefined,
        },
        {
          id: 'queue',
          label: t('navQueue'),
          icon: <ListOrdered className="w-4 h-4" />,
          trailing:
            queueItems.length > 0 ? (
              <span className={NAVCOUNT_WARN}>{queueItems.length}</span>
            ) : undefined,
        },
        { id: 'track', label: t('navTrack'), icon: <Route className="w-4 h-4" /> },
      ],
    },
    {
      label: t('groupInfrastructure'),
      items: [
        { id: 'ippools', label: t('navIpPools'), icon: <Layers className="w-4 h-4" /> },
        { id: 'deliverability', label: t('navDeliverability'), icon: <Network className="w-4 h-4" /> },
        { id: 'bounces', label: t('navBounces'), icon: <AlertTriangle className="w-4 h-4" /> },
        {
          id: 'suspensions',
          label: t('navSuspensions'),
          icon: <Ban className="w-4 h-4" />,
          trailing:
            suspensions.length > 0 ? (
              <span className={NAVCOUNT_WARN}>{suspensions.length}</span>
            ) : undefined,
        },
        { id: 'servers', label: t('navServers'), icon: <Server className="w-4 h-4" /> },
        { id: 'ratelimits', label: t('navRateLimits'), icon: <Thermometer className="w-4 h-4" /> },
        { id: 'mta', label: t('navMta'), icon: <FileCode2 className="w-4 h-4" /> },
        { id: 'storage', label: t('navStorage'), icon: <HardDrive className="w-4 h-4" /> },
        { id: 'system', label: t('navSystem'), icon: <Terminal className="w-4 h-4" /> },
      ],
    },
    {
      label: t('groupOversight'),
      items: [
        {
          id: 'notifications',
          label: t('navNotifications'),
          icon: <Bell className="w-4 h-4" />,
          trailing:
            notifUnread > 0 ? (
              <span className={NAVCOUNT_WARN}>{notifUnread}</span>
            ) : undefined,
        },
        { id: 'activity', label: t('navActivity'), icon: <Lock className="w-4 h-4" /> },
        { id: 'apikeys', label: t('navApiKeys'), icon: <KeyRound className="w-4 h-4" /> },
        { id: 'security', label: t('navSecurity'), icon: <ShieldCheck className="w-4 h-4" /> },
        { id: 'account', label: 'Account', icon: <KeyRound className="w-4 h-4" /> },
      ],
    },
  ];

  const activeLabel = navGroups.flatMap((g) => g.items).find((i) => i.id === activeTab)?.label ?? 'Overview';

  const sidebar = (
    <>
      <div className="flex h-[52px] shrink-0 items-center gap-2.5 border-b border-[var(--border)] px-4">
        <AffinMailLogo variant="icon" size="sm" />
        <div className="min-w-0">
          <p className="truncate text-[14px] font-semibold leading-tight text-[var(--text)] dark:text-white">AffinMail</p>
          <p className="truncate text-[12px] font-medium text-[var(--text-muted)] dark:text-[var(--text-muted)]">
            {serverInfo
              ? `${serverInfo.hostname} · load ${serverInfo.load.one.toFixed(2)}`
              : t('adminConsole')}
          </p>
        </div>
        <button
          type="button"
          onClick={() => setIsMobileNavOpen(false)}
          className="ml-auto inline-flex h-9 w-9 items-center justify-center rounded-lg text-[var(--text-secondary)] hover:bg-[var(--surface-muted)] dark:text-[var(--text-secondary)] dark:hover:bg-[var(--surface)]/5 lg:hidden"
          aria-label="Close navigation"
          aria-expanded={isMobileNavOpen}
        >
          <X className="w-5 h-5" />
        </button>
      </div>

      <nav className="am-sidebar-scroll flex-1 overflow-y-auto px-3 pb-4 pt-1" aria-label="Admin sections">
        {navGroups.map((group) => (
          <div key={group.label} className="mb-2">
            <p className="px-2.5 pb-1 pt-4 text-[11px] font-medium uppercase tracking-[0.06em] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
              {group.label}
            </p>
            <ul className="space-y-0.5">
              {group.items.map((item) => {
                const active = activeTab === item.id;
                return (
                  <li key={item.id}>
                    <button
                      type="button"
                      onClick={() => {
                        setActiveTab(item.id);
                        if (window.innerWidth < 1024) setIsMobileNavOpen(false);
                      }}
                      className={`flex min-h-10 w-full items-center gap-2.5 rounded-md px-2.5 py-1 text-sm transition-colors ${
                        active
                          ? 'bg-[var(--accent-soft)] font-medium text-[var(--text)]'
                          : 'font-medium text-[var(--text-secondary)] hover:bg-[var(--surface-muted)] hover:text-[var(--text)] dark:text-[var(--text-secondary)] dark:hover:bg-[var(--surface)]/5 dark:hover:text-white'
                      }`}
                      aria-current={active ? 'page' : undefined}
                    >
                      <span className={active ? 'text-[var(--accent)] dark:text-[var(--accent)]' : 'text-[var(--text-muted)] dark:text-[var(--text-muted)]'}>{item.icon}</span>
                      <span className="truncate">{item.label}</span>
                      {item.trailing && <span className="ml-auto">{item.trailing}</span>}
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </nav>

      <div className="shrink-0 border-t border-[var(--border)] p-3">
        <div className="px-2.5 pb-2 pt-1 text-xs leading-relaxed">
          <div
            className={`flex items-center gap-1.5 font-medium ${
              healthyCount === 3 ? 'text-[var(--success-text)]' : 'text-[var(--warning-text)]'
            }`}
          >
            <span className="h-1.5 w-1.5 rounded-full bg-current" />
            {healthyCount} of 3 services up
          </div>
          <p className="mt-0.5 truncate text-[var(--text-muted)]">
            Core {healthData?.version ?? '—'} · Postfix · Dovecot
          </p>
        </div>
        <button
          type="button"
          onClick={() => logout()}
          className="flex min-h-9 w-full items-center gap-2.5 rounded-md px-2.5 py-1.5 text-sm font-normal text-[var(--text-secondary)] transition hover:bg-[var(--surface-muted)] hover:text-[var(--text)] dark:text-[var(--text-secondary)] dark:hover:bg-[var(--surface)]/5 dark:hover:text-white"
        >
          <Power className="w-4 h-4" />
          Sign out
        </button>
      </div>
    </>
  );

  const navBtn =
    'inline-flex h-8 w-8 items-center justify-center rounded-md text-[var(--text-secondary)] transition hover:bg-[var(--surface-muted)] dark:text-[var(--text-secondary)] dark:hover:bg-[var(--surface)]/5';

  return (
    <div className="adm-root flex h-dvh w-full bg-[var(--canvas)] text-[var(--text)] dark:bg-[var(--canvas)] dark:text-[var(--text)]">
      <a href="#admin-main" className="sr-only focus:not-sr-only focus:absolute focus:z-[130] focus:left-3 focus:top-3 focus:rounded-lg focus:bg-[var(--primary)] focus:px-4 focus:py-2 focus:text-sm focus:text-[var(--primary-text)]">Skip to content</a>
      {/* Desktop sidebar */}
      <aside className="adm-sidebar hidden w-[232px] shrink-0 flex-col lg:flex">{sidebar}</aside>

      {/* Mobile sidebar drawer: always mounted so it slides both ways */}
      <div
        ref={mobileNavDialogRef}
        data-open={isMobileNavOpen}
        aria-hidden={!isMobileNavOpen}
        className={`am-drawer-wrap fixed inset-0 z-50 lg:hidden ${isMobileNavOpen ? '' : 'pointer-events-none'}`}
        role="dialog"
        aria-modal="true"
        aria-label="Mobile navigation"
      >
        <div
          className="am-drawer-backdrop absolute inset-0 bg-[var(--canvas)]/50"
          role="button"
          aria-label="Close mobile navigation"
          tabIndex={isMobileNavOpen ? 0 : -1}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault()
              setIsMobileNavOpen(false)
            }
          }}
          onClick={() => setIsMobileNavOpen(false)}
        />
        <aside className="am-drawer-panel adm-sidebar absolute inset-y-0 left-0 flex w-[300px] max-w-[85vw] flex-col overscroll-contain">
          {sidebar}
        </aside>
      </div>

      <div className="flex flex-col h-dvh min-w-0 flex-1 overflow-hidden">
        {/* Top bar */}
        <header className="flex h-12 shrink-0 items-center gap-2 border-b border-[var(--border)] bg-[var(--surface)] px-4 dark:border-[var(--border)] dark:bg-[var(--surface)] sm:px-6">
          <div className="flex-none lg:hidden">
            <button
              type="button"
              onClick={() => setIsMobileNavOpen(true)}
              className={navBtn}
              aria-label="Open navigation"
              aria-expanded={isMobileNavOpen}
            >
              <Menu className="w-5 h-5" />
            </button>
          </div>

          <div className="flex min-w-0 flex-1 items-center gap-2 text-[13px] text-[var(--text-muted)]">
            <span className="truncate font-medium text-[var(--text-secondary)]">{activeLabel}</span>

          </div>

          <div className="flex flex-none items-center gap-1 sm:gap-1.5">
            <button
              onClick={() => setActiveTab('notifications')}
              className={`${navBtn} relative`}
              title="Notifications"
              aria-label="Notifications"
            >
              <Bell className="w-4 h-4" />
              {notifUnread > 0 && (
                <span className="absolute -right-0.5 -top-0.5 flex h-4 min-w-4 items-center justify-center rounded bg-[var(--danger)] px-1 text-[11px] font-bold text-white tabular-nums">
                  {notifUnread}
                </span>
              )}
            </button>
            <div
              className={`hidden items-center gap-1.5 px-2 text-[13px] font-medium md:inline-flex ${
                healthyCount === 3
                  ? 'text-[var(--success-text)]'
                  : 'text-[var(--warning-text)]'
              }`}
              title={`${healthyCount} of 3 services healthy`}
            >
              <span className="h-1.5 w-1.5 rounded-full bg-current" />
              {healthyCount === 3 ? 'Healthy' : 'Degraded'}
            </div>

            <button
              onClick={() => void loadData()}
              className={navBtn}
              title="Refresh cluster data"
              aria-label="Refresh cluster data"
            >
              <RotateCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} />
            </button>

            <button
              onClick={onToggleTheme}
              className={navBtn}
              title="Toggle theme"
              aria-label="Toggle theme"
            >
              {theme === 'light' ? <Moon className="w-4 h-4" /> : <Sun className="w-4 h-4" />}
            </button>

            <button onClick={onSwitchToWebmail} className={`${navBtn} w-auto gap-1 px-2`} title="Open client webmail" aria-label="Open client webmail">
              <span className="hidden sm:inline text-[13px] font-medium">Webmail</span>
              <ArrowRight className="w-3.5 h-3.5" />
            </button>

          </div>
        </header>

        {/* Loading hairline */}
        {loading && (
          <div className="relative h-0.5 w-full overflow-hidden bg-[var(--primary)]/20 shrink-0">
            <span className="animate-gmail-progress" />
          </div>
        )}

        <main id="admin-main" tabIndex={-1} className="flex-1 min-h-0 overflow-y-auto overflow-x-hidden outline-none">
          {ownerCredential && (
            <div className="border-b border-[var(--warning)] bg-[var(--warning-soft)] px-4 py-3 dark:border-[var(--warning-text)]/40 dark:bg-[var(--warning-text)]/15 sm:px-6">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="min-w-0">
                  <p className="text-[13px] font-semibold break-words text-[var(--warning-text)] dark:text-[var(--warning)]">
                    Domain owner credential for {ownerCredential.domain} — shown once, copy now
                  </p>
                  <p className="mt-1 text-[12px] text-[#93370D] dark:text-[var(--warning)]/80">
                    Stored only as a bcrypt hash and never shown again. Use it to sign in to Workspace Admin (:2083).
                  </p>
                  <div className="mt-2 flex flex-wrap items-center gap-2">
                    <code className="max-w-full break-all rounded border border-[var(--warning)] bg-[var(--surface)] px-2 py-1 font-mono text-[12px] text-[var(--text)] dark:border-[var(--warning-text)]/40 dark:bg-[var(--surface)] dark:text-[var(--text)]">
                      {ownerCredential.email}
                    </code>
                    <code className="max-w-full break-all rounded border border-[var(--warning)] bg-[var(--surface)] px-2 py-1 font-mono text-[12px] text-[var(--text)] dark:border-[var(--warning-text)]/40 dark:bg-[var(--surface)] dark:text-[var(--text)]">
                      {ownerCredential.password}
                    </code>
                  </div>
                </div>
                <div className="flex flex-none items-center gap-2">
                  <button
                    type="button"
                    className={btn('outline')}
                    onClick={() => {
                      void navigator.clipboard
                        ?.writeText(`email: ${ownerCredential.email}\npassword: ${ownerCredential.password}`)
                        .then(() => onNotify('Owner credential copied', 'info'))
                        .catch(() => onNotify('Copy failed — select the text manually', 'error'));
                    }}
                  >
                    <Copy className="w-3.5 h-3.5" />
                    Copy
                  </button>
                  <button type="button" className={btn('outline')} onClick={() => setOwnerCredential(null)}>
                    Dismiss
                  </button>
                </div>
              </div>
            </div>
          )}
          <div key={activeTab} className="am-page-in mx-auto w-full max-w-[1120px] space-y-6 p-4 sm:p-6 lg:p-8">
            {/* ===================== TAB 1: DASHBOARD ===================== */}
            {activeTab === 'dashboard' && (
              <>
                <PageHeader
                  title="System overview"
                  description="Virtual domains, mailboxes, storage, and cluster health at a glance."
                  actions={
                    <>
                      <button onClick={() => setShowAddDomainModal(true)} className={btn('primary')}>
                        <Plus className="w-3.5 h-3.5" />
                        Add domain
                      </button>
                      <button onClick={() => setShowAddMailboxModal(true)} className={btn('outline')}>
                        <Plus className="w-3.5 h-3.5" />
                        Create mailbox
                      </button>
                    </>
                  }
                />

                {/* Metric cards */}
                <div className={`${PANEL} grid grid-cols-2 divide-[var(--border)] max-xl:[&>*:nth-child(odd)]:border-l-0 xl:grid-cols-4 xl:divide-x`}>
                  {[
                    {
                      label: t('navDomains'),
                      value: domains.length,
                      sub: `${domains.filter((d) => d.dkimStatus === 'active').length} with DKIM signing on`,
                      icon: <Globe className="w-3.5 h-3.5" />,
                    },
                    {
                      label: t('navMailboxes'),
                      value: mailboxes.length,
                      sub: `${mailboxes.filter((m) => m.status === 'active').length} active`,
                      icon: <Users className="w-3.5 h-3.5" />,
                    },
                    {
                      label: 'Mailbox storage used',
                      value: storageUsed,
                      sub: storage ? `of ${fmtBytes(storage.total_bytes)} allocated quota` : 'of allocated mailbox quota',
                      icon: <HardDrive className="w-3.5 h-3.5" />,
                    },
                    {
                      label: 'Service health',
                      value: `${healthyCount} / 3`,
                      sub: healthyCount === 3 ? 'All services up' : 'Service degraded',
                      icon: <ShieldCheck className="w-3.5 h-3.5" />,
                      bad: healthyCount !== 3,
                    },
                  ].map((m) => (
                    <div key={m.label} className="border-t border-[var(--border)] px-5 py-4 first:border-t-0 max-xl:[&:nth-child(-n+2)]:border-t-0 xl:border-t-0">
                      <span className={`text-xs font-medium ${MUTED}`}>{m.label}</span>
                      <div className="mt-1.5 text-2xl font-semibold leading-none tracking-[-0.01em] tabular-nums text-[var(--text)] dark:text-[var(--text)]">
                        {m.value}
                      </div>
                      <div
                        className={`mt-1.5 text-[12px] ${
                          'bad' in m && m.bad ? 'text-[var(--warning-text)] dark:text-[var(--warning)]' : MUTED
                        }`}
                      >
                        {m.sub}
                      </div>
                    </div>
                  ))}
                </div>

                {serverInfo && (
                  <div className={`${PANEL} p-5`}>
                    <div className="flex flex-wrap items-start justify-between gap-3">
                      <div>
                        <SectionTitle inset>Server</SectionTitle>
                        <p className={`mt-1 text-[12px] ${MUTED}`}>
                          {serverInfo.hostname} · {serverInfo.cpuCount} CPU · up {formatUptime(serverInfo.uptimeSeconds)}
                          {serverInfo.version ? ` · v${serverInfo.version}` : ''}
                        </p>
                      </div>
                      <p className={`text-[13px] tabular-nums ${MUTED}`}>
                        Load{' '}
                        <span className="font-semibold text-[var(--text)]">{serverInfo.load.one.toFixed(2)}</span>{' '}
                        · {serverInfo.load.five.toFixed(2)} · {serverInfo.load.fifteen.toFixed(2)}
                        <span className="text-[var(--text-muted)]"> (1m · 5m · 15m)</span>
                      </p>
                    </div>
                    <div className="mt-4 grid grid-cols-1 gap-3 min-[480px]:grid-cols-2">
                      {[
                        { label: 'Memory', used: serverInfo.memory.usedBytes, total: serverInfo.memory.totalBytes },
                        { label: 'Server disk', used: serverInfo.disk.usedBytes, total: serverInfo.disk.totalBytes },
                      ].map((r) => {
                        const pct = r.total > 0 ? Math.min(100, Math.round((r.used / r.total) * 100)) : 0;
                        return (
                          <div key={r.label}>
                            <div className="flex items-center justify-between text-[12px]">
                              <span className={MUTED}>{r.label}</span>
                              <span className="tabular-nums text-[var(--text)] dark:text-[var(--text)]">
                                {formatBytes(r.used)} / {formatBytes(r.total)} · {pct}%
                              </span>
                            </div>
                            <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-[var(--surface-muted)] dark:bg-[var(--surface)]/10">
                              <div
                                className="h-full rounded-full bg-[var(--primary)] transition-[width] duration-300"
                                style={{ width: `${pct}%` }}
                              />
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}

                {/* Charts: mail flow, delivery rate, reputation, queue history, service status */}
                {(() => {
                  const hist = stats?.history;
                  if (!hist) return null;
                  const days = last7Days(hist.mailDaily);
                  const dayLabels = days.map((d) => dayLabel(d.day));
                  const totalFlow = days.reduce((a, d) => a + d.queued + d.delivered + d.failed, 0);
                  const rateDay = [...days].reverse().find((d) => d.rate !== null);
                  const queuePts = hist.queueSeries.map((p) => p.queue);
                  const queueLabels = hist.queueSeries.map((p) => localTimeLabel(p.ts));
                  const svcNames = ['Mail stack', 'PostgreSQL', 'Redis'];
                  return (
                    <>
                      <div className={`${PANEL} p-5`}>
                        <div className="flex flex-wrap items-start justify-between gap-3">
                          <div>
                            <SectionTitle inset>Mail flow — last 7 days</SectionTitle>
                            <p className={`mt-1 text-[12px] ${MUTED}`}>Days are Asia/Dhaka time (UTC+6)</p>
                            <div className="mt-2">
                              <ChartLegend
                                items={[
                                  { label: 'Queued', color: 'var(--accent)', value: String(days.reduce((a, d) => a + d.queued, 0)) },
                                  { label: 'Delivered', color: 'var(--success)', value: String(days.reduce((a, d) => a + d.delivered, 0)) },
                                  { label: 'Failed', color: 'var(--danger)', value: String(days.reduce((a, d) => a + d.failed, 0)) },
                                ]}
                              />
                            </div>
                          </div>
                          <p className={`text-[13px] tabular-nums ${MUTED}`}>
                            Delivery rate{' '}
                            <span className="font-semibold text-[var(--text)]">
                              {rateDay?.rate != null ? `${rateDay.rate}%` : '—'}
                            </span>
                            {rateDay ? ` · ${dayLabel(rateDay.day)}` : ''}
                          </p>
                        </div>
                        <div className="mt-3">
                          {totalFlow > 0 ? (
                            <LineChart
                              height={120}
                              xLabels={dayLabels}
                              series={[
                                { label: 'Queued', color: 'var(--accent)', points: days.map((d) => d.queued) },
                                { label: 'Delivered', color: 'var(--success)', points: days.map((d) => d.delivered) },
                                { label: 'Failed', color: 'var(--danger)', points: days.map((d) => d.failed) },
                              ]}
                            />
                          ) : (
                            <p className={`py-6 text-center text-[13px] ${MUTED}`}>
                              No mail recorded in the last 7 days yet. The collector reads the mail log every 5 minutes.
                            </p>
                          )}
                        </div>
                      </div>

                      <div className="grid gap-4 xl:grid-cols-2">
                        <div className={`${PANEL} p-5`}>
                          <SectionTitle inset>Delivery rate</SectionTitle>
                          <p className={`mt-1 text-[12px] ${MUTED}`}>Delivered ÷ (delivered + failed), per day · Asia/Dhaka time (UTC+6)</p>
                          <div className="mt-3">
                            {days.some((d) => d.rate !== null) ? (
                              <LineChart
                                height={120}
                                yMax={100}
                                formatY={(v) => `${Math.round(v)}%`}
                                xLabels={dayLabels}
                                series={[{ label: 'Rate', color: 'var(--success)', points: days.map((d) => d.rate), area: true }]}
                              />
                            ) : (
                              <p className={`py-6 text-center text-[13px] ${MUTED}`}>No completed deliveries yet.</p>
                            )}
                          </div>
                        </div>

                        <div className={`${PANEL} p-5`}>
                          <SectionTitle inset>IP reputation</SectionTitle>
                          <p className={`mt-1 text-[12px] ${MUTED}`}>
                            Average pool score from blocklist checks, sampled every 5 minutes
                          </p>
                          <div className="mt-3">
                            {hist.repSeries.length > 1 ? (
                              <LineChart
                                height={120}
                                yMax={100}
                                formatY={(v) => `${Math.round(v)}`}
                                xLabels={hist.repSeries.map((p) => dayLabel(p.ts))}
                                series={[{ label: 'Reputation', color: 'var(--accent)', points: hist.repSeries.map((p) => p.score), area: true }]}
                              />
                            ) : (
                              <p className={`py-4 text-center text-[13px] ${MUTED}`}>
                                Reputation sampling has started — the trend line appears as samples accumulate.
                              </p>
                            )}
                          </div>
                          <div className="mt-2 divide-y divide-[var(--border)] dark:divide-[var(--border)]">
                            {hist.ips.map((ip) => (
                              <div key={ip.ip} className="flex items-center justify-between gap-3 py-2">
                                <span className="break-all font-mono text-[13px] text-[var(--text)] dark:text-white">{ip.ip}</span>
                                <span className="flex items-center gap-2">
                                  <span className={ip.listedNow > 0 ? BADGE_BAD : BADGE_OK}>
                                    {ip.listedNow > 0 ? `Listed on ${ip.listedNow}` : 'Not listed'}
                                  </span>
                                  <span className="text-[13px] font-semibold tabular-nums text-[var(--text)] dark:text-white">
                                    {ip.score.toFixed(1)}
                                  </span>
                                </span>
                              </div>
                            ))}
                            {hist.ips.length === 0 && <p className={`py-3 text-[13px] ${MUTED}`}>No active IP pools.</p>}
                          </div>
                        </div>
                      </div>

                      <div className="grid gap-4 xl:grid-cols-2">
                        <div className={`${PANEL} p-5`}>
                          <SectionTitle inset>Mail queue — last 24 hours</SectionTitle>
                          <p className={`mt-1 text-[12px] ${MUTED}`}>Times in your local time</p>
                          <div className="mt-3">
                            {queuePts.length > 1 ? (
                              <LineChart
                                height={120}
                                xLabels={queueLabels}
                                series={[{ label: 'Queue', color: 'var(--warning-text)', points: queuePts, area: true }]}
                              />
                            ) : (
                              <p className={`py-6 text-center text-[13px] ${MUTED}`}>
                                Queue sampling has started — history builds every 5 minutes.
                              </p>
                            )}
                          </div>
                        </div>

                        <div className={`${PANEL} p-5`}>
                          <SectionTitle inset>Service status — last 24 hours</SectionTitle>
                          <p className={`mt-1 text-[12px] ${MUTED}`}>Times in your local time</p>
                          <div className="mt-3">
                            <LineChart
                              height={120}
                              yMax={100}
                              formatY={(v) => `${Math.round(v)}%`}
                              xLabels={hist.queueSeries.slice(-48).map((p) => localTimeLabel(p.ts))}
                              series={svcNames.map((name, si) => ({
                                label: name,
                                color: [
                                  'var(--accent)',
                                  'var(--success)',
                                  'var(--warning-text)',
                                  '#8B5CF6',
                                ][si],
                                points: hist.queueSeries
                                  .slice(-48)
                                  .map((p) => (p.svc?.[si] ? 100 : 0)),
                              }))}
                            />
                            {hist.queueSeries.length < 48 && <p className={`py-2 text-center text-[12px] ${MUTED}`}>Sampling has started — history builds every 5 minutes.</p>}
                          </div>
                        </div>
                      </div>

                      <div className={`${PANEL} p-5`}>
                        <SectionTitle inset>Mailbox activity — last 8 days</SectionTitle>
                        <p className={`mt-1 text-[12px] ${MUTED}`}>Mailboxes created per day</p>
                        <div className="mt-3">
                          {hist.mailboxDaily && hist.mailboxDaily.length > 0 ? (
                            <LineChart
                              height={120}
                              xLabels={hist.mailboxDaily.map((d) => dayLabel(d.day))}
                              series={[{ label: 'Created', color: 'var(--accent)', points: hist.mailboxDaily.map((d) => d.created), area: true }]}
                            />
                          ) : (
                            <p className={`py-6 text-center text-[13px] ${MUTED}`}>
                              No mailbox activity recorded yet.
                            </p>
                          )}
                        </div>
                      </div>
                    </>
                  );
                })()}

                {/* Mail queue snapshot */}
                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      <div className="flex items-center gap-2">
                        <span className={stats && stats.queue.count > 0 ? BADGE_WARN : BADGE_NEUTRAL}>
                          {stats ? `${stats.queue.count} waiting` : '…'}
                        </span>
                        <button onClick={() => setActiveTab('queue')} className={btn('outline', 'xs')}>
                          Open queue
                        </button>
                      </div>
                    }
                  >
                    Mail queue
                  </SectionTitle>
                  {!stats ? (
                    <p className={`px-5 py-4 text-[13px] ${MUTED}`}>Loading queue…</p>
                  ) : stats.queue.count === 0 ? (
                    <p className={`px-5 py-4 text-[13px] ${MUTED}`}>
                      Queue is empty — no mail is waiting to be delivered.
                    </p>
                  ) : (
                    <div className="am-table-scroll"><table className={TABLE_FIT}>
                      <thead>
                        <tr>
                          <th className={TH}>From</th>
                          <th className={TH}>To</th>
                          <th className={`${TH} text-right`}>Size</th>
                        </tr>
                      </thead>
                      <tbody>
                        {stats.queue.items.map((item) => (
                          <tr key={item.id} className={T.row}>
                            <td className={`${TD} ${CODE} break-all`}>{queueSender(item)}</td>
                            <td className={`${TD} ${CODE} break-all`}>{queueRecipients(item)}</td>
                            <td className={`${TD} text-right tabular-nums`}>
                              {fmtBytes(Number(item.size ?? 0))}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table></div>
                  )}
                </div>

                {/* Storage by domain + top mailboxes */}
                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle>Storage by domain</SectionTitle>
                    <div className="space-y-4 px-5 py-4">
                      {(stats?.byDomain ?? []).slice(0, 5).map((d) => (
                        <div key={d.domain}>
                          <div className="flex items-baseline justify-between gap-2 text-[13px]">
                            <span className="min-w-0 truncate font-medium text-[var(--text)] dark:text-[var(--text)]" title={d.domain}>
                              {d.domain}
                            </span>
                            <span className={`${MUTED} shrink-0 tabular-nums`}>
                              {fmtBytes(d.usedBytes)} of {fmtBytes(d.quotaMb * 1024 * 1024)} ·{' '}
                              {d.mailboxes} mailboxes
                            </span>
                          </div>
                        </div>
                      ))}
                      {stats && stats.byDomain.length === 0 && (
                        <p className={`text-[13px] ${MUTED}`}>No domains yet.</p>
                      )}
                      {!stats && <p className={`text-[13px] ${MUTED}`}>Loading…</p>}
                    </div>
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle>Top mailboxes by usage</SectionTitle>
                    <div className="space-y-4 px-5 py-4">
                      {(stats?.topMailboxes ?? []).map((m) => (
                        <div key={m.email}>
                          <div className="flex items-baseline justify-between gap-2 text-[13px]">
                            <span className="min-w-0 truncate font-medium text-[var(--text)] dark:text-[var(--text)]" title={m.email}>
                              {m.email}
                            </span>
                            <span className={`${MUTED} shrink-0 tabular-nums`}>
                              {fmtBytes(m.usedBytes)} / {fmtBytes(m.quotaMb * 1024 * 1024)}
                            </span>
                          </div>
                        </div>
                      ))}
                      {stats && stats.topMailboxes.length === 0 && (
                        <p className={`text-[13px] ${MUTED}`}>No mailboxes yet.</p>
                      )}
                      {!stats && <p className={`text-[13px] ${MUTED}`}>Loading…</p>}
                    </div>
                  </div>
                </div>

                {/* Server resources + recent activity */}
                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        stats ? (
                          <span className={`${BADGE_NEUTRAL} tabular-nums`}>
                            up {fmtUptime(stats.server.uptimeSec)}
                          </span>
                        ) : undefined
                      }
                    >
                      Server resources
                    </SectionTitle>
                    {stats ? (
                      <div className="space-y-4 px-5 py-4">
                        <div>
                          <div className="flex items-baseline justify-between gap-2 text-[13px]">
                            <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">Disk</span>
                            <span className={`${MUTED} tabular-nums`}>
                              {serverInfo
                                ? `${fmtBytes(serverInfo.disk.usedBytes)} used · ${fmtBytes(Math.max(0, serverInfo.disk.totalBytes - serverInfo.disk.usedBytes))} free of ${fmtBytes(serverInfo.disk.totalBytes)}`
                                : `${fmtBytes(stats.server.diskTotal - stats.server.diskFree)} used · ${fmtBytes(stats.server.diskFree)} free of ${fmtBytes(stats.server.diskTotal)}`}
                            </span>
                          </div>
                        </div>
                        <div>
                          <div className="flex items-baseline justify-between gap-2 text-[13px]">
                            <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">Memory</span>
                            <span className={`${MUTED} tabular-nums`}>
                              {fmtBytes((stats.server.memTotalKb - stats.server.memAvailKb) * 1024)} used ·{' '}
                              {fmtBytes(stats.server.memTotalKb * 1024)} total
                            </span>
                          </div>
                        </div>
                        <div className="flex items-center justify-between gap-2 text-[13px]">
                          <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">Load average</span>
                          <span className={`${CODE} ${MUTED} tabular-nums`}>
                            {stats.server.load.map((v) => v.toFixed(2)).join(' · ')}
                          </span>
                        </div>
                      </div>
                    ) : (
                      <p className={`px-5 py-4 text-[13px] ${MUTED}`}>Loading…</p>
                    )}
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        stats ? (
                          <span className={BADGE_NEUTRAL}>+{stats.newMailboxes7d} mailboxes · 7d</span>
                        ) : undefined
                      }
                    >
                      Recent activity
                    </SectionTitle>
                    {stats ? (
                      <>
                        <div className="divide-y divide-[var(--border)] dark:divide-[var(--border)]">
                          {stats.recentMailboxes.map((m) => (
                            <div key={m.email} className="flex items-center justify-between gap-2 px-5 py-2.5 text-[13px]">
                              <span className="min-w-0 truncate" title={m.email}>
                                <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">{m.email}</span>{' '}
                                <span className={MUTED}>mailbox created</span>
                              </span>
                              <span className={`${MUTED} tabular-nums min-w-0 break-all`}>{fmtWhen(m.createdAt)}</span>
                            </div>
                          ))}
                          {stats.recentDomains.map((d) => (
                            <div key={d.domain} className="flex items-center justify-between gap-2 px-5 py-2.5 text-[13px]">
                              <span className="min-w-0 truncate" title={d.domain}>
                                <span className="font-medium text-[var(--text)] dark:text-[var(--text)]">{d.domain}</span>{' '}
                                <span className={MUTED}>domain added</span>
                              </span>
                              <span className={`${MUTED} tabular-nums min-w-0 break-all`}>{fmtWhen(d.createdAt)}</span>
                            </div>
                          ))}
                          {stats.recentMailboxes.length === 0 && stats.recentDomains.length === 0 && (
                            <p className={`px-5 py-4 text-[13px] ${MUTED}`}>Nothing yet.</p>
                          )}
                        </div>
                        <div className={`border-t border-[var(--border)] px-5 py-3 text-xs break-all dark:border-[var(--border)] ${MUTED}`}>
                          {stats.lastBackup
                            ? `Last backup ${stats.lastBackup.file} · ${fmtBytes(stats.lastBackup.sizeBytes)} · ${stats.lastBackup.at} UTC`
                            : 'No backup has been taken yet.'}
                        </div>
                      </>
                    ) : (
                      <p className={`px-5 py-4 text-[13px] ${MUTED}`}>Loading…</p>
                    )}
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        <span className={`${BADGE_NEUTRAL} tabular-nums`}>{healthyCount} / 3</span>
                      }
                    >
                      Service checks
                    </SectionTitle>
                    <div className="am-table-scroll"><table className={TABLE_FIT}>
                      <thead>
                        <tr>
                          <th className={TH}>Service</th>
                          <th className={TH}>State</th>
                          <th className={`${TH} text-right`}>Detail</th>
                        </tr>
                      </thead>
                      <tbody>
                        {(['postgres', 'redis', 'mail'] as const).map((svc) => {
                          const up = healthData?.checks[svc];
                          return (
                            <tr key={svc} className={T.row}>
                              <td className={`${TD} font-medium capitalize`}>{svc}</td>
                              <td className={TD}>
                                <span className={up ? BADGE_OK : BADGE_BAD}>{up ? 'Up' : 'Down'}</span>
                              </td>
                              <td className={`${TD} ${CODE} text-right ${MUTED}`}>
                                {up ? 'responding' : 'no response'}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table></div>
                    <div className={`border-t border-[var(--border)] px-5 py-3 text-xs dark:border-[var(--border)] ${MUTED} ${CODE}`}>
                      {healthData?.service ?? 'api'} {healthData?.version ?? ''}
                    </div>
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle>Cluster protocols</SectionTitle>
                    <div className="am-table-scroll"><table className={TABLE_FIT}>
                      <thead>
                        <tr>
                          <th className={TH}>Port</th>
                          <th className={TH}>Service</th>
                          <th className={`${TH} text-right`}>State</th>
                        </tr>
                      </thead>
                      <tbody>
                        {[
                          ['2087', 'Admin console'],
                          ['2083 / 443', 'Client webmail'],
                          ['25 · 465 · 587', 'SMTP submission'],
                          ['993 · 4190', 'IMAP and Sieve'],
                        ].map(([port, label]) => (
                          <tr key={port} className={T.row}>
                            <td className={`${TD} ${CODE} font-medium`}>{port}</td>
                            <td className={`${TD} ${MUTED}`}>{label}</td>
                            <td className={`${TD} text-right`}>
                              <span className={BADGE_OK}>Listening</span>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table></div>
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB 2: DOMAINS ===================== */}
            {activeTab === 'domains' && (
              <>
                <PageHeader
                  title="Virtual domains"
                  description="DKIM signing, storage quotas, and dedicated egress IPs."
                  actions={
                    <button onClick={() => setShowAddDomainModal(true)} className={btn('primary')}>
                      <Plus className="w-3.5 h-3.5" />
                      Add domain
                    </button>
                  }
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      <span className="flex items-center gap-3">
                        <span className={`hidden text-[13px] tabular-nums sm:inline ${MUTED}`}>
                          {filteredDomains.length} of {domains.length} domains
                        </span>
                        <span className="relative">
                          <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-[var(--text-muted)]" />
                          <input
                            type="search"
                            value={domainFilter}
                            onChange={(e) => setDomainFilter(e.target.value)}
                            placeholder="Search domains"
                            aria-label="Search domains"
                            className={`${INPUT} h-9 w-40 pl-9 sm:w-56`}
                          />
                        </span>
                      </span>
                    }
                  >
                    Domains
                  </SectionTitle>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>Domain</th>
                          <th className={`${TH} hidden sm:table-cell`}>Mailboxes</th>
                          <th className={`${TH} hidden lg:table-cell`}>Storage used / allocated</th>
                          <th className={`${TH} hidden md:table-cell`}>Outbound IP</th>
                          <th className={TH}>DKIM signing</th>
                          <th className={`${TH} text-right`}>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {domainsPager.pageItems.map((dom) => (
                          <tr key={dom.id} className={T.row}>
                            <td className={`${TD} font-medium ${T.primary} break-all`}>
                              {dom.name}
                            </td>
                            <td className={`${TD} hidden sm:table-cell tabular-nums ${MUTED} break-all`}>
                              {dom.mailboxesCount}
                            </td>
                            <td className={`${TD} hidden lg:table-cell ${CODE} ${MUTED} break-all`}>
                              {dom.diskUsed} / {dom.diskLimit}
                            </td>
                            <td className={`${TD} hidden md:table-cell break-all`}>
                              {dom.assignedIp ? (
                                <span className={`${BADGE_NEUTRAL} ${CODE} break-all`}>
                                  {dom.ipType === 'dedicated' ? 'Dedicated' : 'Shared'} · {dom.assignedIp}
                                </span>
                              ) : (
                                <span className={`text-[12px] ${MUTED}`}>Unassigned</span>
                              )}
                            </td>
                            <td className={TD}>
                              {dom.dkimStatus === 'active' ? (
                                <span className={BADGE_OK} title="Outgoing mail is DKIM-signed. Receivers verify it once the DNS TXT record is published.">Signing on</span>
                              ) : (
                                <span className={BADGE_WARN} title="No DKIM signing key for this domain yet.">No key</span>
                              )}
                            </td>
                            <td className={T.actions}>
                              <div className="flex flex-wrap items-center justify-end gap-1">
                                <button
                                  onClick={() => void handleOpenDomainPanel(dom.name)}
                                  className={`${btn('outline', 'xs')} gap-1`}
                                  title={`Open the ${dom.name} Workspace Admin (SSO)`}
                                >
                                  <LogIn className="w-3 h-3" />
                                  <span className="hidden sm:inline">Workspace Admin</span>
                                </button>
                                <button
                                  onClick={() => setSelectedDnsDomain(dom.name)}
                                  className={btn('outline', 'xs')}
                                >
                                  Deliverability
                                </button>
                                <button
                                  onClick={() => {
                                    void listIps()
                                      .then(() => setShowAssignModal({ domain: dom.name, ip: '' }))
                                      .catch(fail);
                                  }}
                                  className={`${btn('outline', 'xs')} hidden sm:inline-flex`}
                                >
                                  Assign IP
                                </button>
                                <button
                                  onClick={() => void handleDeleteDomain(dom.name)}
                                  className={btnIcon('danger')}
                                  title={`Delete ${dom.name}`}
                                  aria-label={`Delete ${dom.name}`}
                                >
                                  <Trash2 className="w-3.5 h-3.5" />
                                </button>
                              </div>
                            </td>
                          </tr>
                        ))}
                        {domains.length === 0 && loading && <SkeletonRows cols={6} />}
                        {domains.length === 0 && !loading && (
                          <tr>
                            <td colSpan={6}>
                              <EmptyState
                                icon={<Globe className="w-5 h-5" />}
                                title="No virtual domains yet"
                                description="Add your first domain to start provisioning mailboxes."
                              />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={domainsPager} label="Domains" />
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB 3: MAILBOXES ===================== */}
            {activeTab === 'mailboxes' && (
              <>
                <PageHeader
                  title="Mailboxes and quotas"
                  description="Accounts, storage quotas, and outbound routing."
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <div className={`${PANEL_HD} gap-2`}>
                    <div className="flex items-center gap-2">
                      <label htmlFor="mailbox-filter" className="sr-only">
                        Filter mailboxes
                      </label>
                      <div className="relative">
                        <Search className="pointer-events-none absolute left-3 top-1/2 w-4 h-4 -translate-y-1/2 text-[var(--text-muted)]" />
                        <input
                          id="mailbox-filter"
                          type="search"
                          value={mailboxFilter}
                          onChange={(e) => setMailboxFilter(e.target.value)}
                          placeholder="Filter mailboxes"
                          className={`${INPUT} h-9 w-40 pl-9 sm:w-64`}
                        />
                      </div>
                      <span className={`hidden text-[11px] sm:inline ${MUTED}`}>
                        {filteredMailboxes.length} of {mailboxes.length}
                      </span>
                    </div>
                    <button onClick={() => setShowAddMailboxModal(true)} className={btn('primary')}>
                      <Plus className="w-3.5 h-3.5" />
                      Create mailbox
                    </button>
                  </div>

                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>Email address</th>
                          <th className={`${TH} hidden md:table-cell`}>Domain</th>
                          <th className={TH}>Quota used / limit</th>
                          <th className={`${TH} hidden lg:table-cell`}>Route</th>
                          <th className={TH}>Status</th>
                          <th className={`${TH} text-right`}>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {mailboxesPager.pageItems.map((mb) => (
                          <tr key={mb.id} className={T.row}>
                            <td className={`${TD} font-medium ${T.primary} break-all`}>{mb.email}</td>
                            <td className={`${TD} hidden md:table-cell ${MUTED} break-all`}>{mb.domain}</td>
                            <td className={`${TD} tabular-nums ${MUTED}`}>
                              {mb.used} / {mb.quota}
                            </td>
                            <td className={`${TD} hidden lg:table-cell`}>
                              <span className={`capitalize ${MUTED}`}>{mb.route}</span>
                            </td>
                            <td className={T.cell}>
                              <StatusBadge active={mb.status === 'active'} />
                            </td>
                            <td className={T.actions}>
                              <div className="flex flex-wrap items-center justify-end gap-0.5">
                                <button
                                  onClick={() => void handleOpenMailbox(mb)}
                                  className={`${btn('outline', 'xs')} gap-1`}
                                  title={`Open ${mb.email} in webmail (SSO)`}
                                >
                                  <LogIn className="w-3 h-3" />
                                  <span className="hidden sm:inline">Open</span>
                                </button>
                                <button
                                  onClick={() => {
                                    setPasswordTarget(mb);
                                    setNewPassword('');
                                  }}
                                  className={btnIcon('ghost')}
                                  title="Set a new password"
                                  aria-label={`Set password for ${mb.email}`}
                                >
                                  <KeyRound className="w-3.5 h-3.5" />
                                </button>
                                {!mb.isServerOnly && (
                                  <button
                                    onClick={() => {
                                      setQuotaTarget(mb);
                                      setNewQuota(String(mb.quotaMb || 5120));
                                    }}
                                    className={btnIcon('ghost')}
                                    title="Change storage quota"
                                    aria-label={`Change quota for ${mb.email}`}
                                  >
                                    <Gauge className="w-3.5 h-3.5" />
                                  </button>
                                )}
                                {!mb.isServerOnly && (
                                  <button
                                    onClick={() => void handleToggleMailboxStatus(mb)}
                                    className={btnIcon('ghost')}
                                    title={mb.status === 'active' ? 'Suspend mailbox' : 'Enable mailbox'}
                                    aria-label={
                                      mb.status === 'active'
                                        ? `Suspend ${mb.email}`
                                        : `Enable ${mb.email}`
                                    }
                                  >
                                    <Power
                                      className={`w-3.5 h-3.5 ${
                                        mb.status === 'active' ? '' : 'text-amber-600 dark:text-amber-400'
                                      }`}
                                    />
                                  </button>
                                )}
                                {!mb.isServerOnly && (
                                  <button
                                    onClick={() => void handleDeleteMailbox(mb)}
                                    className={btnIcon('danger')}
                                    title="Delete mailbox"
                                    aria-label={`Delete ${mb.email}`}
                                  >
                                    <Trash2 className="w-3.5 h-3.5" />
                                  </button>
                                )}
                                {mb.isServerOnly && (
                                  <span className={`${BADGE_NEUTRAL} ml-1`}>server</span>
                                )}
                              </div>
                            </td>
                          </tr>
                        ))}
                        {mailboxes.length === 0 && loading && <SkeletonRows cols={6} />}
                        {mailboxes.length === 0 && !loading && (
                          <tr>
                            <td colSpan={6}>
                              <EmptyState
                                icon={<Inbox className="w-5 h-5" />}
                                title="No mailboxes yet"
                                description="Create a mailbox on one of your virtual domains."
                              />
                            </td>
                          </tr>
                        )}
                        {mailboxes.length > 0 && filteredMailboxes.length === 0 && (
                          <tr>
                            <td colSpan={6}>
                              <EmptyState
                                icon={<Search className="w-5 h-5" />}
                                title="No matching mailboxes"
                                description="Clear the filter to see every account."
                              />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={mailboxesPager} label="Mailboxes" />
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: ALIASES ===================== */}
            {activeTab === 'aliases' && (
              <>
                <PageHeader
                  title="Aliases and forwarding"
                  description="An alias delivers mail for one address into another mailbox on this server."
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Create alias</SectionTitle>
                  <form
                    className="grid grid-cols-1 gap-4 p-6"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleCreateAlias();
                    }}
                  >
                    <div className="w-full">
                      <label className={LABEL} htmlFor="alias-source">
                        Alias address
                      </label>
                      <input
                        id="alias-source"
                        type="email"
                        placeholder="sales@example.com"
                        value={newAliasSource}
                        onChange={(e) => setNewAliasSource(e.target.value)}
                        className={INPUT}
                      />
                    </div>
                    <div className="w-full">
                      <label className={LABEL} htmlFor="alias-dest">
                        Delivers to mailbox
                      </label>
                      <input
                        id="alias-dest"
                        type="email"
                        placeholder="owner@example.com"
                        value={newAliasDest}
                        onChange={(e) => setNewAliasDest(e.target.value)}
                        className={INPUT}
                      />
                    </div>
                    <button type="submit" className={btn('primary')}>
                      <Plus className="w-3.5 h-3.5" />
                      Add alias
                    </button>
                  </form>
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle actions={<span className={`text-[13px] tabular-nums ${MUTED}`}>{aliases.length} aliases</span>}>
                    Aliases
                  </SectionTitle>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>Alias address</th>
                          <th className={TH}>Delivers to</th>
                          <th className={TH}>Status</th>
                          <th className={`${TH} text-right`}>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {aliasesPager.pageItems.map((a) => (
                          <tr key={a.id} className={T.row}>
                            <td className={`${TD} ${CODE} font-medium ${T.primary} break-all`}>
                              {a.source_address}
                            </td>
                            <td className={`${TD} hidden sm:table-cell ${CODE} ${MUTED} break-all`}>
                              {a.destination_address}
                            </td>
                            <td className={T.cell}>
                              <StatusBadge active={a.isActive} />
                            </td>
                            <td className={T.actions}>
                              <button
                                onClick={() => void handleDeleteAlias(a)}
                                className={btnIcon('danger')}
                                title={`Delete alias ${a.source_address}`}
                                aria-label={`Delete alias ${a.source_address}`}
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </button>
                            </td>
                          </tr>
                        ))}
                        {aliases.length === 0 && (
                          <tr>
                            <td colSpan={4}>
                              <EmptyState
                                icon={<Forward className="w-5 h-5" />}
                                title="No aliases yet"
                                description="Forward an address to an existing mailbox with the form above."
                              />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={aliasesPager} label="Aliases" />
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: API KEYS ===================== */}
            {activeTab === 'apikeys' && (
              <>
                <PageHeader
                  title="API keys"
                  description="Management of API access keys for integrations and automation."
                />
                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Create API key</SectionTitle>
                  <form
                    className="grid grid-cols-1 gap-4 p-6"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleCreateApiKey();
                    }}
                  >
                    <div className="w-full">
                      <label className={LABEL} htmlFor="api-key-name">
                        Key name
                      </label>
                      <input
                        id="api-key-name"
                        type="text"
                        placeholder="e.g. webhook-notifications"
                        value={apiKeyName}
                        onChange={(e) => setApiKeyName(e.target.value)}
                        className={`${INPUT}`}
                      />
                    </div>
                    <div className="w-full">
                      <div>
                        <span className={LABEL}>
                          Scopes
                        </span>
                        <div id="api-key-scopes" className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4">
                          <label key="mailbox:read" className="flex min-h-10 items-center gap-2 rounded-lg border border-[var(--border)] px-3 text-[13px]"><input type="checkbox" className="h-4 w-4" checked={apiKeyScopes.includes("mailbox:read")} onChange={(e) => setApiKeyScopes(e.target.checked ? [...apiKeyScopes, "mailbox:read"] : apiKeyScopes.filter((s) => s !== "mailbox:read"))} />Mailbox read</label>
                          <label key="mailbox:write" className="flex min-h-10 items-center gap-2 rounded-lg border border-[var(--border)] px-3 text-[13px]"><input type="checkbox" className="h-4 w-4" checked={apiKeyScopes.includes("mailbox:write")} onChange={(e) => setApiKeyScopes(e.target.checked ? [...apiKeyScopes, "mailbox:write"] : apiKeyScopes.filter((s) => s !== "mailbox:write"))} />Mailbox write</label>
                          <label key="domain:read" className="flex min-h-10 items-center gap-2 rounded-lg border border-[var(--border)] px-3 text-[13px]"><input type="checkbox" className="h-4 w-4" checked={apiKeyScopes.includes("domain:read")} onChange={(e) => setApiKeyScopes(e.target.checked ? [...apiKeyScopes, "domain:read"] : apiKeyScopes.filter((s) => s !== "domain:read"))} />Domain read</label>
                          <label key="domain:write" className="flex min-h-10 items-center gap-2 rounded-lg border border-[var(--border)] px-3 text-[13px]"><input type="checkbox" className="h-4 w-4" checked={apiKeyScopes.includes("domain:write")} onChange={(e) => setApiKeyScopes(e.target.checked ? [...apiKeyScopes, "domain:write"] : apiKeyScopes.filter((s) => s !== "domain:write"))} />Domain write</label>
                          <label key="statistics:read" className="flex min-h-10 items-center gap-2 rounded-lg border border-[var(--border)] px-3 text-[13px]"><input type="checkbox" className="h-4 w-4" checked={apiKeyScopes.includes("statistics:read")} onChange={(e) => setApiKeyScopes(e.target.checked ? [...apiKeyScopes, "statistics:read"] : apiKeyScopes.filter((s) => s !== "statistics:read"))} />Statistics read</label>
                          <label key="batch:write" className="flex min-h-10 items-center gap-2 rounded-lg border border-[var(--border)] px-3 text-[13px]"><input type="checkbox" className="h-4 w-4" checked={apiKeyScopes.includes("batch:write")} onChange={(e) => setApiKeyScopes(e.target.checked ? [...apiKeyScopes, "batch:write"] : apiKeyScopes.filter((s) => s !== "batch:write"))} />Batch write</label>
                          <label key="system:read" className="flex min-h-10 items-center gap-2 rounded-lg border border-[var(--border)] px-3 text-[13px]"><input type="checkbox" className="h-4 w-4" checked={apiKeyScopes.includes("system:read")} onChange={(e) => setApiKeyScopes(e.target.checked ? [...apiKeyScopes, "system:read"] : apiKeyScopes.filter((s) => s !== "system:read"))} />System read</label>
                        </div>
                      </div>
                    </div>
                    <button type="submit" className={btn('primary')} disabled={apiKeyBusy}>
                      <Plus className="w-3.5 h-3.5" />
                      {apiKeyBusy ? 'Creating...' : 'Create key'}
                    </button>
                  </form>
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle actions={<span className={`${BADGE_NEUTRAL} tabular-num`}>{apiKeys.length}</span>}>
                    API keys
                  </SectionTitle>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>Key ID</th>
                          <th className={TH}>Name</th>
                          <th className={TH}>Scopes</th>
                          <th className={TH}>Created</th>
                          <th className={`${TH} text-right`}>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {apiKeysPager.pageItems.map((k) => (
                          <tr key={k.id} className={T.row}>
                            <td className={`${TD} ${CODE} font-medium ${T.primary} break-all`}>
                              {k.id}
                            </td>
                            <td className={`${TD} ${CODE} font-medium break-all`}>
                              {k.name}
                            </td>
                            <td className={`${TD} font-mono ${MUTED} break-all`}>
                              {k.scopes.join(', ')}
                            </td>
                            <td className={`${TD} hidden sm:table-cell ${MUTED}`}>
                              {k.created_at}
                            </td>
                            <td className={T.actions}>
                              <button
                                className={btn('outline', 'xs')}
                                aria-label="Rotate API key"
                                onClick={() => void handleRotateApiKey(k.id)}
                              >
                                <RotateCw className="w-3 h-3" />
                              </button>
                              <button
                                className={btn('danger', 'xs')}
                                aria-label="Delete API key"
                                onClick={() => void handleDeleteApiKey(k.id)}
                              >
                                <Trash2 className="w-3 h-3" />
                              </button>
                            </td>
                          </tr>
                        ))}
                        {apiKeys.length === 0 && (
                          <tr>
                            <td colSpan={6}>
                              <EmptyState
                                icon={<Key className="w-5 h-5" />}
                                title="No API keys yet"
                                description="Create your first API key to authorize integrations and automation."
                              />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={apiKeysPager} label="API keys" />
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB 4: MAIL QUEUE ===================== */}
            {activeTab === 'queue' && (
              <>
                <PageHeader
                  title="Mail queue"
                  description="Messages waiting for delivery or retry."
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      <button
                        onClick={() => void loadQueue()}
                        className={btn('outline', 'xs')}
                        disabled={queueLoading}
                      >
                        <RotateCw className={`w-3 h-3 ${queueLoading ? 'animate-spin' : ''}`} />
                        Refresh
                      </button>
                    }
                  >
                    <span className="inline-flex items-center gap-2">
                      Queued messages
                      <span className={`${queueItems.length > 0 ? BADGE_WARN : BADGE_NEUTRAL} tabular-nums`}>
                        {queueItems.length}
                      </span>
                    </span>
                  </SectionTitle>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>Message ID</th>
                          <th className={`${TH} hidden lg:table-cell`}>From</th>
                          <th className={`${TH} hidden md:table-cell`}>To</th>
                          <th className={`${TH} hidden xl:table-cell`}>Size</th>
                          <th className={`${TH} hidden sm:table-cell`}>Next attempt</th>
                          <th className={`${TH} text-right`}>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {queuePager.pageItems.map((item) => (
                          <tr key={item.id} className={T.row}>
                            <td className={`${TD} ${CODE} ${MUTED} ${T.primary}`}>
                              <span className="block max-w-[220px] truncate" title={item.id}>
                                {item.id}
                              </span>
                            </td>
                            <td className={`${TD} hidden lg:table-cell ${CODE} ${MUTED} break-all`}>
                              {queueSender(item)}
                            </td>
                            <td className={`${TD} hidden md:table-cell ${CODE} ${MUTED} break-all`}>
                              {queueRecipients(item)}
                            </td>
                            <td className={`${TD} hidden xl:table-cell ${CODE} ${MUTED}`}>
                              {typeof item.size === 'number' ? fmtBytes(item.size) : '—'}
                            </td>
                            <td className={`${TD} hidden sm:table-cell ${CODE} ${MUTED}`}>
                              {qStr(item.nextRetry) || qStr(item.nextDelivery) || qStr(item.scheduledAt) || '—'}
                            </td>
                            <td className={T.actions}>
                              <div className="flex flex-wrap items-center justify-end gap-0.5">
                                <button
                                  onClick={() => void handleQueueRetry(item)}
                                  className={btnIcon('ghost')}
                                  title="Retry now"
                                  aria-label={`Retry message ${item.id}`}
                                >
                                  <Play className="w-3.5 h-3.5 text-[var(--accent)] dark:text-[var(--accent)]" />
                                </button>
                                <button
                                  onClick={() => void handleQueueDelete(item)}
                                  className={btnIcon('danger')}
                                  title="Remove from queue"
                                  aria-label={`Remove message ${item.id}`}
                                >
                                  <Trash2 className="w-3.5 h-3.5" />
                                </button>
                              </div>
                            </td>
                          </tr>
                        ))}
                        {queueItems.length === 0 && !queueLoading && (
                          <tr>
                            <td colSpan={6}>
                              <EmptyState
                                icon={<ListOrdered className="w-5 h-5" />}
                                title="The mail queue is empty"
                                description="All messages have been delivered."
                              />
                            </td>
                          </tr>
                        )}
                        {queueLoading && queueItems.length === 0 && <SkeletonRows cols={6} />}
                      </tbody>
                    </table></div>
                    <TablePager pager={queuePager} label="Queue" />
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: TRACK DELIVERY ===================== */}
            {activeTab === 'track' && (
              <>
                <PageHeader
                  title="Track delivery"
                  description="Search the mail server log by sender, recipient, or message ID."
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Log search</SectionTitle>
                  <form
                    className="flex flex-col gap-3 p-6 sm:flex-row"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleTrackSearch();
                    }}
                  >
                    <input
                      type="text"
                      value={trackQuery}
                      onChange={(e) => setTrackQuery(e.target.value)}
                      placeholder="e.g. alice@example.com"
                      aria-label="Delivery search query"
                      className={`${INPUT} font-mono sm:flex-1`}
                    />
                    <select
                      value={trackHours}
                      onChange={(e) => setTrackHours(Number(e.target.value))}
                      aria-label="Search period"
                      className={`${INPUT} sm:w-40`}
                    >
                      <option value={24}>Last 24 hours</option>
                      <option value={48}>Last 48 hours</option>
                      <option value={168}>Last 7 days</option>
                    </select>
                    <button type="submit" disabled={trackBusy} className={btn('primary')}>
                      {trackBusy ? (
                        <span className="h-3 w-3 animate-spin rounded-full border-2 border-white/40 border-t-white" />
                      ) : (
                        <Search className="w-3.5 h-3.5" />
                      )}
                      Search
                    </button>
                  </form>
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      trackLines !== null ? (
                        <span className={`${BADGE_NEUTRAL} tabular-nums`}>{trackLines.length} lines</span>
                      ) : undefined
                    }
                  >
                    Results
                  </SectionTitle>
                  <div className="p-6">
                    {trackLines === null && (
                      <EmptyState
                        icon={<Search className="w-5 h-5" />}
                        title="No search yet"
                        description="Results appear here as raw log lines, newest last."
                      />
                    )}
                    {trackLines !== null && trackLines.length === 0 && (
                      <EmptyState
                        icon={<Inbox className="w-5 h-5" />}
                        title="No matching log lines"
                        description="Try a different address, message ID, or wider period."
                      />
                    )}
                    {trackLines !== null && trackLines.length > 0 && (
                      <div className="max-h-[480px] overflow-y-auto overflow-x-hidden rounded-xl border border-[var(--border)] bg-[var(--canvas)] p-4 dark:border-[var(--border)] dark:bg-[var(--canvas)]">
                        <div className={`${CODE} space-y-0.5`}>
                          {trackLines.map((line, i) => (
                            <p key={i} className="text-gray-700 break-all dark:text-gray-300">
                              {line}
                            </p>
                          ))}
                        </div>
                      </div>
                    )}
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB 5: IP POOLS ===================== */}
            {activeTab === 'ippools' && (
              <>
                <PageHeader
                  title="IP pools and egress routing"
                  description="Dedicated and shared outbound IP addresses."
                  actions={
                    <button onClick={() => setShowAddIpModal(true)} className={btn('primary')}>
                      <Plus className="w-3.5 h-3.5" />
                      Bind outbound IP
                    </button>
                  }
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle actions={<span className={`text-[13px] tabular-nums ${MUTED}`}>{ipPools.length} addresses</span>}>
                    Outbound addresses
                  </SectionTitle>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>IP address</th>
                          <th className={`${TH} hidden md:table-cell`}>rDNS hostname</th>
                          <th className={`${TH} hidden sm:table-cell`}>Pool</th>
                          <th className={`${TH} text-right`}>Domains</th>
                          <th className={TH}>RBL</th>
                        </tr>
                      </thead>
                      <tbody>
                        {ipPoolsPager.pageItems.map((pool) => (
                          <tr key={pool.id} className={T.row}>
                            <td className={`${TD} ${CODE} font-medium break-all`}>{pool.ip}</td>
                            <td className={`${TD} hidden md:table-cell ${CODE} ${MUTED} break-all`}>{pool.rdns}</td>
                            <td className={`${TD} hidden sm:table-cell`}>
                              <span className={`${BADGE_NEUTRAL} capitalize`}>{pool.type}</span>
                            </td>
                            <td className={`${TD} text-right ${CODE}`}>{pool.domainsCount}</td>
                            <td className={TD}>
                              {pool.rblClean ? (
                                <span className={BADGE_OK}>
                                  <CheckCircle className="w-3 h-3" />
                                  Clean
                                </span>
                              ) : (
                                <span className={BADGE_BAD}>
                                  <AlertTriangle className="w-3 h-3" />
                                  Blacklisted
                                </span>
                              )}
                            </td>
                          </tr>
                        ))}
                        {ipPools.length === 0 && loading && <SkeletonRows cols={5} />}
                        {ipPools.length === 0 && !loading && (
                          <tr>
                            <td colSpan={5}>
                              <EmptyState
                                icon={<Layers className="w-5 h-5" />}
                                title="No outbound IPs bound yet"
                                description="Bind an IP to control the egress address used for your domains."
                              />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={ipPoolsPager} label="IP pools" />
                  </div>
                </div>

                {/* F-015 Rotation strategies */}
                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      <button onClick={() => void loadRotation()} className={btn('outline', 'xs')}>
                        <RotateCw className="w-3 h-3" />
                        Refresh
                      </button>
                    }
                  >
                    Shared IP rotation strategy
                  </SectionTitle>
                  <div className="divide-y divide-[var(--border)] dark:divide-[var(--border)]">
                    {rotationPools.map((p) => (
                      <div key={p.pool} className="flex flex-wrap items-center justify-between gap-3 px-6 py-4">
                        <div className="min-w-0">
                          <p className="text-[13px] font-medium text-[var(--text)] dark:text-white">{p.poolName}</p>
                          <p className={`${CODE} mt-0.5 text-[12px] break-all ${MUTED}`}>{p.ips.join(', ')}</p>
                        </div>
                        <select
                          value={p.strategy}
                          onChange={(e) => void handleSetStrategy(p.pool, e.target.value)}
                          aria-label={`Rotation strategy for ${p.poolName}`}
                          className={`${INPUT} h-9 w-full sm:w-auto sm:min-w-[180px]`}
                        >
                          <option value="hash-based">Hash-based (default)</option>
                          <option value="round-robin">Round-robin</option>
                          <option value="least-used">Least-used</option>
                          <option value="weighted">Weighted</option>
                        </select>
                      </div>
                    ))}
                    {rotationPools.length === 0 && (
                      <p className={`px-5 py-4 text-[13px] ${MUTED}`}>No pools configured.</p>
                    )}
                  </div>
                  <div className="border-t border-[var(--border)] p-6 dark:border-[var(--border)]">
                    <p className={`text-[12px] font-semibold ${MUTED}`}>Test: pick an IP for a sender domain</p>
                    <div className="mt-2 flex flex-col gap-2 sm:flex-row">
                      <input
                        type="text"
                        value={pickDomain}
                        onChange={(e) => setPickDomain(e.target.value)}
                        placeholder="newsletter.client.com"
                        aria-label="Sender domain"
                        className={`${INPUT} font-mono sm:flex-1`}
                      />
                      <button onClick={() => void handlePickIp()} className={btn('outline')}>
                        <Shuffle className="w-3.5 h-3.5" />
                        Pick IP
                      </button>
                    </div>
                    {pickResult && (
                      <p className={`mt-2 ${CODE} text-[13px] break-all text-[var(--text)] dark:text-[var(--text)]`}>{pickResult}</p>
                    )}
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: IP DELIVERABILITY (F-013/14/16/17) ===================== */}
            {activeTab === 'deliverability' && (
              <>
                <PageHeader
                  title="IP deliverability"
                  description="Warmup schedules, per-IP assignment, blocklist monitoring, and rDNS."
                />

                {/* F-013 Warmup */}
                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle actions={<span className={BADGE_NEUTRAL}>Warmup schedules</span>}>
                    IP warmup
                  </SectionTitle>
                  <form
                    className="grid grid-cols-1 items-end gap-3 border-b border-[var(--border)] p-6 dark:border-[var(--border)] sm:grid-cols-[1fr_1fr_auto_auto]"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleStartWarmup();
                    }}
                  >
                    <div>
                      <label className={LABEL} htmlFor="warmup-domain">Domain</label>
                      <input
                        id="warmup-domain"
                        type="text"
                        placeholder="client.com"
                        value={warmupDomain}
                        onChange={(e) => setWarmupDomain(e.target.value)}
                        className={INPUT}
                      />
                    </div>
                    <div>
                      <label className={LABEL} htmlFor="warmup-ip">Dedicated IP</label>
                      <select
                        id="warmup-ip"
                        value={warmupIp}
                        onChange={(e) => setWarmupIp(e.target.value)}
                        className={INPUT}
                      >
                        <option value="">Select IP…</option>
                        {ipDetailsPager.pageItems.map((i) => (
                          <option key={i.ip} value={i.ip}>
                            {i.ip} ({i.type})
                          </option>
                        ))}
                      </select>
                    </div>
                    <div>
                      <label className={LABEL} htmlFor="warmup-plan">Plan</label>
                      <select
                        id="warmup-plan"
                        value={warmupPlan}
                        onChange={(e) => setWarmupPlan(e.target.value as typeof warmupPlan)}
                        className={INPUT}
                      >
                        <option value="conservative">Conservative (60d)</option>
                        <option value="standard">Standard (30d)</option>
                        <option value="aggressive">Aggressive (14d)</option>
                      </select>
                    </div>
                    <button type="submit" className={btn('primary')}>
                      <Plus className="w-3.5 h-3.5" />
                      Start warmup
                    </button>
                  </form>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>Domain</th>
                          <th className={`${TH} hidden sm:table-cell`}>IP</th>
                          <th className={TH}>Progress</th>
                          <th className={`${TH} hidden md:table-cell`}>Today</th>
                          <th className={`${TH} text-right`}>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {warmupsPager.pageItems.map((w) => (
                          <tr key={w.id} className={T.row}>
                            <td className={`${TD} font-medium break-all`}>{w.domain}</td>
                            <td className={`${TD} hidden sm:table-cell ${CODE} ${MUTED} break-all`}>{w.ip}</td>
                            <td className={TD}>
                              <div className="flex items-center gap-2">
                                <div className="w-24">
                                  <Bar value={Math.min(100, (w.day / 30) * 100)} />
                                </div>
                                <span className={`${CODE} ${MUTED} min-w-0 break-all hidden sm:inline`}>
                                  day {w.day} · cap {w.dailyLimit}
                                </span>
                              </div>
                            </td>
                            <td className={`${TD} hidden md:table-cell ${CODE} tabular-nums`}>
                              {w.sentToday} / {w.dailyLimit}
                              {w.sentToday >= w.dailyLimit && (
                                <span className={`${BADGE_WARN} ml-2`}>throttled</span>
                              )}
                            </td>
                            <td className={T.actions}>
                              <button
                                onClick={() => void handleWarmupPauseResume(w)}
                                className={btn(w.completed ? 'outline' : 'ghost', 'xs')}
                              >
                                {w.completed ? 'Resume' : 'Pause'}
                              </button>
                            </td>
                          </tr>
                        ))}
                        {warmups.length === 0 && (
                          <tr>
                            <td colSpan={5}>
                              <EmptyState
                                icon={<Timer className="w-5 h-5" />}
                                title="No Warmup schedules"
                                description="Start one above: new dedicated IPs ramp volume over 14-60 days."
                              />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={warmupsPager} label="Warmups" />
                  </div>
                </div>

                {/* F-014 + F-017 IP table with rDNS */}
                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle actions={<span className={`text-[13px] tabular-nums ${MUTED}`}>{ipDetails.length} IPs</span>}>
                    Outbound IPs — assignment & rDNS
                  </SectionTitle>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>IP</th>
                          <th className={`${TH} hidden md:table-cell`}>rDNS (PTR)</th>
                          <th className={`${TH} hidden sm:table-cell`}>Domains</th>
                          <th className={TH}>RBL now</th>
                          <th className={`${TH} text-right`}>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {ipDetailsPager.pageItems.map((i) => (
                          <tr key={i.ip} className={T.row}>
                            <td className={`${TD} ${CODE} font-medium break-all`}>{i.ip}</td>
                            <td className={`${TD} hidden md:table-cell ${CODE} ${MUTED} break-all`}>{i.rdns}</td>
                            <td className={`${TD} hidden sm:table-cell tabular-nums`}>{i.domains}</td>
                            <td className={TD}>
                              {i.listedNow > 0 ? (
                                <span className={BADGE_BAD}>Listed on {i.listedNow}</span>
                              ) : (
                                <span className={BADGE_OK}>
                                  <CheckCircle className="w-3 h-3" />
                                  Clean
                                </span>
                              )}
                            </td>
                            <td className={T.actions}>
                              <button onClick={() => void openRdns(i.ip)} className={btn('outline', 'xs')}>
                                Set rDNS
                              </button>
                            </td>
                          </tr>
                        ))}
                        {ipDetails.length === 0 && !loading && (
                          <tr>
                            <td colSpan={5}>
                              <EmptyState icon={<Network className="w-5 h-5" />} title="No active IPs" />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={ipDetailsPager} label="IP details" />
                  </div>
                  <p className={`border-t border-[var(--border)] px-5 py-3 text-xs dark:border-[var(--border)] ${MUTED}`}>
                    PTR records are stored here and forward-confirmed (PTR → A → IP). Provider APIs
                    (Hetzner/DO/OVH) are not connected — set the PTR at your provider, then save it here.
                  </p>
                </div>

                {/* F-016 Blacklist monitoring */}
                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        <button onClick={() => void loadBlacklist()} className={btn('outline', 'xs')}>
                          <RotateCw className="w-3 h-3" />
                          Refresh
                        </button>
                      }
                    >
                      Blocklist status — checked every 5 min
                    </SectionTitle>
                    <div className="am-table-scroll"><table className={TABLE_FIT}>
                      <thead>
                        <tr>
                          <th className={TH}>IP</th>
                          <th className={TH}>Listings (last hour)</th>
                        </tr>
                      </thead>
                      <tbody>
                        {blPager.pageItems.map((b) => (
                          <tr key={b.ip} className={T.row}>
                            <td className={`${TD} ${CODE} font-medium break-all`}>{b.ip}</td>
                            <td className={TD}>
                              {b.listed ? (
                                <span className={BADGE_BAD}>
                                  <Ban className="w-3 h-3" />
                                  {b.lists.join(', ')}
                                </span>
                              ) : (
                                <span className={BADGE_OK}>Clean on all lists</span>
                              )}
                            </td>
                          </tr>
                        ))}
                        {blIps.length === 0 && (
                          <tr>
                            <td colSpan={2} className={`px-4 py-4 text-[13px] ${MUTED}`}>
                              No RBL data yet — the collector checks Spamhaus, SpamCop, Barracuda,
                              SORBS, PSBL, Spameatingmonkey, UCEPROTECT and GBUdb every 5 minutes.
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={blPager} label="Blacklist" />
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle>Listing history — last 7 days</SectionTitle>
                    <div className="max-h-[300px] overflow-y-auto divide-y divide-[var(--border)] dark:divide-[var(--border)]">
                      {blEvents.filter((e) => e.listed).length === 0 && (
                        <p className={`px-5 py-4 text-[13px] ${MUTED}`}>
                          No listings recorded in the last 7 days.
                        </p>
                      )}
                      {blEvents
                        .filter((e) => e.listed)
                        .map((e, i) => (
                          <div key={i} className="flex items-center justify-between gap-3 px-5 py-2.5 text-[13px]">
                            <span className="min-w-0">
                              <span className={`${CODE} font-medium break-all text-[var(--text)] dark:text-[var(--text)]`}>{e.ip}</span>{' '}
                              <span className={MUTED}>listed on {e.provider}</span>
                            </span>
                            <span className={`${MUTED} min-w-0 break-all tabular-nums`}>{fmtWhen(e.at)}</span>
                          </div>
                        ))}
                    </div>
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: BOUNCE DASHBOARD (F-051) ===================== */}
            {activeTab === 'bounces' && (
              <>
                <PageHeader
                  title="Bounce dashboard"
                  description="Per-domain hard/soft/policy bounce breakdown. Alert when hard bounce rate exceeds 3%."
                />

                {bouncesLoading ? (
                  <div className={`${PANEL} p-5`}>
                    <p className={`text-[13px] ${MUTED}`}>Loading bounce data…</p>
                    <SkeletonRows cols={8} />
                  </div>
                ) : bounces ? (
                  <>
                    {/* Alert banner */}
                    {bounces.alert && (
                      <div className={`${PANEL} mb-4 p-4 bg-[var(--danger-soft)] border border-[#FECACA] dark:bg-[var(--danger-text)]/20 dark:border-[var(--danger)]/50`}>
                        <div className="flex items-center gap-2">
                          <AlertTriangle className="w-4 h-4 text-[var(--danger)] shrink-0" />
                          <span className="text-sm font-medium text-[var(--danger-text)] dark:text-[var(--danger)]">
                            {(() => { const c = bounces.domains.filter((d: BounceDomain) => d.bounce_rate_pct > 3 && d.sent >= 20).length; return c === 1 ? '1 domain exceeds the 3% hard bounce rate' : `${c} domains exceed the 3% hard bounce rate`; })()}
                          </span>
                        </div>
                      </div>
                    )}

                    {/* Bounces table */}
                    <div className={`${PANEL} overflow-hidden`}>
                      <SectionTitle
                        actions={
                          <span className={`${BADGE_NEUTRAL} tabular-nums`}>
                            {bounces.total_domains} domains · last {bounces.days} days
                          </span>
                        }
                      >
                        Bounce breakdown
                      </SectionTitle>
                      <div>
                        <div className="am-table-scroll"><table className={TABLE}>
                          <thead>
                            <tr>
                              <th className={TH}>Domain</th>
                              <th className={`${TH} text-right`}>Sent</th>
                              <th className={`${TH} hidden sm:table-cell text-right`}>Hard bounces</th>
                              <th className={`${TH} text-right`}>Hard rate</th>
                              <th className={`${TH} hidden sm:table-cell text-right`}>Soft bounces</th>
                              <th className={`${TH} hidden md:table-cell text-right`}>Soft rate</th>
                              <th className={`${TH} hidden sm:table-cell text-right`}>Policy bounces</th>
                              <th className={`${TH} hidden md:table-cell text-right`}>Policy rate</th>
                            </tr>
                          </thead>
                          <tbody>
                            {bounces.domains.length === 0 ? (
                              <tr>
                                <td colSpan={8}>
                                  <EmptyState
                                    icon={<Inbox className="w-5 h-5" />}
                                    title="No bounce data"
                                    description="No sent or bounced messages found in the selected window."
                                  />
                                </td>
                              </tr>
                            ) : (
                              bouncePager.pageItems.map((d: BounceDomain) => (
                                <tr key={d.domain} className={T.row}>
                                  <td className={`${TD} font-medium break-all`}>{d.domain}</td>
                                  <td className={`${TD} ${CODE} text-right tabular-nums`}>{d.sent}</td>
                                  <td className={`${TD} hidden sm:table-cell ${CODE} text-right tabular-nums`}>
                                    {d.hard_bounces}
                                  </td>
                                  <td className={`${TD} ${CODE} text-right tabular-nums`}>
                                    {d.sent >= 20 ? (
                                      <span className={d.bounce_rate_pct > 3 ? BADGE_BAD : BADGE_NEUTRAL}>
                                        {d.bounce_rate_pct.toFixed(1)}%
                                      </span>
                                    ) : (
                                      <span className={MUTED} title="Rate needs at least 20 sent messages">—</span>
                                    )}
                                  </td>
                                  <td className={`${TD} hidden sm:table-cell ${CODE} text-right tabular-nums`}>
                                    {d.soft_bounces}
                                  </td>
                                  <td className={`${TD} hidden md:table-cell ${CODE} text-right tabular-nums`}>
                                    {d.sent >= 20 ? `${d.soft_rate_pct.toFixed(1)}%` : '—'}
                                  </td>
                                  <td className={`${TD} hidden sm:table-cell ${CODE} text-right tabular-nums`}>
                                    {d.policy_bounces}
                                  </td>
                                  <td className={`${TD} hidden md:table-cell ${CODE} text-right tabular-nums`}>
                                    {d.sent >= 20 ? `${d.policy_rate_pct.toFixed(1)}%` : '—'}
                                  </td>
                                </tr>
                              ))
                            )}
                          </tbody>
                        </table></div>
                        <TablePager pager={bouncePager} label="Bounces" />
                      </div>
                    </div>

                    {/* Days selector */}
                    <div className={`${PANEL} p-5`}>
                      <label className={LABEL} htmlFor="delivery-days">Time window</label>
                      <select
                        id="delivery-days"
                        aria-label="Time window"
                        value={bounces.days}
                        onChange={(e) => {
                          const days = Number(e.target.value);
                          void getAdminBounces(days).then(setBounces);
                        }}
                        className={`${INPUT} w-auto sm:w-48`}
                      >
                        <option value={7}>Last 7 days</option>
                        <option value={30}>Last 30 days</option>
                        <option value={60}>Last 60 days</option>
                        <option value={90}>Last 90 days</option>
                      </select>
                    </div>
                  </>
                ) : (
                  <div className={`${PANEL} p-5`}>
                    <p className={`text-[13px] ${MUTED}`}>No bounce data loaded.</p>
                  </div>
                )}
              </>
            )}

            {/* ===================== TAB: SUSPENSIONS (F-052) ===================== */}
            {activeTab === 'suspensions' && (
              <>
                <PageHeader
                  title="Auto-suspensions"
                  description="Domains suspended due to bounce/spam thresholds. Admin review and unsuspend actions."
                />

                {suspensionsLoading ? (
                  <div className={`${PANEL} p-5`}>
                    <p className={`text-[13px] ${MUTED}`}>Loading suspension data…</p>
                    <SkeletonRows cols={6} />
                  </div>
                ) : suspensions.length === 0 ? (
                  <div className={`${PANEL} p-5`}>
                    <p className={`text-[13px] ${MUTED}`}>No domains currently suspended.</p>
                  </div>
                ) : (
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        <span className={`${BADGE_NEUTRAL} tabular-nums`}>
                          {suspensions.length} suspended
                        </span>
                      }
                    >
                      Suspension breakdown
                    </SectionTitle>
                    <div>
                      <div className="am-table-scroll"><table className={TABLE}>
                        <thead>
                          <tr>
                            <th className={TH}>Domain</th>
                            <th className={`${TH} hidden md:table-cell text-right`}>Trigger</th>
                            <th className={`${TH} hidden sm:table-cell text-right`}>Auto-unsuspend</th>
                            <th className={`${TH} hidden sm:table-cell text-right`}>Suspensions</th>
                            <th className={`${TH} text-right`}>Status</th>
                            <th className={`${TH} text-right`}>Actions</th>
                          </tr>
                        </thead>
                        <tbody>
                          {suspensionsPager.pageItems.map((s) => {
                            const isManualReview = s.auto_unsuspend_at === null;
                            return (
                              <tr key={s.domain} className={T.row}>
                                <td className={`${TD} font-medium break-all`}>{s.domain}</td>
                                <td className={`${TD} hidden md:table-cell ${CODE} text-right`}>
                                  {s.suspend_trigger ?? '—'}
                                </td>
                                <td className={`${TD} hidden sm:table-cell ${CODE} text-right`}>
                                  {s.auto_unsuspend_at ? fmtWhen(s.auto_unsuspend_at) : '—'}
                                </td>
                                <td className={`${TD} hidden sm:table-cell ${CODE} text-right tabular-nums`}>
                                  {s.suspension_count}
                                </td>
                                <td className={`${TD} text-right`}>
                                  <span className={isManualReview ? BADGE_BAD : BADGE_WARN}>
                                    {isManualReview ? 'Manual review' : 'Auto-suspend'}
                                  </span>
                                </td>
                                <td className={`${TD} text-right`}>
                                  <button
                                    onClick={() => handleUnsuspendDomain(s.domain)}
                                    className={btnIcon('danger')}
                                    title={`Unsuspend ${s.domain}`}
                                  >
                                    <Trash2 className="w-3.5 h-3.5" />
                                  </button>
                                </td>
                              </tr>
                            );
                          })}
                        </tbody>
                      </table></div>
                      <TablePager pager={suspensionsPager} label="Suspensions" />
                    </div>
                  </div>
                )}

                {/* Evaluation section */}
                <div className={`${PANEL} p-5`}>
                  <SectionTitle inset>Evaluate triggers</SectionTitle>
                  <p className={`mt-1 text-[12px] ${MUTED}`}>
                    Runs trigger evaluation over all domains (&gt;5% hard bounce rate,
                    &gt;0.3% complaint rate, IP on a blocklist). Admin initiates manually.
                  </p>
                  <button
                    onClick={handleEvaluateAutoSuspend}
                    className={btn('primary')}
                    disabled={suspensionsLoading}
                  >
                    <RotateCw className={`w-3.5 h-3.5 ${suspensionsLoading ? 'animate-spin' : ''}`} />
                    {suspensionsLoading ? ' Evaluating…' : 'Evaluate triggers'}
                  </button>
                  {suspendEvalResult && (
                    <div className={`${PANEL} mt-3 p-3 bg-[#F0F4FF] dark:bg-[var(--surface)]/20`}>
                      <div className="flex items-center gap-2">
                        <span className="text-[12px] font-medium">{suspendEvalResult.suspended_domains.length} suspended</span>
                        <span className="text-[12px] font-medium ml-2">{suspendEvalResult.manual_review_domains.length} manual review</span>
                      </div>
                      {suspendEvalResult.already_suspended.length > 0 && (
                        <div className="mt-1 text-[11px] text-[var(--text-muted)] dark:text-[var(--text-muted)]">
                          Already suspended: {suspendEvalResult.already_suspended.join(', ')}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              </>
            )}

            {/* ===================== TAB: SERVER NODES (F-011) ===================== */}
            {activeTab === 'servers' && (
              <>
                <PageHeader
                  title="Server nodes"
                  description="Registered nodes, roles, and drain states."
                  actions={
                    <button onClick={() => setShowAddNodeModal(true)} className={btn('primary')}>
                      <Plus className="w-3.5 h-3.5" />
                      Register node
                    </button>
                  }
                />

                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  {servers.map((n) => {
                    const svc = n.health?.services;
                    const upCount = svc ? [svc.mail, svc.redis, svc.postgres].filter(Boolean).length : 0;
                    return (
                      <div key={n.id} className={`${PANEL} p-5`}>
                        <div className="flex flex-wrap items-start justify-between gap-2">
                          <div className="min-w-0">
                            <div className="flex items-center gap-2">
                              <p className="truncate text-sm font-semibold text-[var(--text)] dark:text-white">
                                {n.hostname}
                              </p>
                              {n.isLocal ? (
                                <span className={BADGE_OK}>This server</span>
                              ) : (
                                <span className={BADGE_WARN}>Remote · not configured</span>
                              )}
                            </div>
                            <p className={`mt-1 text-[13px] break-words ${MUTED}`}>
                              {n.primaryIp} · {n.role} · {n.location} · group {n.group}
                            </p>
                          </div>
                          <span
                            className={
                              n.status === 'active'
                                ? BADGE_OK
                                : n.status === 'draining'
                                  ? BADGE_WARN
                                  : BADGE_NEUTRAL
                            }
                          >
                            {n.status}
                          </span>
                        </div>

                        {n.isLocal && n.health ? (
                          <>
                            <div className="mt-4 flex flex-wrap gap-2">
                              {(['mail', 'postgres', 'redis'] as const).map((s, idx) => {
                                const up = svc ? [svc.mail, svc.postgres, svc.redis][idx] : false;
                                return (
                                  <span key={s} className={up ? BADGE_OK : BADGE_BAD}>
                                    {s}: {up ? 'up' : 'down'}
                                  </span>
                                );
                              })}
                              <span className={BADGE_NEUTRAL}>{upCount}/3 up</span>
                            </div>
                            <div className="mt-4 space-y-3">
                              <div>
                                <div className="flex justify-between text-[12px]">
                                  <span className={MUTED}>Disk</span>
                                  <span className={`${CODE} tabular-nums`}>
                                    {fmtBytes(n.health.diskTotal - n.health.diskFree)} / {fmtBytes(n.health.diskTotal)}
                                  </span>
                                </div>
                                <div className="mt-1">
                                  <Bar value={pctOf(n.health.diskTotal - n.health.diskFree, n.health.diskTotal)} />
                                </div>
                              </div>
                              <div className="flex justify-between text-[12px]">
                                <span className={MUTED}>Load / uptime</span>
                                <span className={`${CODE} tabular-nums`}>
                                  {n.health.load.map((v) => v.toFixed(2)).join(' · ')} · {fmtUptime(n.health.uptimeSec)}
                                </span>
                              </div>
                            </div>
                          </>
                        ) : (
                          <p className={`mt-4 rounded-xl bg-[var(--warning-soft)] px-3.5 py-3 text-[13px] text-[var(--warning-text)] dark:bg-[var(--warning-text)]/10 dark:text-[var(--warning)]`}>
                            Health unknown — remote monitoring needs an SSH key or agent on this node,
                            which is not configured in this build.
                          </p>
                        )}

                        <div className="mt-4 flex flex-wrap items-center gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
                          {(['active', 'maintenance', 'draining'] as const).map((s) => (
                            <button
                              key={s}
                              onClick={() => void handleNodeStatus(n, s)}
                              disabled={n.status === s}
                              className={btn(n.status === s ? 'primary' : 'outline', 'xs')}
                            >
                              {s === 'active' ? (
                                <Play className="w-3 h-3" />
                              ) : s === 'draining' ? (
                                <RefreshCcwDot className="w-3 h-3" />
                              ) : (
                                <Power className="w-3 h-3" />
                              )}
                              {s}
                            </button>
                          ))}
                        </div>
                      </div>
                    );
                  })}
                </div>
                {servers.length === 0 && loading && (
                  <div className={`${PANEL} p-5`}>
                    <SkeletonRows cols={1} rows={2} />
                  </div>
                )}
              </>
            )}

            {/* ===================== TAB: RATE LIMITS (F-019) ===================== */}
            {activeTab === 'ratelimits' && (
              <>
                <PageHeader
                  title="Rate limits"
                  description="Server and per-ISP send caps with current utilization."
                />
                {rateLimits ? (
                  <>
                    <div className={`${PANEL} p-5`}>
                      <div className="flex flex-wrap items-baseline justify-between gap-2">
                        <p className="text-[13px] font-medium text-[var(--text)] dark:text-white">Server total</p>
                        <span className={`${CODE} text-[13px] tabular-nums ${MUTED}`}>
                          {rateLimits.server.sentToday.toLocaleString()} sent today · limit {rateLimits.server.limitPerHour.toLocaleString()}/hour
                        </span>
                      </div>
                      <div className="mt-2">
                        <Bar value={rateLimits.server.utilizationPct} />
                      </div>
                    </div>
                    <div className={`${PANEL} overflow-hidden`}>
                      <SectionTitle>Per-ISP caps</SectionTitle>
                      <div className="am-table-scroll"><table className={TABLE_FIT}>
                        <thead>
                          <tr>
                            <th className={TH}>Destination</th>
                            <th className={TH}>Limit / hour</th>
                            <th className={TH}>Sent today</th>
                            <th className={TH}>Utilization</th>
                          </tr>
                        </thead>
                        <tbody>
                          {rateLimits.isps.map((isp) => (
                            <tr key={isp.isp} className={T.row}>
                              <td className={`${TD} font-medium break-all`}>{isp.isp}</td>
                              <td className={`${TD} ${CODE} tabular-nums`}>{isp.limitPerHour.toLocaleString()}</td>
                              <td className={`${TD} ${CODE} tabular-nums`}>{isp.sentToday.toLocaleString()}</td>
                              <td className={TD}>
                                <div className="flex items-center gap-2">
                                  <div className="flex-1"><Bar value={isp.utilizationPct} /></div>
                                  <span className={`${CODE} text-[12px] tabular-nums ${MUTED}`}>{isp.utilizationPct.toFixed(0)}%</span>
                                </div>
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table></div>
                      <p className={`border-t border-[var(--border)] px-5 py-3 text-xs dark:border-[var(--border)] ${MUTED}`}>
                        {rateLimits.note}
                      </p>
                    </div>
                  </>
                ) : (
                  <div className={`${PANEL} p-5`}>
                    <p className={`text-[13px] ${MUTED}`}>Loading…</p>
                  </div>
                )}
              </>
            )}

            {/* ===================== TAB: MTA & MIGRATION (F-021/F-022) ===================== */}
            {activeTab === 'mta' && (
              <>
                <PageHeader
                  title="MTA configuration & migration"
                  description="Postfix/Dovecot config templates with diff + rollback, and domain migration jobs."
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Configuration templates</SectionTitle>
                  <div className="divide-y divide-[var(--border)]">
                    {mtaTemplates.map((t) => (
                      <div key={t.id} className="flex flex-wrap items-center justify-between gap-3 px-5 py-4"><div className="min-w-0">
                        <p className="text-sm font-semibold text-[var(--text)] dark:text-white">{t.name}</p>
                        <p className={`mt-1 text-[12px] ${MUTED}`}>{t.description}</p>
                        </div>
                        <button onClick={() => void handleApplyTemplate(t.id)} className={btn('outline', 'xs')}>
                          Preview & apply
                        </button>
                      </div>
                    ))}
                  </div>
                  {mtaResult && (
                    <div className="border-t border-[var(--border)] p-6 dark:border-[var(--border)]">
                      <p className="text-[12px] font-semibold tracking-[0.04em] text-[var(--text-muted)]">
                        RENDERED CONFIG — template “{mtaResult.template}”
                      </p>
                      <pre className={`mt-2 whitespace-pre-wrap break-words rounded-lg bg-[var(--canvas)] p-4 ${CODE} text-gray-700 dark:bg-[var(--canvas)] dark:text-gray-300`}>
                        {mtaResult.rendered}
                      </pre>
                      <p className={`mt-3 text-[12px] font-semibold ${MUTED}`}>Diff vs current config</p>
                      <pre className={`mt-1 max-h-48 overflow-y-auto rounded-lg bg-[var(--canvas)] p-4 ${CODE} text-gray-700 dark:bg-[var(--canvas)] dark:text-gray-300 whitespace-pre-wrap break-words`}>
                        {mtaResult.diff.length > 0 ? mtaResult.diff.join('\n') : '(no textual diff — template starts from the live file)'}
                      </pre>
                      <p className={`mt-3 text-xs ${MUTED}`}>{mtaResult.note}</p>
                    </div>
                  )}
                  {mtaVersions.length > 0 && (
                    <div className="border-t border-[var(--border)] px-5 py-4 dark:border-[var(--border)]">
                      <p className={`text-[12px] font-semibold ${MUTED}`}>Config snapshots (rollback points)</p>
                      <ul className="mt-2 space-y-1">
                        {mtaVersions.map((v) => (
                          <li key={v.id} className={`${CODE} text-[12px] ${MUTED}`}>
                            v{v.id} · {v.template_id} · {fmtBytes(v.size_bytes)} · {fmtWhen(v.created_at)} · {v.file}
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Domain migration</SectionTitle>
                  <form
                    className="grid grid-cols-1 items-end gap-3 border-b border-[var(--border)] p-6 dark:border-[var(--border)] sm:grid-cols-[1fr_1fr_auto]"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleCreateMigration();
                    }}
                  >
                    <div>
                      <label className={LABEL} htmlFor="mig-domain">Domain</label>
                      <select
                        id="mig-domain"
                        value={migDomain}
                        onChange={(e) => setMigDomain(e.target.value)}
                        className={INPUT}
                      >
                        <option value="">Select domain…</option>
                        {domains.map((d) => (
                          <option key={d.id} value={d.name}>{d.name}</option>
                        ))}
                      </select>
                    </div>
                    <div>
                      <label className={LABEL} htmlFor="mig-target">Target node</label>
                      <select
                        id="mig-target"
                        value={migTarget}
                        onChange={(e) => setMigTarget(e.target.value)}
                        className={INPUT}
                      >
                        <option value="">Select node…</option>
                        {servers.map((n) => (
                          <option key={n.id} value={n.id}>
                            {n.hostname}{n.isLocal ? ' (this server)' : ''}
                          </option>
                        ))}
                      </select>
                    </div>
                    <button type="submit" className={btn('primary')}>
                      <ArrowLeftRight className="w-3.5 h-3.5" />
                      Create migration
                    </button>
                  </form>
                  <div className="divide-y divide-[var(--border)] dark:divide-[var(--border)]">
                    {migrations.map((m) => (
                      <div key={m.id} className="px-5 py-4">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <p className="text-sm font-medium break-words text-[var(--text)] dark:text-white">
                            {m.domain} → {m.target_node}
                          </p>
                          <span className={m.status === 'blocked' ? BADGE_WARN : BADGE_NEUTRAL}>{m.status}</span>
                        </div>
                        <div className="mt-2 flex flex-wrap gap-1.5">
                          {m.steps.map((s) => (
                            <span
                              key={s.name}
                              className={s.status === 'done' ? BADGE_OK : s.status === 'blocked' ? BADGE_BAD : BADGE_NEUTRAL}
                            >
                              {s.name}
                            </span>
                          ))}
                        </div>
                        <p className={`mt-2 text-xs ${MUTED}`}>{m.note}</p>
                      </div>
                    ))}
                    {migrations.length === 0 && (
                      <p className={`px-5 py-4 text-[13px] ${MUTED}`}>
                        No migration jobs. Register a remote node first — real migrations need a sync channel to it.
                      </p>
                    )}
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: NOTIFICATIONS (F-009) ===================== */}
            {activeTab === 'notifications' && (
              <>
                <PageHeader
                  title="Notifications"
                  description="Threshold-triggered alerts for queue, disk, services, and backups."
                />
                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={<span className={BADGE_NEUTRAL}>{notifUnread} unread</span>}
                    >
                      Alerts
                    </SectionTitle>
                    <div className="max-h-[420px] divide-y divide-[var(--border)] overflow-y-auto dark:divide-[var(--border)]">
                      {notifs.length === 0 && (
                        <p className={`px-5 py-6 text-[13px] ${MUTED}`}>
                          No alerts. Everything is inside the configured thresholds.
                        </p>
                      )}
                      {notifs.map((n) => (
                        <div key={n.id} className={`px-6 py-4 ${n.read ? 'opacity-60' : ''}`}>
                          <div className="flex items-start justify-between gap-3">
                            <div className="min-w-0">
                              <div className="flex items-center gap-2">
                                <span className={n.severity === 'critical' ? BADGE_BAD : BADGE_WARN}>
                                  {n.severity === 'critical' ? 'Critical' : 'Warning'}
                                </span>
                                <p className="text-[13px] font-medium break-words text-[var(--text)] dark:text-white">{n.title}</p>
                              </div>
                              <p className={`mt-1 text-[12px] break-words ${MUTED}`}>{n.detail}</p>
                              <p className={`mt-1 text-[11px] ${MUTED} tabular-nums`}>{fmtWhen(n.createdAt)}</p>
                            </div>
                            <div className="flex shrink-0 gap-1">
                              {!n.read && (
                                <button
                                  onClick={() => {
                                    void markNotifRead(n.id).then(loadNotifs);
                                  }}
                                  className={btn('ghost', 'xs')}
                                >
                                  Mark read
                                </button>
                              )}
                              <button
                                onClick={() => {
                                  void dismissNotif(n.id).then(loadNotifs);
                                }}
                                className={btnIcon('ghost')}
                                title="Dismiss"
                                aria-label={`Dismiss ${n.title}`}
                              >
                                <X className="w-3.5 h-3.5" />
                              </button>
                            </div>
                          </div>
                        </div>
                      ))}
                    </div>
                    <p className={`border-t border-[var(--border)] px-5 py-3 text-xs dark:border-[var(--border)] ${MUTED}`}>
                      Delivery: {notifDelivery || 'in-panel'}.
                    </p>
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle>Thresholds & delivery</SectionTitle>
                    <form
                      className="space-y-4 px-5 py-5"
                      onSubmit={(e) => {
                        e.preventDefault();
                        void handleSaveRules();
                      }}
                    >
                      <div>
                        <label className={LABEL} htmlFor="rule-queue">Queue spike threshold (messages)</label>
                        <input id="rule-queue" type="number" min={1} value={ruleQueue} onChange={(e) => setRuleQueue(e.target.value)} className={`${INPUT} font-mono tabular-nums`} />
                      </div>
                      <div>
                        <label className={LABEL} htmlFor="rule-disk">Disk usage threshold (%)</label>
                        <input id="rule-disk" type="number" min={1} max={99} value={ruleDisk} onChange={(e) => setRuleDisk(e.target.value)} className={`${INPUT} font-mono tabular-nums`} />
                      </div>
                      <div>
                        <label className={LABEL} htmlFor="rule-uptime">Service uptime threshold (%, 24h)</label>
                        <input id="rule-uptime" type="number" min={0} max={100} value={ruleUptime} onChange={(e) => setRuleUptime(e.target.value)} className={`${INPUT} font-mono tabular-nums`} />
                      </div>
                      {notifRules && (
                        <p className={`text-[12px] ${MUTED}`}>
                          Backup alert: warn when the newest backup is older than{' '}
                          {notifRules.backup_stale_days} day(s). Delivery target{' '}
                          <span className={`${CODE} break-all`}>{notifRules.email_to || '—'}</span>; Slack/Telegram
                          webhook and admin-email delivery are not configured in this build.
                        </p>
                      )}
                      <button type="submit" className={btn('primary')}>
                        Save thresholds
                      </button>
                    </form>
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: MAIL SECURITY (F-035..F-046) ===================== */}
            {activeTab === 'security' && (
              <>
                <PageHeader
                  title="Mail security"
                  description="DKIM, DMARC, MTA-STS, TLS-RPT, ARC, certificates, spam and brute-force protection — DKIM signing live from Rspamd."
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Domain</SectionTitle>
                  <div className="flex flex-wrap items-end gap-x-6 gap-y-3 px-5 py-4">
                    <div className="w-full sm:w-auto sm:min-w-[220px]">
                      <label className={LABEL} htmlFor="sec-domain">
                        Per-domain records apply to
                      </label>
                      <select
                        id="sec-domain"
                        className={INPUT}
                        value={secDomain || domains[0]?.name || ''}
                        onChange={(e) => setSecDomain(e.target.value)}
                      >
                        {domains.map((d) => (
                          <option key={d.id} value={d.name}>
                            {d.name}
                          </option>
                        ))}
                      </select>
                    </div>
                    <p className="max-w-xl flex-1 text-[13px] leading-relaxed text-[var(--text-muted)]">
                      DKIM keys, certificates, spam and brute-force settings are server-wide. DMARC,
                      MTA-STS and TLS-RPT are shown per domain.
                    </p>
                  </div>
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      secDkim ? (
                        secDkim.rspamdReachable ? (
                          <span className={BADGE_OK}>Rspamd live</span>
                        ) : (
                          <span className={BADGE_BAD}>Rspamd unreachable</span>
                        )
                      ) : undefined
                    }
                  >
                    DKIM signing keys
                  </SectionTitle>
                  <div>
                    <div className="am-table-scroll"><table className={TABLE}>
                      <thead>
                        <tr>
                          <th className={TH}>Domain</th>
                          <th className={`${TH} hidden sm:table-cell`}>Selector</th>
                          <th className={`${TH} hidden md:table-cell`}>Algorithm</th>
                          <th className={`${TH} hidden md:table-cell`}>Stage</th>
                          <th className={TH}>DNS status</th>
                          <th className={`${TH} text-right`}>DNS record</th>
                        </tr>
                      </thead>
                      <tbody>
                        {dkimPager.pageItems.map((k) => (
                          <tr key={k.id ?? `${k.domain}-${k.selector}`} className={T.row}>
                            <td className={`${TD} font-medium ${T.primary} break-all`}>{k.domain}</td>
                            <td className={`${TD} hidden sm:table-cell ${CODE} break-all`}>{k.selector}</td>
                            <td className={`${TD} hidden md:table-cell`}>{k.algorithm}</td>
                            <td className={`${TD} hidden md:table-cell`}>{k.stage}</td>
                            <td className={TD}>
                              {k.dnsStatus === 'published' ? (
                                <span className={BADGE_OK}>Published</span>
                              ) : k.dnsStatus === 'mismatch' ? (
                                <span className={BADGE_BAD}>Mismatch</span>
                              ) : k.dnsStatus === 'missing' ? (
                                <span className={BADGE_WARN}>Not published</span>
                              ) : (
                                <span className={BADGE_NEUTRAL}>Unknown</span>
                              )}
                            </td>
                            <td className={`${TD} text-right`}>
                              <button
                                onClick={() => {
                                  void navigator.clipboard.writeText(
                                    `${k.dnsHost} TXT ${k.dnsRecord}`,
                                  );
                                  onNotify('DKIM record copied', 'info');
                                }}
                                className={btnIcon('ghost')}
                                aria-label="Copy DKIM record"
                                title="Copy DKIM record"
                              >
                                <Copy className="w-3.5 h-3.5" />
                              </button>
                            </td>
                          </tr>
                        ))}
                        {(secDkim?.keys ?? []).length === 0 && (
                          <tr>
                            <td colSpan={6}>
                              <EmptyState
                                icon={<ShieldCheck className="w-5 h-5" />}
                                title="No DKIM keys returned"
                              />
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table></div>
                    <TablePager pager={dkimPager} label="DKIM keys" />
                  </div>
                  <div className="flex flex-wrap items-center gap-3 border-t border-[var(--border)] px-5 py-4">
                    <button
                      type="button"
                      className={btn('primary')}
                      disabled={secBusy}
                      onClick={() => void handleSecRotateDkim()}
                    >
                      {secBusy ? 'Rotating...' : 'Rotate DKIM key'}
                    </button>
                    {secMsg && <span className="text-[12px] text-[var(--text-muted)]">{secMsg}</span>}
                  </div>
                  <p className="px-5 py-3 text-[12px] leading-relaxed text-[var(--text-muted)]">
                    Signing on means outgoing mail is signed with the key. Receivers can
                    verify it only after the DNS TXT record is published — that is the
                    DNS status column. Keys are listed per selector, so there can be
                    more keys than domains.
                  </p>
                  {secDkim?.note && (
                    <p className="border-t border-[var(--border)] px-5 py-3 text-[12px] leading-relaxed text-[var(--text-muted)]">
                      {secDkim.note}
                    </p>
                  )}
                </div>

                <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        secDmarc ? (
                          secDmarc.found ? (
                            <span className={BADGE_OK}>Record found</span>
                          ) : secDmarc.internalDomain ? (
                            <span className={BADGE_NEUTRAL}>Internal domain</span>
                          ) : (
                            <span className={BADGE_WARN}>Not published</span>
                          )
                        ) : undefined
                      }
                    >
                      DMARC
                    </SectionTitle>
                    <div className="space-y-3 px-5 py-5">
                      {secDmarc?.record ? (
                        <div className="flex items-start gap-2">
                          <code className={`${CODE} flex-1 break-all rounded-[8px] bg-[var(--surface-muted)] px-3 py-2`}>
                            {secDmarc.dnsHost} TXT {secDmarc.record}
                          </code>
                          <button
                            onClick={() => {
                              void navigator.clipboard.writeText(
                                `${secDmarc.dnsHost} TXT ${secDmarc.record ?? ''}`,
                              );
                              onNotify('DMARC record copied', 'info');
                            }}
                            className={btnIcon('ghost')}
                            aria-label="Copy DMARC record"
                            title="Copy DMARC record"
                          >
                            <Copy className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      ) : (
                        <p className="text-[13px] text-[var(--text-muted)]">
                          {secDmarc?.internalDomain
                            ? 'Internal/test domain — no public DNS zone, so DMARC cannot be published for it. Templates for a real domain:'
                            : 'No DMARC record published for this domain yet. Suggested starting points:'}
                        </p>
                      )}
                      {secDmarc && (
                        <div className="space-y-1.5">
                          {Object.entries(secDmarc.wizard).map(([policy, rec]) => (
                            <div key={policy} className="flex items-center gap-2">
                              <span className={BADGE_NEUTRAL}>
                                p={policy}
                              </span>
                              <code className={`${CODE} flex-1 break-all`}>{rec}</code>
                              <button
                                onClick={() => {
                                  void navigator.clipboard.writeText(rec);
                                  onNotify('DMARC template copied', 'info');
                                }}
                                className={btnIcon('ghost')}
                                aria-label="Copy DMARC template"
                                title="Copy DMARC template"
                              >
                                <Copy className="w-3.5 h-3.5" />
                              </button>
                            </div>
                          ))}
                        </div>
                      )}
                      {secDmarc?.note && (
                        <p className="text-[12px] leading-relaxed text-[var(--text-muted)]">{secDmarc.note}</p>
                      )}
                    </div>
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle>MTA-STS &amp; TLS-RPT</SectionTitle>
                    <div className="space-y-4 px-5 py-5">
                      <div>
                        <p className={`mb-1.5 text-[12px] font-semibold ${T.primary}`}>MTA-STS</p>
                        {secMtaSts?.dnsTxt && secMtaSts.dnsTxt.length > 0 ? (
                          <code className={`${CODE} block break-all rounded-[8px] bg-[var(--surface-muted)] px-3 py-2`}>
                            {secMtaSts.dnsTxtHost} TXT {secMtaSts.dnsTxt.join(' ')}
                          </code>
                        ) : (
                          <code className={`${CODE} block break-all rounded-[8px] bg-[var(--surface-muted)] px-3 py-2`}>
                            Template: {secMtaSts?.recordTemplate ?? '—'}
                          </code>
                        )}
                        <p className="mt-1.5 text-[12px] text-[var(--text-muted)]">
                          Policy: {secMtaSts?.dnsWellKnown ?? '—'}
                        </p>
                      </div>
                      <div>
                        <p className={`mb-1.5 text-[12px] font-semibold ${T.primary}`}>TLS-RPT</p>
                        {secTlsRpt?.dnsTxt && secTlsRpt.dnsTxt.length > 0 ? (
                          <code className={`${CODE} block break-all rounded-[8px] bg-[var(--surface-muted)] px-3 py-2`}>
                            {secTlsRpt.dnsTxtHost} TXT {secTlsRpt.dnsTxt.join(' ')}
                          </code>
                        ) : (
                          <code className={`${CODE} block break-all rounded-[8px] bg-[var(--surface-muted)] px-3 py-2`}>
                            Template: {secTlsRpt?.recordTemplate ?? '—'}
                          </code>
                        )}
                        <p className="mt-1.5 text-[12px] text-[var(--text-muted)]">
                          Reports received: {String(secTlsRpt?.reportsReceived ?? '—')}
                        </p>
                      </div>
                      {(secMtaSts?.note || secTlsRpt?.note) && (
                        <p className="text-[12px] leading-relaxed text-[var(--text-muted)]">
                          {secMtaSts?.note ?? secTlsRpt?.note}
                        </p>
                      )}
                    </div>
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        <span className={BADGE_NEUTRAL}>
                          {String(secCerts?.certificateCount ?? secCerts?.certificates?.length ?? 0)} probed
                        </span>
                      }
                    >
                      TLS certificates
                    </SectionTitle>
                    <div className="space-y-3 px-5 py-5">
                      {(secCerts?.certificates ?? []).map((c, i) => (
                        <div
                          key={`${c.listener}-${i}`}
                          className="rounded-xl border border-[var(--border)] px-3.5 py-3"
                        >
                          <p className={`${CODE} text-[12px] font-medium ${T.primary}`}>
                            {c.listener}
                          </p>
                          <p className="mt-1 text-[12px] text-[var(--text-muted)]">
                            {c.subject ?? 'Unknown subject'}
                          </p>
                          <p className="text-[12px] text-[var(--text-muted)]">{c.issuer ?? ''}</p>
                          {(c.validity ?? []).map((v) => (
                            <p key={v} className="text-[12px] text-[var(--text-muted)]">
                              {v}
                            </p>
                          ))}
                        </div>
                      ))}
                      {(secCerts?.certificates ?? []).length === 0 && (
                        <EmptyState
                          icon={<ShieldCheck className="w-5 h-5" />}
                          title="No certificates probed"
                        />
                      )}
                      {secCerts?.note && (
                        <p className="text-[12px] leading-relaxed text-[var(--text-muted)]">{secCerts.note}</p>
                      )}
                    </div>
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        secSpam ? (
                          secSpam.live ? (
                            <span className={BADGE_OK}>Live</span>
                          ) : (
                            <span className={BADGE_BAD}>Unreachable</span>
                          )
                        ) : undefined
                      }
                    >
                      Spam &amp; brute-force protection
                    </SectionTitle>
                    <div className="space-y-3 px-5 py-5">
                      <div className="flex flex-wrap gap-2">
                        <span className={BADGE_NEUTRAL}>
                          Scanned: {String(secSpam?.scanned ?? '—')}
                        </span>
                        <span className={BADGE_NEUTRAL}>
                          Spam: {String(secSpam?.spamCount ?? '—')} · Rejected: {String(secSpam?.rejected ?? '—')}
                        </span>
                        <span className={BADGE_NEUTRAL}>
                          Blocklist checks: {String(secSpam?.dnsblCount ?? '—')}
                        </span>
                        <span className={BADGE_NEUTRAL}>
                          Spam filter rules: {String(secSpam?.ruleCount ?? '—')}
                        </span>
                        <span className={BADGE_NEUTRAL}>
                          Blocked IPs: {String(secBrute?.blockedIps ?? '—')}
                        </span>
                        <span className={BADGE_NEUTRAL}>
                          Whitelisted IPs: {String(secBrute?.whitelistedIps ?? '—')}
                        </span>
                        {secArc &&
                          (secArc.settings?.signingConfigured ? (
                            <span className={BADGE_OK}>ARC signing on</span>
                          ) : (
                            <span className={BADGE_WARN}>ARC signing not configured</span>
                          ))}
                        {secBrute &&
                          (secBrute.settings?.mailJailConfigured ? (
                            <span className={BADGE_OK}>Mail jail on</span>
                          ) : (
                            <span className={BADGE_WARN}>No mail jail</span>
                          ))}
                      </div>
                      {secSpam?.spamassassin && (
                        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--border)] px-4 py-3">
                          <div className="min-w-0">
                            <p className={`text-[13px] font-medium ${T.primary}`}>SpamAssassin</p>
                            <p className="mt-0.5 text-[12px] text-[var(--text-muted)]">
                              Content scoring → Junk · Required score{' '}
                              {secSpam.spamassassin.requiredScore ?? 5}
                            </p>
                          </div>
                          {secSpam.spamassassin.running ? (
                            <span className={BADGE_OK}>Running</span>
                          ) : secSpam.spamassassin.installed ? (
                            <span className={BADGE_BAD}>Not running</span>
                          ) : (
                            <span className={BADGE_WARN}>Not installed</span>
                          )}
                        </div>
                      )}
                      {secSpam?.quarantine && (
                        <p className="text-[12px] leading-relaxed text-[var(--text-muted)]">
                          {secSpam.quarantine}
                        </p>
                      )}
                      {secSpam?.note && (
                        <p className="text-[12px] leading-relaxed text-[var(--text-muted)]">{secSpam.note}</p>
                      )}
                      {secBrute?.note && (
                        <p className="text-[12px] leading-relaxed text-[var(--text-muted)]">{secBrute.note}</p>
                      )}
                      {secArc?.note && (
                        <p className="text-[12px] leading-relaxed text-[var(--text-muted)]">{secArc.note}</p>
                      )}
                      <dl className="grid grid-cols-1 gap-x-6 gap-y-2 rounded-xl border border-[var(--border)] px-4 py-3 text-[13px] sm:grid-cols-2">
                        {[
                          ['Spam filtering', secSpam?.live ? 'Live' : 'Unreachable'],
                          ['SpamAssassin', secSpam?.spamassassin?.running ? 'Running' : secSpam?.spamassassin?.installed ? 'Not running' : 'Not installed'],
                          ['Brute-force protection', secBrute?.settings?.mailJailConfigured ? 'Mail jail on' : 'No mail jail'],
                          ['ARC verification', 'Active'],
                          ['ARC signing', secArc?.settings?.signingConfigured ? 'On (selector arc)' : 'Not configured'],
                          ['Blocked IPs', String(secBrute?.blockedIps ?? '—')],
                        ].map(([label, value]) => (
                          <div key={label} className="flex items-baseline justify-between gap-3">
                            <dt className={MUTED}>{label}</dt>
                            <dd className="font-medium text-[var(--text)]">{value}</dd>
                          </div>
                        ))}
                      </dl>
                    </div>
                  </div>
                </div>
              </>
            )}

            {/* ===================== TAB: ACCOUNT ===================== */}
            {activeTab === 'account' && (
              <>
                <PageHeader
                  title="Account"
                  description="Manage the signed-in administrator account."
                />
                <ChangePasswordForm onNotify={onNotify} />
              </>
            )}

            {/* ===================== TAB: LOGIN ACTIVITY (F-008/F-010) ===================== */}
            {activeTab === 'activity' && (
              <>
                <PageHeader
                  title="Login activity"
                  description="Admin sign-ins, active sessions, and the role model."
                />
                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      <button onClick={() => void loadLoginLog()} className={btn('outline', 'xs')}>
                        <RotateCw className="w-3 h-3" />
                        Refresh
                      </button>
                    }
                  >
                    Active admin sessions
                  </SectionTitle>
                  <div className="am-table-scroll"><table className={TABLE_FIT}>
                    <thead>
                      <tr>
                        <th className={TH}>User</th>
                        <th className={TH}>IP</th>
                        <th className={TH}>Since</th>
                        <th className={`${TH} text-right`}>Actions</th>
                      </tr>
                    </thead>
                    <tbody>
                      {sessionsPager.pageItems.map((s) => (
                        <tr key={s.id} className={T.row}>
                          <td className={`${TD} max-w-[220px] truncate font-medium`} title={s.username}>
                            {s.username}
                          </td>
                          <td className={`${TD} ${CODE} ${MUTED} break-all`}>{s.ip}</td>
                          <td className={`${TD} ${MUTED} tabular-nums`}>{fmtWhen(s.created_at)}</td>
                          <td className={T.actions}>
                            <button onClick={() => handleRevokeSession(s)} className={btn('danger', 'xs')}>
                              Force logout
                            </button>
                          </td>
                        </tr>
                      ))}
                      {sessionRows.length === 0 && (
                        <tr>
                          <td colSpan={4} className={`px-4 py-4 text-[13px] ${MUTED}`}>
                            No active sessions this server run.
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table></div>
                  <TablePager pager={sessionsPager} label="Sessions" />
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Login history (this server run)</SectionTitle>
                  <div className="am-table-scroll"><table className={TABLE}>
                    <thead>
                      <tr>
                        <th className={TH}>Time</th>
                        <th className={TH}>User</th>
                        <th className={TH}>IP</th>
                        <th className={`${TH} hidden md:table-cell`}>User agent</th>
                        <th className={TH}>Result</th>
                      </tr>
                    </thead>
                    <tbody>
                      {loginsPager.pageItems.map((l, i) => (
                        <tr key={i} className={T.row}>
                          <td className={`${TD} ${MUTED} tabular-nums`}>{fmtWhen(l.ts)}</td>
                          <td className={`${TD} max-w-[220px] truncate font-medium`} title={l.username}>
                            {l.username}
                          </td>
                          <td className={`${TD} ${CODE} ${MUTED} break-all`}>{l.ip}</td>
                          <td className={`${TD} hidden max-w-[280px] truncate text-[12px] md:table-cell ${MUTED}`}>
                            {l.user_agent}
                          </td>
                          <td className={TD}>
                            <span className={l.success ? BADGE_OK : BADGE_BAD}>
                              {l.success ? 'Success' : 'Failed'}
                            </span>
                          </td>
                        </tr>
                      ))}
                      {loginRows.length === 0 && (
                        <tr>
                          <td colSpan={5}>
                            <EmptyState icon={<Lock className="w-5 h-5" />} title="No logins recorded yet" />
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table></div>
                  <TablePager pager={loginsPager} label="Login activity" />
                  {loginGeoNote && (
                    <p className={`border-t border-[var(--border)] px-5 py-3 text-xs dark:border-[var(--border)] ${MUTED}`}>
                      {loginGeoNote}
                    </p>
                  )}
                </div>
              </>
            )}

            {/* ===================== TAB 6: STORAGE ===================== */}
            {activeTab === 'storage' && (
              <>
                <PageHeader
                  title="Mailbox storage"
                  description="Mailbox quota usage across all domains, reported by the admin API."
                />

                <div className={`${PANEL} grid grid-cols-3 divide-x divide-[var(--border)]`}>
                  {[
                    ['Used', storage ? fmtBytes(storage.used_bytes) : '—'],
                    ['Free', storage ? fmtBytes(storage.free_bytes) : '—'],
                    ['Allocated quota', storage ? fmtBytes(storage.total_bytes) : '—'],
                  ].map(([label, value]) => (
                    <div key={label} className="px-5 py-4">
                      <div className={`text-xs font-medium ${MUTED}`}>{label}</div>
                      <div className="mt-1.5 text-2xl font-semibold tabular-nums text-[var(--text)] dark:text-[var(--text)]">
                        {value}
                      </div>
                    </div>
                  ))}
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Capacity</SectionTitle>
                  <div className="space-y-2 px-5 py-4">
                    {storage && storage.total_bytes > 0 ? (
                      <>
                        <div className="h-2 w-full overflow-hidden rounded-full bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5">
                          <div
                            className="h-full rounded-full bg-[var(--primary)] dark:bg-[var(--accent)]"
                            style={{
                              width: `${Math.min(100, Math.round((storage.used_bytes / storage.total_bytes) * 100))}%`,
                            }}
                          />
                        </div>
                        <p className={`text-right text-[11px] ${MUTED} tabular-nums`}>
                          {Math.round((storage.used_bytes / storage.total_bytes) * 100)}% used
                        </p>
                      </>
                    ) : (
                      <p className={`text-[12px] ${MUTED}`}>Capacity information unavailable.</p>
                    )}
                  </div>
                  <div className="am-table-scroll"><table className={TABLE_FIT}>
                    <tbody>
                      <tr className={T.row}>
                        <td className={`${TD} font-medium`}>Backend</td>
                        <td className={`${TD} ${CODE} ${MUTED}`}>{storage?.storage_type ? storage.storage_type.replace(/_/g, ' ').replace(/^./, (c) => c.toUpperCase()) : '—'}</td>
                      </tr>
                      <tr className={T.row}>
                        <td className={`${TD} font-medium`}>Mail store</td>
                        <td className={`${TD} ${CODE} ${MUTED} break-all`}>{storage ? 'Maildir (Dovecot)' : '—'}</td>
                      </tr>
                    </tbody>
                  </table></div>
                </div>
              </>
            )}

            {/* ===================== TAB 7: SYSTEM ===================== */}
            {activeTab === 'system' && (
              <>
                <PageHeader
                  title="System controls"
                  description="Cluster service orchestration and maintenance."
                />

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle>Cluster operations</SectionTitle>
                  <div className="flex flex-wrap gap-2 px-5 py-5">
                    <button onClick={() => void handleBackup()} className={btn('outline')}>
                      <Database className="w-3.5 h-3.5" />
                      Create database backup
                    </button>
                    <button onClick={() => void handleRestart()} className={btn('danger')}>
                      <RotateCw className="w-3.5 h-3.5" />
                      Restart mail service
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        <span className={`${healthyCount === 3 ? BADGE_OK : BADGE_WARN} tabular-nums`}>
                          {healthyCount} / 3 healthy
                        </span>
                      }
                    >
                      Service checks
                    </SectionTitle>
                    <div className="am-table-scroll"><table className={TABLE_FIT}>
                      <thead>
                        <tr>
                          <th className={TH}>Service</th>
                          <th className={TH}>State</th>
                        </tr>
                      </thead>
                      <tbody>
                        {(['postgres', 'redis', 'mail'] as const).map((svc) => (
                          <tr key={svc} className={T.row}>
                            <td className={`${TD} ${CODE}`}>{svc}</td>
                            <td className={TD}>
                              <span className={healthData?.checks[svc] ? BADGE_OK : BADGE_BAD}>
                                {healthData?.checks[svc] ? 'up' : 'down'}
                              </span>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table></div>
                  </div>

                  <div className={`${PANEL} overflow-hidden`}>
                    <SectionTitle
                      actions={
                        <span className={`${BADGE_NEUTRAL} ${CODE} max-w-full truncate`}>
                          /usr/local/bin/affinmail
                        </span>
                      }
                    >
                      CLI management
                    </SectionTitle>
                    <div className={`${CODE} space-y-0.5 border-t border-[var(--border)] bg-[var(--canvas)] p-4 dark:border-[var(--border)] dark:bg-[var(--canvas)]`}>
                      {['status', 'restart', 'update', 'backup', 'logs mail'].map((cmd) => (
                        <p key={cmd} className="text-gray-700 dark:text-gray-300">
                          <span className="select-none text-gray-400">$ </span>
                          affinmail {cmd}
                        </p>
                      ))}
                    </div>
                  </div>
                </div>

                <div className={`${PANEL} overflow-hidden`}>
                  <SectionTitle
                    actions={
                      <button
                        onClick={() => void loadLogs()}
                        className={btn('outline', 'xs')}
                        disabled={logsLoading}
                      >
                        <RotateCw className={`w-3 h-3 ${logsLoading ? 'animate-spin' : ''}`} />
                        Refresh
                      </button>
                    }
                  >
                    <span className="inline-flex items-center gap-1.5">
                      <ScrollText className="w-3.5 h-3.5 text-gray-400" />
                      Mail server log
                    </span>
                  </SectionTitle>
                  <div className="max-h-80 space-y-0.5 overflow-y-auto overflow-x-hidden bg-[var(--canvas)] p-4 font-mono text-[12px] dark:bg-[var(--canvas)]">
                    {logsLoading && (
                      <div className="space-y-1.5">
                        <div className="h-3 w-full animate-pulse rounded-md bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5" />
                        <div className="h-3 w-5/6 animate-pulse rounded-md bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5" />
                        <div className="h-3 w-4/6 animate-pulse rounded-md bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5" />
                      </div>
                    )}
                    {!logsLoading &&
                      logLines.map((line, i) => (
                        <p key={i} className="break-all text-gray-700 dark:text-gray-300">
                          {line}
                        </p>
                      ))}
                    {!logsLoading && logLines.length === 0 && (
                      <p className={MUTED}>No log lines returned</p>
                    )}
                  </div>
                </div>
              </>
            )}
          </div>
        </main>
      </div>

      {/* ===================== MODAL: ADD VIRTUAL DOMAIN ===================== */}
      {showAddDomainModal && (
        <AdminModal
          title="Add virtual domain"
          description="A 2048-bit DKIM key is generated for the new domain."
          onClose={() => setShowAddDomainModal(false)}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleCreateDomain();
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="new-domain">
                Domain name
              </label>
              <input
                id="new-domain"
                type="text"
                placeholder="acme-corp.com" autoCapitalize="none" autoCorrect="off" spellCheck={false} inputMode="url"
                value={newDomainName}
                onChange={(e) => { setNewDomainName(e.target.value); setDomainError(''); }}
                className={INPUT}
                autoFocus
                aria-invalid={domainError ? true : undefined}
                aria-describedby={domainError ? 'new-domain-error' : undefined}
              />
              {domainError && (
                <p id="new-domain-error" role="alert" className="mt-1.5 text-[12px] text-[var(--danger-text)]">
                  {domainError}
                </p>
              )}
            </div>

            <div className="w-full">
              <label className={LABEL} htmlFor="new-domain-ip">
                Outbound IP <span className={`font-normal ${MUTED}`}>— optional</span>
              </label>
              <select
                id="new-domain-ip"
                value={newDomainIp}
                onChange={(e) => setNewDomainIp(e.target.value)}
                className={INPUT}
              >
                <option value="">No assignment</option>
                {ipPools.map((p) => (
                  <option key={p.id} value={p.ip}>
                    {p.ip} ({p.type})
                  </option>
                ))}
              </select>
            </div>

            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button type="button" onClick={() => setShowAddDomainModal(false)} className={btn('outline')}>
                Cancel
              </button>
              <button type="submit" className={btn('primary')}>
                Add domain
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      {/* ===================== MODAL: CREATE MAILBOX ===================== */}
      {showAddMailboxModal && (
        <AdminModal
          title="Create mailbox"
          description="The account is created on the mail server immediately."
          onClose={() => setShowAddMailboxModal(false)}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleCreateMailbox();
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="new-mailbox-user">
                Username
              </label>
              <input
                id="new-mailbox-user"
                type="text"
                placeholder="john" autoCapitalize="none" autoCorrect="off" spellCheck={false}
                value={newMailboxUser}
                onChange={(e) => setNewMailboxUser(e.target.value)}
                className={INPUT}
                autoFocus
              />
            </div>

            <div className="w-full">
              <label className={LABEL} htmlFor="new-mailbox-domain">
                Domain
              </label>
              <select
                id="new-mailbox-domain"
                value={newMailboxDomain}
                onChange={(e) => setNewMailboxDomain(e.target.value)}
                className={INPUT}
              >
                {domains.map((d) => (
                  <option key={d.id} value={d.name}>
                    @{d.name}
                  </option>
                ))}
              </select>
            </div>

            <div className="w-full">
              <label className={LABEL} htmlFor="new-mailbox-pass">
                Password
              </label>
              <input
                id="new-mailbox-pass"
                type="password"
                autoComplete="new-password"
                value={newMailboxPass}
                onChange={(e) => setNewMailboxPass(e.target.value)}
                className={INPUT}
              />
            </div>

            <div className="w-full">
              <label className={LABEL} htmlFor="new-mailbox-quota">
                Storage quota (MB)
              </label>
              <input
                id="new-mailbox-quota"
                type="number"
                min={1}
                value={newMailboxQuota}
                onChange={(e) => setNewMailboxQuota(e.target.value)}
                className={`${INPUT} font-mono tabular-nums`}
              />
            </div>

            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button type="button" onClick={() => setShowAddMailboxModal(false)} className={btn('outline')}>
                Cancel
              </button>
              <button type="submit" className={btn('primary')}>
                Create mailbox
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      {/* ===================== MODAL: RESET PASSWORD ===================== */}
      {passwordTarget && (
        <AdminModal
          title="Set mailbox password"
          description={passwordTarget.email}
          onClose={() => {
            setPasswordTarget(null);
            setNewPassword('');
          }}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleResetPassword();
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="mailbox-new-password">
                New password <span className={`font-normal ${MUTED}`}>— min. 8 characters</span>
              </label>
              <input
                id="mailbox-new-password"
                type="password"
                autoComplete="new-password"
                value={newPassword}
                onChange={(e) => setNewPassword(e.target.value)}
                className={INPUT}
                autoFocus
              />
            </div>
            <p className={`text-[12px] ${MUTED}`}>
              The mailbox user signs in with this password from now on. Panel SSO into this mailbox
              keeps working after a reset.
            </p>
            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button
                type="button"
                onClick={() => {
                  setPasswordTarget(null);
                  setNewPassword('');
                }}
                className={btn('outline')}
              >
                Cancel
              </button>
              <button type="submit" className={btn('primary')}>
                Set password
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      {/* ===================== MODAL: QUOTA ===================== */}
      {quotaTarget && (
        <AdminModal
          title="Storage quota"
          description={quotaTarget.email}
          onClose={() => setQuotaTarget(null)}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleSaveQuota();
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="mailbox-quota">
                Quota (MB)
              </label>
              <input
                id="mailbox-quota"
                type="number"
                min={1}
                value={newQuota}
                onChange={(e) => setNewQuota(e.target.value)}
                className={`${INPUT} font-mono tabular-nums`}
                autoFocus
              />
            </div>
            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button type="button" onClick={() => setQuotaTarget(null)} className={btn('outline')}>
                Cancel
              </button>
              <button type="submit" className={btn('primary')}>
                Save quota
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      {/* ===================== MODAL: BIND OUTBOUND IP ===================== */}
      {showAddIpModal && (
        <AdminModal
          title="Bind outbound IP"
          description="Route outbound mail through a dedicated or shared address."
          onClose={() => setShowAddIpModal(false)}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleCreateIpPool();
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="new-ip-address">
                IP address
              </label>
              <input
                id="new-ip-address"
                type="text"
                placeholder="195.201.10.103"
                value={newIpAddress}
                onChange={(e) => setNewIpAddress(e.target.value)}
                className={INPUT}
                autoFocus
              />
            </div>
            <div className="w-full">
              <label className={LABEL} htmlFor="new-ip-rdns">
                rDNS hostname
              </label>
              <input
                id="new-ip-rdns"
                type="text"
                placeholder="mail3.hostaffin.com"
                value={newIpRdns}
                onChange={(e) => setNewIpRdns(e.target.value)}
                className={INPUT}
              />
            </div>
            <div className="w-full">
              <label className={LABEL} htmlFor="new-ip-type">
                Pool type
              </label>
              <select
                id="new-ip-type"
                value={newIpType}
                onChange={(e) => setNewIpType(e.target.value as 'shared' | 'dedicated')}
                className={INPUT}
              >
                <option value="shared">Shared</option>
                <option value="dedicated">Dedicated</option>
              </select>
            </div>
            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button type="button" onClick={() => setShowAddIpModal(false)} className={btn('outline')}>
                Cancel
              </button>
              <button type="submit" className={btn('primary')}>
                Bind IP
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      {/* ===================== MODAL: ASSIGN DEDICATED IP (F-014) ===================== */}
      {assignModal && (
        <AdminModal
          title="Assign dedicated IP"
          description={`All outbound mail for ${assignModal.domain} will route through the chosen IP.`}
          onClose={() => setShowAssignModal(null)}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleAssignIp(assignModal.domain, assignModal.ip);
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="assign-ip">
                Available IPs
              </label>
              <select
                id="assign-ip"
                value={assignModal.ip}
                onChange={(e) => setShowAssignModal({ ...assignModal, ip: e.target.value })}
                className={INPUT}
                autoFocus
              >
                <option value="">Select IP…</option>
                {ipDetailsPager.pageItems.map((i) => (
                  <option key={i.ip} value={i.ip}>
                    {i.ip} — {i.type}, {i.domains} domain(s){i.listedNow > 0 ? ' · LISTED' : ''}
                  </option>
                ))}
              </select>
            </div>
            <p className={`text-[12px] ${MUTED}`}>
              Unassigned or shared IPs are listed. Assigning updates SPF guidance in the
              deliverability panel; the DKIM record stays unchanged.
            </p>
            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button type="button" onClick={() => setShowAssignModal(null)} className={btn('outline')}>
                Cancel
              </button>
              <button type="submit" disabled={!assignModal.ip} className={btn('primary')}>
                Assign IP
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      {/* ===================== MODAL: rDNS (F-017) ===================== */}
      {rdnsEdit && (
        <AdminModal
          title="rDNS (PTR) record"
          description={rdnsEdit.ip}
          onClose={() => setRdnsEdit(null)}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleSaveRdns();
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="rdns-host">PTR hostname</label>
              <input
                id="rdns-host"
                type="text"
                placeholder={`mail.${rdnsEdit.ip.split('.').slice(-2).join('.')}`}
                value={rdnsValue}
                onChange={(e) => setRdnsValue(e.target.value)}
                className={INPUT}
                autoFocus
              />
            </div>
            <div className="rounded-xl bg-[var(--canvas)] px-3.5 py-3 text-[12px] dark:bg-[var(--surface)]/5">
              <p className={MUTED}>
                Stored PTR: <span className={`${CODE} text-[var(--text)] dark:text-[var(--text)]`}>{rdnsEdit.info.rdns || '—'}</span>
              </p>
              <p className={`mt-1 ${MUTED}`}>
                Forward-confirmed: {rdnsEdit.info.forwardConfirmed ? 'yes' : 'no'}
                {rdnsEdit.info.resolvedA && (
                  <> · A record: <span className={CODE}>{rdnsEdit.info.resolvedA}</span></>
                )}
              </p>
            </div>
            <p className={`text-xs ${MUTED}`}>
              Set the same PTR at your hosting provider first — no provider API is connected, so this
              panel records and validates it (PTR → A → IP) but cannot push it upstream.
            </p>
            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button type="button" onClick={() => setRdnsEdit(null)} className={btn('outline')}>
                Cancel
              </button>
              <button type="submit" className={btn('primary')}>
                Save & verify
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      {/* ===================== MODAL: DELIVERABILITY ===================== */}
      {selectedDnsDomain && (
        <AdminModal
          title="Deliverability"
          description={`DNS records and signing keys for ${selectedDnsDomain}`}
          onClose={() => setSelectedDnsDomain(null)}
          wide
        >
          <div className="space-y-3">
            {delivLoading && (
              <div className="space-y-1.5">
                <div className="h-3 w-full animate-pulse rounded-md bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5" />
                <div className="h-3 w-5/6 animate-pulse rounded-md bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5" />
                <div className="h-3 w-4/6 animate-pulse rounded-md bg-[var(--surface-muted)] dark:bg-[var(--surface)]/5" />
              </div>
            )}

            {!delivLoading && deliv && (
              <>
                <div className="overflow-hidden rounded-xl border border-[var(--border)] dark:border-[var(--border)]">
                  <div className="am-table-scroll"><table className={TABLE}>
                    <thead>
                      <tr>
                        <th className={TH}>Type</th>
                        <th className={TH}>Host</th>
                        <th className={TH}>Value</th>
                        <th className={TH}>Status</th>
                        <th className={TH} />
                      </tr>
                    </thead>
                    <tbody>
                      {delivPager.pageItems.map((chk, i) => (
                        <tr key={`${chk.type}-${chk.name}-${i}`} className={T.row}>
                          <td className={T.cell}>
                            <span className={`${BADGE_NEUTRAL} font-mono`}>{chk.type}</span>
                          </td>
                          <td className={`${TD} ${CODE} break-all ${T.cell}`}>{chk.name}</td>
                          <td className={`${TD} ${CODE} w-full break-all sm:w-auto`}>{chk.expected}</td>
                          <td className={T.cell}>
                            {chk.status === 'warn' ? (
                              <span className={BADGE_WARN}>Warning</span>
                            ) : chk.status === 'unknown' ? (
                              <span className={BADGE_NEUTRAL}>Unknown</span>
                            ) : chk.published ? (
                              <span className={BADGE_OK}>Published</span>
                            ) : (
                              <span className={BADGE_BAD}>Not published</span>
                            )}
                          </td>
                          <td className={T.cell}>
                            <button
                              onClick={() => {
                                void navigator.clipboard.writeText(chk.expected);
                                onNotify('Record value copied', 'info');
                              }}
                              className={btnIcon('ghost')}
                              aria-label="Copy record value"
                              title="Copy record value"
                            >
                              <Copy className="w-3.5 h-3.5" />
                            </button>
                          </td>
                        </tr>
                      ))}
                      {deliv.checks.length === 0 && (
                        <tr>
                          <td colSpan={5}>
                            <EmptyState icon={<Globe className="w-5 h-5" />} title="No DNS records returned" />
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table></div>
                  <TablePager pager={delivPager} label="Deliverability checks" />
                </div>

                <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)]">
                  <div className="border-b border-[var(--border)] px-4 py-3 text-[11px] font-semibold tracking-[0.06em] text-[var(--text-muted)] dark:border-[var(--border)] dark:text-[var(--text-muted)]">
                    DKIM signing keys
                  </div>
                  <div className="space-y-2 px-5 py-5">
                    {deliv.signatures.length === 0 ? (
                      <p className={`text-[12px] ${MUTED}`}>No signing keys found for this domain.</p>
                    ) : (
                      <ul className="flex flex-wrap gap-1.5">
                        {deliv.signatures.map((sig) => (
                          <li key={sig.id ?? sig.selector ?? ''} className="flex flex-wrap items-center gap-1.5">
                            <span className={`${BADGE_NEUTRAL} ${CODE}`}>selector: {sig.selector}</span>
                            <span className={`${BADGE_NEUTRAL} ${CODE}`}>algorithm: {sig.algorithm}</span>
                            {sig.stage && <span className={`${BADGE_NEUTRAL} ${CODE}`}>stage: {sig.stage}</span>}
                          </li>
                        ))}
                      </ul>
                    )}
                    <button onClick={() => void handleRotateDkim()} className={btn('outline')}>
                      Rotate DKIM key
                    </button>
                    <p className={`text-[11px] ${MUTED}`}>
                      Rotation adds a new signing key on the server. Publish the new selector record
                      above before retiring the old one.
                    </p>
                  </div>
                </div>

                <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)]">
                  <div className="border-b border-[var(--border)] px-4 py-3 text-[11px] font-semibold tracking-[0.06em] text-[var(--text-muted)] dark:border-[var(--border)] dark:text-[var(--text-muted)]">
                    Catch-all address
                  </div>
                  <div className="space-y-2 px-5 py-5">
                    <p className={`text-[11px] ${MUTED}`}>
                      Mail to addresses that do not exist on this domain is delivered to the catch-all
                      mailbox instead of bouncing.
                    </p>
                    <div className="flex flex-col gap-1.5 sm:flex-row">
                      <select
                        value={catchAllInput}
                        onChange={(e) => setCatchAllInput(e.target.value)}
                        aria-label="Catch-all mailbox"
                        className={`${INPUT} font-mono sm:flex-1`}
                      >
                        <option value="">None — bounce unknown addresses</option>
                        {mailboxes
                          .filter((mb) => mb.domain === selectedDnsDomain)
                          .map((mb) => (
                            <option key={mb.id} value={mb.email}>
                              {mb.email}
                            </option>
                          ))}
                      </select>
                      <button onClick={() => void handleSaveCatchAll()} className={btn('primary')}>
                        Save catch-all
                      </button>
                    </div>
                  </div>
                </div>
              </>
            )}

            <div className="flex items-center justify-end border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button onClick={() => setSelectedDnsDomain(null)} className={btn('outline')}>
                Close
              </button>
            </div>
          </div>
        </AdminModal>
      )}
      {/* ===================== MODAL: REGISTER NODE (F-011) ===================== */}
      {showAddNodeModal && (
        <AdminModal
          title="Register server node"
          description="Adds a node to the fleet. Remote health requires an agent — not configured in this build."
          onClose={() => setShowAddNodeModal(false)}
        >
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              void handleCreateNode();
            }}
          >
            <div className="w-full">
              <label className={LABEL} htmlFor="node-hostname">Hostname</label>
              <input
                id="node-hostname"
                type="text"
                placeholder="mta2.hostaffin.com"
                value={nodeHostname}
                onChange={(e) => setNodeHostname(e.target.value)}
                className={INPUT}
                autoFocus
              />
            </div>
            <div className="w-full">
              <label className={LABEL} htmlFor="node-ip">Primary IP</label>
              <input
                id="node-ip"
                type="text"
                placeholder="203.0.113.20"
                value={nodeIp}
                onChange={(e) => setNodeIp(e.target.value)}
                className={INPUT}
              />
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className={LABEL} htmlFor="node-location">Location tag</label>
                <input
                  id="node-location"
                  type="text"
                  placeholder="EU-West"
                  value={nodeLocation}
                  onChange={(e) => setNodeLocation(e.target.value)}
                  className={INPUT}
                />
              </div>
              <div>
                <label className={LABEL} htmlFor="node-role">Role</label>
                <select
                  id="node-role"
                  value={nodeRole}
                  onChange={(e) => setNodeRole(e.target.value)}
                  className={INPUT}
                >
                  <option value="all-in-one">All-in-one</option>
                  <option value="mta-outbound">MTA-outbound</option>
                  <option value="mta-inbound">MTA-inbound</option>
                  <option value="imap">IMAP</option>
                  <option value="dns">DNS</option>
                </select>
              </div>
            </div>
            <div className="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-4 dark:border-[var(--border)]">
              <button type="button" onClick={() => setShowAddNodeModal(false)} className={btn('outline')}>
                Cancel
              </button>
              <button type="submit" className={btn('primary')}>
                Register node
              </button>
            </div>
          </form>
        </AdminModal>
      )}

      <ConfirmDialog
        open={confirmRequest !== null}
        message={confirmRequest?.message ?? ''}
        description={confirmRequest?.description}
        actionText={confirmRequest?.actionText ?? 'Delete'}
        busy={confirmBusy}
        onConfirm={async () => {
          const req = confirmRequest;
          if (!req || confirmBusy) return;
          setConfirmBusy(true);
          try {
            await req.run();
            setConfirmRequest(null);
          } catch (e) {
            fail(e);
          } finally {
            setConfirmBusy(false);
          }
        }}
        onCancel={() => setConfirmRequest(null)}
      />
    </div>
  );
};
