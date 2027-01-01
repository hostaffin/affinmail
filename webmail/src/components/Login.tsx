import React, { useState } from 'react';
import { AlertCircle, Check, Eye, EyeOff, Loader2 } from 'lucide-react';
import { login } from '../lib/jmap';
import { storePasswordCredential } from '../lib/credentialStore';
import {
  AuthSplit,
  authButtonClass,
  authErrorClass,
  authFieldClass,
  authHeadingClass,
  authIconButtonClass,
  authInputClass,
  authLabelClass,
  authLeadClass,
  authNoteClass,
} from './AuthSplit';

interface LoginProps {
  onSuccess: () => void;
}

export const Login: React.FC<LoginProps> = ({ onSuccess }) => {
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [remember, setRemember] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [isSubmitting, setIsSubmitting] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!email.trim() || !password) {
      setError('Email and password are required.');
      document.getElementById(!email.trim() ? 'webmail-email' : 'webmail-password')?.focus();
      return;
    }
    setError(null);
    setIsSubmitting(true);
    try {
      await login(email.trim(), password, remember);
      await storePasswordCredential(email.trim(), password);
      onSuccess();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Sign in failed.');
      document.getElementById('webmail-password')?.focus();
    } finally {
      setIsSubmitting(false);
    }
  };

  return (
    <AuthSplit
      panelLabel="Webmail"
      pill="Webmail"
      badge="Secure mailbox"
      quote="My inbox is simply there — fast, quiet, and exactly where I left it."
      attributionName="Mailbox user"
      attributionRole="AffinMail webmail"
      avatarInitials="M"
      highlightTitle="Every folder, one search"
      highlightText="Find any message across inbox, sent and drafts in seconds."
    >
      <h1 className={authHeadingClass}>Welcome back</h1>
<p className={authLeadClass}>Sign in to your mailbox to continue.</p>

      <form method="post" onSubmit={handleSubmit} className="mt-8 space-y-4">
        <div>
          <label className={authLabelClass} htmlFor="webmail-email">Email</label>
          <div className={`${authFieldClass} ${error ? 'auth-field-error' : ''}`}>
            <input
              id="webmail-email"
              name="username"
              type="email"
              autoComplete="username"
              inputMode="email"
              spellCheck={false}
              aria-invalid={!!error}
              aria-describedby={error ? 'webmail-login-error' : undefined}
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder="you@affinmail.local"
              className={authInputClass}
            />
          </div>
        </div>

        <div>
          <label className={authLabelClass} htmlFor="webmail-password">Password</label>
          <div className={`${authFieldClass} ${error ? 'auth-field-error' : ''}`}>
            <input
              id="webmail-password"
              name="password"
              type={showPassword ? 'text' : 'password'}
              autoComplete="current-password"
              aria-invalid={!!error}
              aria-describedby={error ? 'webmail-login-error' : undefined}
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder="Your password…"
              className={authInputClass}
            />
            <button
              type="button"
              onClick={() => setShowPassword((v) => !v)}
              aria-label={showPassword ? 'Hide password' : 'Show password'}
              title={showPassword ? 'Hide password' : 'Show password'}
              className={`${authIconButtonClass} -mr-2`}
            >
              {showPassword ? (
                <EyeOff aria-hidden="true" className="h-[18px] w-[18px] stroke-[1.8]" />
              ) : (
                <Eye aria-hidden="true" className="h-[18px] w-[18px] stroke-[1.8]" />
              )}
            </button>
          </div>
        </div>

        <label className="group flex min-h-10 w-full cursor-pointer select-none items-center gap-3">
          <input
            type="checkbox"
            checked={remember}
            onChange={(e) => setRemember(e.target.checked)}
            aria-label="Remember me"
            className="peer sr-only"
          />
          <span
            aria-hidden="true"
            className={`auth-checkbox-box grid h-[18px] w-[18px] shrink-0 place-items-center rounded-[5px] border transition-[border-color,background-color,box-shadow] duration-150 ${
              remember
                ? 'border-[var(--primary)] bg-[var(--primary)]'
                : 'border-[var(--border-strong)] bg-[var(--surface)] group-hover:border-[var(--text-muted)]'
            }`}
          >
            <Check
              className={`h-3 w-3 stroke-[3] text-[var(--primary-text)] transition-opacity duration-150 ${
                remember ? 'opacity-100' : 'opacity-0'
              }`}
            />
          </span>
          <span className="text-[13px] leading-[1.5] text-[var(--text-secondary)]">Remember me</span>
        </label>

        {error && (
          <div id="webmail-login-error" role="alert" aria-live="polite" className={authErrorClass}>
            <AlertCircle aria-hidden="true" className="mt-px h-4 w-4 shrink-0 stroke-[1.8]" />
            <span>{error}</span>
          </div>
        )}

        <button type="submit" disabled={isSubmitting} className={authButtonClass}>
          {isSubmitting && <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin stroke-[1.8]" />}
          <span>{isSubmitting ? 'Signing in…' : 'Sign in'}</span>
        </button>
      </form>

<p className={authNoteClass}>New to AffinMail? Ask your administrator for a mailbox.</p>
    </AuthSplit>
  );
};
