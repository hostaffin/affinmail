import React from 'react';
import { Check, Minus } from 'lucide-react';

interface GmailCheckboxProps {
  checked: boolean;
  indeterminate?: boolean;
  onChange: () => void;
  title?: string;
  ariaLabel?: string;
}

export const GmailCheckbox: React.FC<GmailCheckboxProps> = ({
  checked,
  indeterminate = false,
  onChange,
  title,
  ariaLabel,
}) => {
  return (
    <div
      role="checkbox"
      tabIndex={0}
      aria-checked={indeterminate ? 'mixed' : checked}
      aria-label={ariaLabel}
      title={title}
      onKeyDown={(e) => {
        if (e.key === ' ' || e.key === 'Enter') {
          e.preventDefault();
          e.stopPropagation();
          onChange();
        }
      }}
      onClick={(e) => {
        e.stopPropagation();
        onChange();
      }}
      className={`w-4 h-4 rounded-[4px] border transition-colors flex items-center justify-center cursor-pointer select-none shrink-0 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-gmail-blue ${
        checked || indeterminate
          ? 'bg-[var(--primary)] border-[var(--accent)] dark:bg-[var(--accent)] dark:border-[var(--accent)] text-[var(--primary-text)] dark:text-[var(--primary-text)]'
          : 'border-[var(--text-muted)] bg-transparent hover:border-[var(--text)] dark:hover:border-[var(--text)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5'
      }`}
    >
      {checked && <Check aria-hidden="true" className="w-3 h-3 stroke-[2]" />}
      {indeterminate && !checked && <Minus aria-hidden="true" className="w-3 h-3 stroke-[2]" />}
    </div>
  );
};
