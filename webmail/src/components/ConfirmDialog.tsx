import React, { useState, useRef, useCallback } from 'react';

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
  if (!open) return null;

  return (
    <div
      className="fixed z-[100] inset-0 flex items-center justify-center pointer-events-none"
    >
      <div
        className="fixed z-[101] left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 bg-white dark:bg-[#111827] border border-[#E4E7EC] dark:border-white/10 rounded-2xl p-6 shadow-lg max-w-sm w-full max-w-md transform transition-all duration-200 pointer-events-auto"
        role="dialog"
        aria-modal="true"
        aria-labelledby="confirm-title"
      >
        <h3 id="confirm-title" className="text-sm font-medium text-[#101828] dark:text-[#E6EAF2] mb-4">
          {message}
        </h3>
        <div className="flex gap-3 justify-end">
          <button
            onClick={onCancel}
            className="btn btn-ghost h-9 px-3.5 rounded-lg border border-[#E4E7EC] dark:border-white/10 text-[13px] font-medium text-[#344054] dark:text-[#C4C7C5] hover:bg-[#F9FAFB] dark:hover:bg-white/5 transition-colors"
          >
            {cancelText}
          </button>
          <button
            onClick={onConfirm}
            className="btn btn-primary h-9 px-3.5 rounded-lg bg-[#0B57D0] hover:bg-[#0a4cb8] text-white text-[13px] font-medium shadow-[0_1px_2px_rgba(16,24,40,0.08)] transition-colors disabled:opacity-40"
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