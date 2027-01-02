// One byte formatter for every panel, so the same storage number reads
// the same way in webmail, Server Admin and Workspace Admin.
// Binary units (1024-based), one decimal above bytes.

export function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes < 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.min(
    Math.floor(Math.log(bytes) / Math.log(1024)),
    units.length - 1
  );
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

/** Megabytes (quota fields) through the same formatter. */
export function formatMb(mb: number | null | undefined): string {
  if (mb === null || mb === undefined) return '—';
  return formatBytes(mb * 1024 * 1024);
}
