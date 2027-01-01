import React, { useEffect, useRef } from 'react';

interface ConfirmDialogProps {
  open: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  message: string;
  actionText?: string;
  cancelText?: string;
}

const ConfirmDialog: React.FC<ConfirmDialogProps> = ({
  open,
  onConfirm,
  onCancel,
  message,
  actionText = 'Delete',
  cancelText = 'Cancel',
}) => {
  const dialogRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef(onCancel);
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
        cancelRef.current();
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
      >
        <h3 id="confirm-title" className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] mb-4">
          {message}
        </h3>
        <div className="flex gap-3 justify-end">
          <button
            onClick={onCancel}
            className="btn btn-ghost h-9 px-3.5 rounded-lg border border-[var(--border)] dark:border-white/10 text-[13px] font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--surface-muted)] dark:hover:bg-[var(--surface)]/5 transition-colors"
          >
            {cancelText}
          </button>
          <button
            onClick={onConfirm}
            className="btn btn-primary h-9 px-3.5 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium shadow-[0_1px_2px_rgba(16,24,40,0.08)] transition-colors disabled:opacity-40"
            disabled={false}
          >
            {actionText}
          </button>
        </div>
      </div>
    </div>
  );
};

export { ConfirmDialog };

export type { ConfirmDialogProps };