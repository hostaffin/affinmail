import React, { useEffect, useRef, useState } from 'react';
import {
  Search,
  Sun,
  Moon,
  Menu,
  SlidersHorizontal,
  HelpCircle,
  Settings,
  Grid,
  X,
  Server,
  ExternalLink,
  Key,
  CheckCircle,
  Mail,
  CalendarDays,
  BookUser,
  Globe,
} from 'lucide-react';
import { PlanQuota, UserProfile } from '../types';
import { AffinMailLogo } from './AffinMailLogo';
import type { Branding } from '../lib/branding';

interface HeaderBarProps {
  theme: 'light' | 'dark';
  onToggleTheme: () => void;
  searchQuery: string;
  onSearchChange: (q: string) => void;
  /** Advanced search fields; search runs server-side on submit. */
  searchFrom?: string;
  searchTo?: string;
  searchSubject?: string;
  searchAfter?: string;
  searchBefore?: string;
  onSearchFromChange?: (q: string) => void;
  onSearchToChange?: (q: string) => void;
  onSearchSubjectChange?: (q: string) => void;
  onSearchAfterChange?: (q: string) => void;
  onSearchBeforeChange?: (q: string) => void;
  onRunAdvancedSearch?: () => void;
  onSearchSubmit?: () => void;
  searchInputRef: React.RefObject<HTMLInputElement | null>;
  user: UserProfile;
  branding?: Branding;
  quota: PlanQuota | null;
  onSwitchToAdmin?: () => void;
  onToggleSidebar?: () => void;
  onLogout?: () => void;
  onOpenSettings?: () => void;
  onOpenCalendar?: () => void;
  onOpenContacts?: () => void;
  onOpenPanel?: () => void;
}

export const HeaderBar: React.FC<HeaderBarProps> = ({
  theme,
  onToggleTheme,
  searchQuery,
  onSearchChange,
  searchFrom = '',
  searchTo = '',
  searchSubject = '',
  searchAfter = '',
  searchBefore = '',
  onSearchFromChange,
  onSearchToChange,
  onSearchSubjectChange,
  onSearchAfterChange,
  onSearchBeforeChange,
  onRunAdvancedSearch,
  onSearchSubmit,
  searchInputRef,
  user,
  branding,
  quota,
  onSwitchToAdmin,
  onToggleSidebar,
  onLogout,
  onOpenSettings,
  onOpenCalendar,
  onOpenContacts,
  onOpenPanel,
}) => {
  const [showAppsMenu, setShowAppsMenu] = useState(false);
  const [mobileSearch, setMobileSearch] = useState(false);
  const [showAccountMenu, setShowAccountMenu] = useState(false);
  const [showSearchFilter, setShowSearchFilter] = useState(false);
  const [showHelpMenu, setShowHelpMenu] = useState(false);

  const accountMenuRef = useRef<HTMLDivElement>(null);
  const appsMenuRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLDivElement>(null);
  const helpMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (accountMenuRef.current && !accountMenuRef.current.contains(e.target as Node)) {
        setShowAccountMenu(false);
      }
      if (appsMenuRef.current && !appsMenuRef.current.contains(e.target as Node)) {
        setShowAppsMenu(false);
      }
      if (searchRef.current && !searchRef.current.contains(e.target as Node)) {
        setShowSearchFilter(false);
      }
      if (helpMenuRef.current && !helpMenuRef.current.contains(e.target as Node)) {
        setShowHelpMenu(false);
      }
    };
    const handleEscape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setShowAccountMenu(false);
        setShowAppsMenu(false);
        setShowSearchFilter(false);
        setShowHelpMenu(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    document.addEventListener('keydown', handleEscape);
    return () => {
      document.removeEventListener('mousedown', handleClickOutside);
      document.removeEventListener('keydown', handleEscape);
    };
  }, []);

  return (
    <header className="min-h-16 px-2 sm:px-4 pb-1 pt-[env(safe-area-inset-top)] bg-gmail-canvas dark:bg-gmail-dark-canvas flex items-center justify-between gap-1 sm:gap-4 select-none shrink-0 relative z-30">
      {/* 1. Brand & menu toggle */}
      <div className={`flex items-center gap-1 sm:gap-2 shrink-0 min-w-0 ${mobileSearch ? "max-sm:hidden" : ""}`}>
        <button
          onClick={onToggleSidebar}
          className="btn btn-ghost btn-circle btn-sm h-10 w-10 min-h-10 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10"
          title="Main menu"
          aria-label="Main menu"
        >
          <Menu aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
        </button>

        <div
          className="flex items-center cursor-pointer"
          onClick={() => window.location.reload()}
          role="button"
          tabIndex={0}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault()
              window.location.reload()
            }
          }}
          title={`${branding?.effective_name ?? 'AffinMail'} home`}
          aria-label={`${branding?.effective_name ?? 'AffinMail'} home`}
        >
          {branding?.logo || branding?.brand_name ? (
            <span className="flex items-center gap-2.5 min-w-0">
              {branding.logo ? (
                <img src={branding.logo} alt="" className="h-[34px] max-w-[160px] object-contain shrink-0" />
              ) : (
                <AffinMailLogo variant="icon" size="md" />
              )}
              <span className="hidden sm:block text-xl font-medium leading-none truncate text-[var(--text)] dark:text-[var(--text)]">
                {branding.effective_name}
              </span>
            </span>
          ) : (
            <>
              {/* Mark alone on phones: the wordmark would push the account button off a 320px header */}
              <AffinMailLogo variant="icon" size="md" className="sm:hidden" />
              <AffinMailLogo variant="full" size="md" className="hidden sm:flex" />
            </>
          )}
        </div>
      </div>

      {/* 2. Search */}
      <div ref={searchRef} className={`flex-1 max-w-[720px] relative min-w-0 ${mobileSearch ? "" : "max-sm:hidden"}`}>
        <div
          className={`flex items-center h-12 px-3 rounded-lg border transition-colors duration-150 ${
            searchQuery.trim()
              ? 'bg-[var(--surface)] dark:bg-gmail-dark-surface border-gmail-border dark:border-gmail-dark-border'
              : 'bg-gmail-search dark:bg-gmail-dark-search border-transparent hover:bg-gmail-search-hover dark:hover:bg-gmail-dark-search-hover focus-within:bg-[var(--surface)] dark:focus-within:bg-gmail-dark-surface focus-within:border-gmail-border dark:focus-within:border-gmail-dark-border'
          }`}
        >
          <button
            onClick={() => { if (searchQuery.trim()) onSearchSubmit?.(); else searchInputRef.current?.focus(); }}
            className="h-10 w-10 min-h-10 sm:h-8 sm:w-8 sm:min-h-8 flex items-center justify-center shrink-0 rounded-md text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10"
            title="Search"
            aria-label="Search"
          >
            <Search aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
          </button>

          <input
            ref={searchInputRef}
            type="text"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); onSearchSubmit?.(); } }}
            placeholder="Search mail"
            aria-label="Search mail"
            className="w-full mx-2 bg-transparent border-none outline-none text-[var(--text)] dark:text-[var(--text)] placeholder-[var(--text-secondary)] dark:placeholder-[var(--text-muted)] text-sm"
          />

          {(searchQuery || mobileSearch) && (
            <button
              onClick={() => { if (searchQuery) onSearchChange(''); else setMobileSearch(false); }}
              className="h-10 w-10 min-h-10 sm:h-8 sm:w-8 sm:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 rounded-md shrink-0"
              title="Clear search" aria-label="Clear search"
            >
              <X aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>
          )}

          <button
            onClick={() => setShowSearchFilter(!showSearchFilter)}
            className={`h-10 w-10 min-h-10 sm:h-8 sm:w-8 sm:min-h-8 flex items-center justify-center rounded-md shrink-0 transition-colors ${
              showSearchFilter
                ? 'bg-black/10 dark:bg-[var(--surface)]/10 text-gmail-blue dark:text-gmail-dark-blue-text'
                : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10'
            }`}
            title="Search options" aria-label="Search options"
          >
            <SlidersHorizontal aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
        </div>

        {/* Search filters */}
        {showSearchFilter && (
          <div className="absolute top-14 left-0 right-0 bg-[var(--surface)] dark:bg-gmail-dark-surface border border-gmail-border dark:border-gmail-dark-border rounded-xl shadow-gmail-modal am-pop p-3 sm:p-4 z-50 text-xs space-y-3 max-h-[70dvh] overflow-y-auto">
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] block mb-1">From</label>
                <input
                  type="text"
                  placeholder="Sender name or address"
                  value={searchFrom}
                  onChange={(e) => onSearchFromChange?.(e.target.value)}
                  aria-label="From"
                  className="input input-sm input-bordered w-full rounded-lg text-xs"
                />
              </div>
              <div>
                <label className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] block mb-1">To</label>
                <input
                  type="text"
                  placeholder="Recipient"
                  value={searchTo}
                  onChange={(e) => onSearchToChange?.(e.target.value)}
                  aria-label="To"
                  className="input input-sm input-bordered w-full rounded-lg text-xs"
                />
              </div>
            </div>
            <div>
                <label className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] block mb-1">Subject</label>
                <input
                  type="text"
                  placeholder="Subject keywords"
                  value={searchSubject}
                  onChange={(e) => onSearchSubjectChange?.(e.target.value)}
                  aria-label="Subject"
                  className="input input-sm input-bordered w-full rounded-lg text-xs"
                />
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] block mb-1">After</label>
                <input
                  type="date"
                  value={searchAfter}
                  onChange={(e) => onSearchAfterChange?.(e.target.value)}
                  aria-label="After"
                  className="input input-sm input-bordered w-full rounded-lg text-xs"
                />
              </div>
              <div>
                <label className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] block mb-1">Before</label>
                <input
                  type="date"
                  value={searchBefore}
                  onChange={(e) => onSearchBeforeChange?.(e.target.value)}
                  aria-label="Before"
                  className="input input-sm input-bordered w-full rounded-lg text-xs"
                />
              </div>
            </div>
            <div className="flex items-center justify-end pt-2 border-t border-gmail-border dark:border-gmail-dark-border">
              <button
                onClick={() => {
                  onRunAdvancedSearch?.();
                  setShowSearchFilter(false);
                }}
                className="btn btn-sm btn-primary px-4 rounded-lg font-medium text-xs normal-case"
              >
                Search
              </button>
            </div>
          </div>
        )}
      </div>

      {/* 3. Right controls */}
      <div className={`flex items-center gap-0.5 sm:gap-1 shrink-0 ${mobileSearch ? 'max-sm:hidden' : ''}`}>
        <button
          onClick={() => setMobileSearch(true)}
          className="btn btn-ghost btn-circle btn-sm h-10 w-10 min-h-10 shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 sm:hidden"
          title="Search"
          aria-label="Search"
        >
          <Search aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
        </button>

        <div ref={helpMenuRef} className="relative hidden sm:block">
          <button
            type="button"
            onClick={() => { setShowHelpMenu((v) => !v); setShowAppsMenu(false); setShowAccountMenu(false); }}
            aria-haspopup="menu"
            aria-expanded={showHelpMenu}
            className="btn btn-ghost btn-circle btn-sm h-10 w-10 min-h-10 shrink-0 text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10"
            title="Support and help" aria-label="Support and help"
          >
            <HelpCircle aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
          </button>
          {showHelpMenu && (
            <div role="menu" aria-label="Help" className="am-pop absolute right-0 top-12 z-50 w-72 max-w-[calc(100vw-1rem)] rounded-xl border border-gmail-border bg-[var(--surface)] p-4 shadow-gmail-modal dark:border-gmail-dark-border">
              <h2 className="text-sm font-medium text-[var(--text)]">Help</h2>
              <dl className="mt-3 space-y-2 text-[13px] text-[var(--text-secondary)]">
                <div className="flex justify-between gap-3"><dt>Search mail</dt><dd><kbd className="rounded border border-[var(--border)] px-1.5 py-0.5 font-mono text-[11px]">/</kbd></dd></div>
                <div className="flex justify-between gap-3"><dt>Move in list</dt><dd><kbd className="rounded border border-[var(--border)] px-1.5 py-0.5 font-mono text-[11px]">j</kbd> <kbd className="rounded border border-[var(--border)] px-1.5 py-0.5 font-mono text-[11px]">k</kbd></dd></div>
                <div className="flex justify-between gap-3"><dt>Close dialog</dt><dd><kbd className="rounded border border-[var(--border)] px-1.5 py-0.5 font-mono text-[11px]">Esc</kbd></dd></div>
              </dl>
              <p className="mt-3 text-[13px] leading-5 text-[var(--text-secondary)]">For account or domain problems, contact your workspace administrator.</p>
              <button type="button" role="menuitem" onClick={() => { setShowHelpMenu(false); onOpenSettings?.(); }} className="mt-3 h-9 w-full rounded-lg border border-[var(--border)] text-[13px] font-medium text-[var(--text)] transition-colors hover:bg-[var(--surface-muted)]">Open settings</button>
            </div>
          )}
        </div>

        <button
          onClick={onOpenSettings}
          className="btn btn-ghost btn-circle btn-sm h-10 w-10 min-h-10 shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10"
          title="Settings"
          aria-label="Settings"
        >
          <Settings aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
        </button>

        {/* Workspace launcher: the sidebar already carries Calendar, Contacts and Admin on phones */}
        <div ref={appsMenuRef} className="relative hidden sm:block">
          <button
            onClick={() => {
              setShowAppsMenu(!showAppsMenu);
              setShowAccountMenu(false);
            }}
            className={`btn btn-ghost btn-circle btn-sm h-10 w-10 min-h-10 hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 ${
              showAppsMenu ? 'bg-black/10 dark:bg-[var(--surface)]/10 text-gmail-blue dark:text-gmail-dark-blue-text' : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)]'
            }`}
            title="Workspace and tools"
            aria-label="Workspace"
          >
            <Grid aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
          </button>

          {showAppsMenu && (
            <div className="absolute right-0 top-12 w-80 max-w-[calc(100vw-1rem)] bg-[var(--surface)] dark:bg-gmail-dark-surface border border-gmail-border dark:border-gmail-dark-border rounded-xl shadow-gmail-modal am-pop p-2 z-50">
              <div className="text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] px-2 py-1.5">
                Workspace
              </div>
              <div className="grid grid-cols-3 gap-1 text-center">
                <button
                  onClick={() => setShowAppsMenu(false)}
                  className="flex flex-col items-center gap-1.5 p-2 rounded-lg text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 transition-colors"
                >
                  <Mail aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                  <span className="text-xs text-[var(--text)] dark:text-[var(--text)]">Mail</span>
                </button>

                <button
                  onClick={() => {
                    setShowAppsMenu(false);
                    onOpenCalendar?.();
                  }}
                  className="flex flex-col items-center gap-1.5 p-2 rounded-lg text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 transition-colors"
                >
                  <CalendarDays aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                  <span className="text-xs text-[var(--text)] dark:text-[var(--text)]">Calendar</span>
                </button>

                <button
                  onClick={() => {
                    setShowAppsMenu(false);
                    onOpenContacts?.();
                  }}
                  className="flex flex-col items-center gap-1.5 p-2 rounded-lg text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 transition-colors"
                >
                  <BookUser aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                  <span className="text-xs text-[var(--text)] dark:text-[var(--text)]">Contacts</span>
                </button>

                {onSwitchToAdmin && (
                  <button
                    onClick={() => {
                      setShowAppsMenu(false);
                      onSwitchToAdmin();
                    }}
                    className="flex flex-col items-center gap-1.5 p-2 rounded-lg text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 transition-colors"
                  >
                    <Server aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                    <span className="text-xs text-[var(--text)] dark:text-[var(--text)]">Admin</span>
                  </button>
                )}

                {onOpenPanel && (
                  <button
                    onClick={() => {
                      setShowAppsMenu(false);
                      onOpenPanel();
                    }}
                    className="flex flex-col items-center gap-1.5 p-2 rounded-lg text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 transition-colors"
                  >
                    <Globe aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                    <span className="text-xs text-[var(--text)] dark:text-[var(--text)]">Workspace Admin</span>
                  </button>
                )}




              </div>
            </div>
          )}
        </div>

        <button
          onClick={onToggleTheme}
          title={`Switch to ${theme === 'light' ? 'dark' : 'light'} mode`}
          aria-label={`Switch to ${theme === 'light' ? 'dark' : 'light'} mode`}
          className="btn btn-ghost btn-circle btn-sm h-10 w-10 min-h-10 shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 hidden sm:inline-flex"
        >
          {theme === 'light' ? (
            <Moon aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
          ) : (
            <Sun aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
          )}
        </button>

        {/* Account */}
        <div ref={accountMenuRef} className="relative ml-0.5 sm:ml-1 shrink-0">
          <button
            onClick={() => {
              setShowAccountMenu(!showAccountMenu);
              setShowAppsMenu(false);
            }}
            className="w-10 h-10 rounded-full flex items-center justify-center cursor-pointer shrink-0"
            aria-label="Account"
          >
            <span className="w-8 h-8 rounded-full bg-[var(--primary)] dark:bg-[var(--accent)] text-white dark:text-[var(--primary-text)] flex items-center justify-center font-medium text-sm hover:ring-4 hover:ring-black/10 dark:hover:ring-white/10 transition-[box-shadow]">
              {user.displayName.charAt(0).toUpperCase()}
            </span>
          </button>

          {showAccountMenu && (
            <div className="absolute right-0 top-full mt-2 w-80 max-w-[calc(100vw-1rem)] bg-[var(--surface)] dark:bg-gmail-dark-surface border border-gmail-border dark:border-gmail-dark-border rounded-xl shadow-gmail-modal am-pop p-4 z-50 text-center">
              <div className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] mb-3 truncate">
                {user.email}
              </div>

              <div className="w-16 h-16 rounded-full bg-[var(--primary)] dark:bg-[var(--accent)] text-white dark:text-[var(--primary-text)] text-2xl font-medium flex items-center justify-center mx-auto mb-3">
                {user.displayName.charAt(0).toUpperCase()}
              </div>

              <div className="text-base font-medium text-[var(--text)] dark:text-[var(--text)] truncate">
                {user.displayName}
              </div>

              <button
                onClick={() => {
                  setShowAccountMenu(false);
                  onOpenSettings?.();
                }}
                className="mt-3 w-full h-9 px-3 rounded-lg border border-gmail-border dark:border-gmail-dark-border text-xs font-medium text-[var(--text)] dark:text-[var(--text)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 transition-colors flex items-center justify-center gap-1.5"
              >
                Manage your AffinMail account
              </button>

              {/* Theme lives here on phones: the header has no room for it */}
              <button
                onClick={() => {
                  onToggleTheme();
                  setShowAccountMenu(false);
                }}
                className="w-full h-9 px-3 rounded-lg text-xs font-medium text-[var(--text)] dark:text-[var(--text)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 flex items-center justify-center gap-1.5 transition-colors sm:hidden"
              >
                {theme === 'light' ? (
                  <Moon aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                ) : (
                  <Sun aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                )}
                <span>Switch to {theme === 'light' ? 'dark' : 'light'} mode</span>
              </button>

              {quota && (
                <div className="mt-4 p-3 bg-gmail-canvas dark:bg-gmail-dark-canvas rounded-lg text-left border border-gmail-border dark:border-gmail-dark-border space-y-2">
                  <div className="flex justify-between items-center text-xs">
                    <span className="text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">Storage used</span>
                    <span className="font-medium tabular-nums text-[var(--text)] dark:text-[var(--text)]">{quota.usedFormatted} of {quota.limitFormatted}</span>
                  </div>
                  <progress
                    className="progress progress-primary w-full h-1.5 bg-[var(--surface-muted)] dark:bg-[var(--surface-muted)]"
                    value={quota.percent}
                    max="100"
                  ></progress>
                  {quota.assignedIp && (
                    <div className="flex justify-between items-center text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                      <span>Dedicated IP</span>
                      <span className="font-mono tabular-nums font-medium text-[var(--text)] dark:text-[var(--text)]">
                        {quota.assignedIp}
                      </span>
                    </div>
                  )}
                </div>
              )}

              <div className="mt-2 pt-2 border-t border-gmail-border dark:border-gmail-dark-border">
                <button
                  onClick={() => {
                    setShowAccountMenu(false);
                    onLogout?.();
                  }}
                  className="w-full h-9 px-3 rounded-lg text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-red-600 dark:hover:text-red-400 flex items-center justify-center gap-1.5"
                >
                  Sign out
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </header>
  );
};
