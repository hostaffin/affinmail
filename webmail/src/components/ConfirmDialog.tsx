import React, { useEffect, useRef } from 'react';

interface ConfirmDialogProps {
  open: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  message: string;
  description?: string;
  actionText?: string;
  cancelText?: string;
  variant?: 'danger' | 'primary';
  busy?: boolean;
}

const ConfirmDialog: React.FC<ConfirmDialogProps> = ({
  open,
  onConfirm,
  onCancel,
  message,
  description,
  actionText = 'Delete',
  cancelText = 'Cancel',
  variant,
  busy = false,
}) => {
  const dialogRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef(onCancel);
  const danger = variant ? variant === 'danger' : /delete|remove|revoke|restart|suspend|discard|clear|disable/i.test(actionText);
  const busyRef = useRef(busy);
  busyRef.current = busy;
  cancelRef.current = onCancel;

  useEffect(() => {
    if (!open) return;
    const opener = document.activeElement as HTMLElement | null;
    const focusables = () =>
      Array.from(
        dialogRef.current?.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
        ) ?? []
      );
    focusables()[0]?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        if (!busyRef.current) cancelRef.current();
        return;
      }
      if (e.key === 'Tab') {
        const items = focusables();
        if (items.length === 0) return;
        const first = items[0];
        const last = items[items.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      if (opener && document.contains(opener)) opener.focus();
    };
  }, [open]);

  if (!open) return null;

  return (
    <div
      className="am-fade fixed z-[100] inset-0 flex items-center justify-center bg-black/40 p-4"
    >
      <div
        ref={dialogRef}
        className="fixed z-[101] left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 bg-[var(--surface)] dark:bg-[var(--surface)] border border-[var(--border)] dark:border-white/10 rounded-xl p-6 shadow-lg w-full max-w-md am-pop"
        role="dialog"
        aria-modal="true"
        aria-labelledby="confirm-title"
        aria-describedby={description ? 'confirm-desc' : undefined}
      >
        <h3 id="confirm-title" className="text-[15px] font-semibold leading-5 text-[var(--text)]">
          {message}
        </h3>
        {description && (
          <p id="confirm-desc" className="mt-2 text-[13px] leading-5 text-[var(--text-secondary)]">
            {description}
          </p>
        )}
        <div className="mt-5 flex gap-2 justify-end">
          <button
            onClick={onCancel}
            disabled={busy}
            className="btn btn-ghost h-10 px-4 rounded-lg border border-[var(--border)] dark:border-white/10 text-[13px] font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--surface-muted)] dark:hover:bg-[var(--surface)]/5 transition-colors"
          >
            {cancelText}
          </button>
          <button
            onClick={onConfirm}
            className={`btn h-10 px-4 rounded-lg text-[13px] font-medium transition-colors disabled:opacity-50 ${danger ? 'bg-[var(--danger)] hover:opacity-90 text-white' : 'btn-primary bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)]'}`}
            disabled={busy}
            aria-busy={busy}
          >
            {busy ? 'Working…' : actionText}
          </button>
        </div>
      </div>
    </div>
  );
};

export { ConfirmDialog };

export type { ConfirmDialogProps };