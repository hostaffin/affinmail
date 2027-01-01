import React, { useEffect, useMemo, useState } from 'react';

export function paginate<T>(items: T[], page: number, pageSize: number) {
  const total = items.length;
  const totalPages = Math.max(1, Math.ceil(total / pageSize));
  const safePage = Math.min(Math.max(1, page), totalPages);
  const start = total === 0 ? 0 : (safePage - 1) * pageSize + 1;
  const end = Math.min(total, safePage * pageSize);
  return { pageItems: items.slice((safePage - 1) * pageSize, safePage * pageSize), total, totalPages, page: safePage, start, end };
}

export function usePagination<T>(items: T[], resetKey = '') {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(25);
  useEffect(() => { setPage(1); }, [resetKey, pageSize]);
  const result = useMemo(() => paginate(items, page, pageSize), [items, page, pageSize]);
  useEffect(() => { if (page !== result.page) setPage(result.page); }, [page, result.page]);
  return { ...result, pageSize, setPage, setPageSize };
}

export type Pager = ReturnType<typeof usePagination<unknown>>;

const btn = 'inline-flex h-9 min-w-9 items-center justify-center rounded-lg border border-[var(--border)] px-2.5 text-[13px] font-medium text-[var(--text-secondary)] transition-colors hover:bg-[var(--surface-muted)] hover:text-[var(--text)] disabled:cursor-not-allowed disabled:opacity-40';

export const TablePager: React.FC<{ pager: Pager; label: string }> = ({ pager, label }) => {
  if (pager.total <= 10) return null;
  return (
    <nav aria-label={`${label} pagination`} className="flex flex-wrap items-center gap-x-3 gap-y-2 border-t border-[var(--border)] px-4 py-3 text-[13px] text-[var(--text-secondary)]">
      <span aria-live="polite" className="tabular-nums">{pager.start}–{pager.end} of {pager.total}</span>
      <label className="ml-auto flex items-center gap-2">
        <span>Rows</span>
        <select aria-label={`${label} rows per page`} value={pager.pageSize} onChange={(e) => pager.setPageSize(Number(e.target.value))} className="h-9 rounded-lg border border-[var(--border)] bg-[var(--surface)] px-2 text-[13px] text-[var(--text)]">
          {[10, 25, 50, 100].map((n) => <option key={n} value={n}>{n}</option>)}
        </select>
      </label>
      <button type="button" className={btn} disabled={pager.page <= 1} onClick={() => pager.setPage(pager.page - 1)} aria-label={`Previous ${label} page`}>Previous</button>
      <span className="tabular-nums" aria-current="page">Page {pager.page} of {pager.totalPages}</span>
      <button type="button" className={btn} disabled={pager.page >= pager.totalPages} onClick={() => pager.setPage(pager.page + 1)} aria-label={`Next ${label} page`}>Next</button>
    </nav>
  );
};
