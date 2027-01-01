import React from 'react';
import { AlertCircle, CheckCircle, Info, X } from 'lucide-react';

export interface ToastMessage {
  id: string;
  type: 'error' | 'success' | 'info';
  message: string;
}

interface ToastAlertProps {
  toasts: ToastMessage[];
  onDismiss: (id: string) => void;
}

export const ToastAlert: React.FC<ToastAlertProps> = ({ toasts, onDismiss }) => {
  return (
    <div
      role="status"
      aria-live="polite"
      className="fixed z-[120] bottom-0 inset-x-0 flex flex-col items-end gap-2 p-3 sm:p-4 pb-[max(0.75rem,env(safe-area-inset-bottom))] pointer-events-none"
    >
      {toasts.map((toast) => (
        <div
          key={toast.id}
          role={toast.type === 'error' ? 'alert' : undefined}
          className="w-full max-w-md bg-[var(--text)] dark:bg-[var(--surface)] text-white dark:text-[var(--text)] border border-white/10 dark:border-[var(--border-strong)] shadow-[0_8px_24px_rgba(9,9,11,0.16)] text-[13px] py-2.5 px-3.5 rounded-lg flex items-center justify-between gap-3 pointer-events-auto am-toast-in"
        >
          <div className="flex items-center gap-2 min-w-0">
            {toast.type === 'error' && <AlertCircle aria-hidden="true" className="w-4 h-4 stroke-[1.5] text-red-400 dark:text-[var(--danger)] shrink-0" />}
            {toast.type === 'success' && <CheckCircle aria-hidden="true" className="w-4 h-4 stroke-[1.5] text-green-400 dark:text-[var(--success)] shrink-0" />}
            {toast.type === 'info' && <Info aria-hidden="true" className="w-4 h-4 stroke-[1.5] opacity-70 shrink-0" />}
            <span className="font-normal text-[13px] leading-snug break-words min-w-0">{toast.message}</span>
          </div>
          <button
            onClick={() => onDismiss(toast.id)}
            className="opacity-50 hover:opacity-100 h-10 w-10 min-h-10 flex items-center justify-center rounded transition-opacity shrink-0"
            aria-label="Dismiss notification"
          >
            <X aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
        </div>
      ))}
    </div>
  );
};
