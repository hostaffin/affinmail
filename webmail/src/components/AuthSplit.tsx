import React from 'react';
import { AffinMailLogo } from './AffinMailLogo';

interface AuthSplitProps {
  panelLabel: string;
  pill: string;
  badge: string;
  quote: string;
  attributionName: string;
  attributionRole: string;
  avatarInitials: string;
  highlightTitle: string;
  highlightText: string;
  topRight?: React.ReactNode;
  children: React.ReactNode;
}

/**
 * Split-screen sign-in shell per docs/DESIGN.md section 4: form pane left,
 * dark brand pane left, form right, brand pane hides below 1024px. All colour comes
 * from the design tokens in index.css; no hardcoded hex in components.
 */
export const AuthSplit: React.FC<AuthSplitProps> = ({
  panelLabel,
  pill,
  badge,
  quote,
  attributionName,
  attributionRole,
  avatarInitials,
  highlightTitle,
  highlightText,
  topRight,
  children,
}) => (
  <div className="auth-split grid min-h-dvh w-full grid-cols-1 bg-[var(--surface)] text-[var(--text)] lg:grid-cols-2">
    {/* ------------------------------------------------ form pane */}
    <section className="relative flex min-h-dvh flex-col px-6 py-6 sm:px-10 lg:order-2 lg:px-12">
      <header className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 items-center gap-3">
          <AffinMailLogo variant="icon" size="md" />
          <div className="min-w-0 leading-tight">
            <p className="text-[14px] font-semibold leading-[1.3] tracking-[-0.01em]">AffinMail</p>
            <p className="text-[11.5px] font-medium leading-[1.4] text-[var(--text-muted)]">{panelLabel}</p>
          </div>
        </div>
        {topRight}
      </header>

      <div className="flex flex-1 items-center justify-center py-10">
        <div className="w-full max-w-[360px]">{children}</div>
      </div>

      <footer className="flex flex-wrap items-center gap-x-6 gap-y-2 text-[12px] leading-[1.45] text-[var(--text-muted)]">
        <span>© 2026 AffinMail</span>
        <a href="#" className="auth-link rounded-[8px] px-1 py-2 transition-[color,box-shadow] duration-150 hover:text-[var(--text)]">Privacy</a>
        <a href="#" className="auth-link rounded-[8px] px-1 py-2 transition-[color,box-shadow] duration-150 hover:text-[var(--text)]">Terms</a>
        <a href="#" className="auth-link rounded-[8px] px-1 py-2 transition-[color,box-shadow] duration-150 hover:text-[var(--text)]">Help</a>
      </footer>
    </section>

    {/* ------------------------------------------------ brand pane */}
    <aside
      aria-hidden="true"
      className="auth-brand-pane relative hidden overflow-hidden text-white lg:order-1 lg:flex lg:flex-col lg:justify-between lg:px-12 lg:py-12"
    >
      <div className="pointer-events-none absolute -right-40 top-1/2 -translate-y-1/2">
        <div className="grid h-[560px] w-[560px] place-items-center rounded-full border border-[var(--brand-ring-1)]">
          <div className="grid h-[400px] w-[400px] place-items-center rounded-full border border-[var(--brand-ring-2)]">
            <div className="h-[240px] w-[240px] rounded-full border border-[var(--brand-ring-3)]" />
          </div>
        </div>
      </div>

      <div className="relative flex flex-wrap items-center gap-3">
        <span className="inline-flex items-center gap-2 rounded-full border border-[var(--brand-pane-border)] px-3 py-2 text-[12px] font-medium leading-none text-[var(--brand-text)]">
          <span className="h-1.5 w-1.5 rounded-full bg-[var(--success)]" />
          {pill}
        </span>
        <span className="inline-flex items-center rounded-full border border-[var(--brand-pane-border)] px-3 py-2 text-[12px] font-medium leading-none text-[var(--brand-text-dim)]">
          {badge}
        </span>
      </div>

      <figure className="relative max-w-[480px]">
        <blockquote className="text-[26px] font-normal leading-[1.35] text-white">
          “{quote}”
        </blockquote>
        <figcaption className="mt-6 flex items-center gap-3">
          <span className="grid h-9 w-9 shrink-0 place-items-center rounded-full border border-[var(--brand-pane-border)] bg-[var(--brand-surface)] text-[12px] font-semibold text-[var(--brand-text)]">
            {avatarInitials}
          </span>
          <span className="leading-tight">
            <span className="block text-[14px] font-medium leading-[1.4] text-white">{attributionName}</span>
            <span className="block text-[13px] leading-[1.5] text-[var(--brand-text-dim)]">{attributionRole}</span>
          </span>
        </figcaption>
      </figure>

      <div className="relative max-w-[480px] rounded-[12px] border border-[var(--brand-pane-border)] bg-[var(--brand-surface)] p-6">
        <div className="flex items-end justify-between gap-6">
          <div className="min-w-0">
            <p className="text-[20px] font-semibold leading-[1.3] tracking-[-0.01em]">{highlightTitle}</p>
            <p className="mt-1 text-[13px] leading-[1.5] text-[var(--brand-text-dim)]">{highlightText}</p>
          </div>
          <svg viewBox="0 0 120 44" className="h-11 w-[120px] shrink-0" fill="none" aria-hidden="true">
            <polyline
              points="0,36 18,30 36,33 54,22 72,25 90,14 108,16 120,6"
              stroke="var(--success)"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
            <circle cx="120" cy="6" r="3" fill="var(--success)" />
          </svg>
        </div>
      </div>
    </aside>
  </div>
);

/** Shared form primitives so webmail + admin stay pixel-identical (DESIGN.md section 5). */
export const authLabelClass =
  'mb-1.5 block cursor-pointer text-[11.5px] font-medium leading-[1.4] text-[var(--text)]';

export const authFieldClass =
  'auth-field flex h-10 items-center gap-2 rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-3 transition-[border-color,box-shadow] duration-150';

export const authInputClass =
  'auth-input min-w-0 flex-1 appearance-none border-0 bg-transparent text-[14px] leading-[1.55] text-[var(--text)] shadow-none outline-none ring-0 placeholder:text-[var(--text-muted)] focus:border-0 focus:shadow-none focus:outline-none focus:ring-0';

export const authButtonClass =
  'auth-primary flex h-10 w-full items-center justify-center gap-2 rounded-[8px] bg-[var(--primary)] px-4 text-[14px] font-medium text-[var(--primary-text)] transition-[background-color,box-shadow] duration-150 hover:bg-[var(--primary-hover)] active:bg-[var(--primary-hover)] disabled:pointer-events-none disabled:opacity-50 focus-visible:outline-none focus-visible:ring-0';

export const authIconButtonClass =
  'auth-icon-button inline-flex h-10 w-10 shrink-0 items-center justify-center rounded-[8px] text-[var(--text-muted)] transition-[background-color,color,box-shadow] duration-150 hover:bg-[var(--surface-muted)] hover:text-[var(--text)] focus-visible:outline-none focus-visible:ring-0';

export const authErrorClass =
  'flex items-start gap-2 rounded-[12px] border border-[var(--danger-border)] bg-[var(--danger-soft)] px-4 py-3 text-[13px] leading-[1.5] text-[var(--danger-text)]';

export const authHeadingClass =
  'text-[26px] font-semibold leading-[1.2] tracking-[-0.02em] text-[var(--text)]';

export const authLeadClass =
  'mt-1.5 text-[13px] leading-[1.5] text-[var(--text-secondary)]';

export const authNoteClass =
  'mt-6 text-[13px] leading-[1.5] text-[var(--text-secondary)]';
