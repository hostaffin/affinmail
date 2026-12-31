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
 * Split-screen sign-in shell (UISpell minimal-auth-split pattern, adapted):
 * form pane left, dark brand-storytelling pane right; brand pane hides <1024px.
 * Sharp and plain: no gradients, no large shadows, system sans.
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
  <div className="auth-split adm-root grid min-h-dvh w-full grid-cols-1 bg-white font-[system-ui,-apple-system,'Segoe_UI',Roboto,sans-serif] text-[#09090B] dark:bg-[#09090B] dark:text-[#FAFAFA] lg:grid-cols-2">
    {/* ------------------------------------------------ form pane */}
    <section className="relative flex min-h-dvh flex-col px-6 py-6 sm:px-10 lg:px-14">
      <header className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 items-center gap-2.5">
          <AffinMailLogo variant="icon" size="md" />
          <div className="min-w-0 leading-tight">
            <p className="text-[15px] font-semibold tracking-[-0.01em]">AffinMail</p>
            <p className="text-[11.5px] font-medium text-[#71717A] dark:text-[#A1A1AA]">{panelLabel}</p>
          </div>
        </div>
        {topRight}
      </header>

      <div className="flex flex-1 items-center justify-center py-10">
        <div className="w-full max-w-[360px]">{children}</div>
      </div>

      <footer className="flex flex-wrap items-center gap-x-5 gap-y-1 text-[12px] text-[#71717A] dark:text-[#A1A1AA]">
        <span>© 2026 AffinMail</span>
        <a href="#" className="auth-link rounded-sm transition-[color,box-shadow] duration-150 hover:text-[#09090B] dark:hover:text-white">Privacy</a>
        <a href="#" className="auth-link rounded-sm transition-[color,box-shadow] duration-150 hover:text-[#09090B] dark:hover:text-white">Terms</a>
        <a href="#" className="auth-link rounded-sm transition-[color,box-shadow] duration-150 hover:text-[#09090B] dark:hover:text-white">Help</a>
      </footer>
    </section>

    {/* ------------------------------------------------ brand pane */}
    <aside
      aria-hidden="true"
      className="relative hidden overflow-hidden bg-[#09090B] text-white lg:flex lg:flex-col lg:justify-between lg:px-14 lg:py-12 dark:border-l dark:border-white/[0.12]"
      style={{
        backgroundImage:
          'linear-gradient(rgba(255,255,255,0.05) 1px, transparent 1px), linear-gradient(90deg, rgba(255,255,255,0.05) 1px, transparent 1px)',
        backgroundSize: '72px 72px',
      }}
    >
      {/* concentric rings, right side */}
      <div className="pointer-events-none absolute -right-40 top-1/2 -translate-y-1/2">
        <div className="grid h-[560px] w-[560px] place-items-center rounded-full border border-white/[0.08]">
          <div className="grid h-[400px] w-[400px] place-items-center rounded-full border border-white/[0.1]">
            <div className="h-[240px] w-[240px] rounded-full border border-white/[0.12]" />
          </div>
        </div>
      </div>

      <div className="relative flex items-center gap-3">
        <span className="inline-flex items-center gap-2 rounded-full border border-white/[0.14] px-3.5 py-1.5 text-[12px] font-medium text-white/85">
          <span className="h-1.5 w-1.5 rounded-full bg-[#10B981]" />
          {pill}
        </span>
        <span className="inline-flex items-center rounded-full border border-white/[0.14] px-3.5 py-1.5 text-[12px] font-medium text-white/60">
          {badge}
        </span>
      </div>

      <figure className="relative max-w-[480px]">
        <blockquote className="text-[26px] font-normal leading-[1.35] tracking-[-0.01em] text-white">
          “{quote}”
        </blockquote>
        <figcaption className="mt-6 flex items-center gap-3">
          <span className="grid h-9 w-9 shrink-0 place-items-center rounded-full border border-white/[0.16] bg-white/[0.06] text-[12px] font-semibold text-white/85">
            {avatarInitials}
          </span>
          <span className="leading-tight">
            <span className="block text-[13.5px] font-medium text-white">{attributionName}</span>
            <span className="block text-[12.5px] text-white/55">{attributionRole}</span>
          </span>
        </figcaption>
      </figure>

      <div className="relative max-w-[480px] rounded-xl border border-white/[0.12] bg-white/[0.03] p-5">
        <div className="flex items-end justify-between gap-6">
          <div className="min-w-0">
            <p className="text-[20px] font-semibold leading-tight tracking-[-0.01em]">{highlightTitle}</p>
            <p className="mt-1 text-[13px] leading-relaxed text-white/55">{highlightText}</p>
          </div>
          <svg viewBox="0 0 120 44" className="h-11 w-[120px] shrink-0" fill="none" aria-hidden="true">
            <polyline
              points="0,36 18,30 36,33 54,22 72,25 90,14 108,16 120,6"
              stroke="#10B981"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
            <circle cx="120" cy="6" r="3" fill="#10B981" />
          </svg>
        </div>
      </div>
    </aside>
  </div>
);

/** Shared form primitives so webmail + admin stay pixel-identical. */
export const authLabelClass =
  'mb-1.5 block text-[11.5px] font-medium text-[#3F3F46] dark:text-[#D4D4D8]';

export const authFieldClass =
  'auth-field flex h-10 items-center gap-2 rounded-lg border border-[#E4E4E7] bg-white px-3 transition-[border-color,box-shadow] duration-150 dark:border-white/[0.12] dark:bg-white/[0.03]';

export const authInputClass =
  'auth-input min-w-0 flex-1 appearance-none border-0 bg-transparent text-[14px] text-[#09090B] shadow-none outline-none ring-0 placeholder:text-[#A1A1AA] focus:border-0 focus:shadow-none focus:outline-none focus:ring-0 dark:text-[#FAFAFA] dark:placeholder:text-[#71717A]';

export const authButtonClass =
  'auth-primary flex h-10 w-full items-center justify-center gap-2 rounded-lg bg-[#18181B] text-[14px] font-medium text-white transition-[background-color,box-shadow] duration-150 hover:bg-[#27272A] disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-none focus-visible:ring-0 dark:bg-[#FAFAFA] dark:text-[#09090B] dark:hover:bg-white';

export const authErrorClass =
  'flex items-start gap-2 rounded-lg border border-[#FECACA] bg-[#FEF2F2] px-3 py-2.5 text-[13px] leading-relaxed text-[#B91C1C] dark:border-[#7F1D1D] dark:bg-[#450A0A]/40 dark:text-[#FCA5A5]';
