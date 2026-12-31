import React, { useState } from 'react';
import { AlertCircle, Check, Eye, EyeOff, Loader2 } from 'lucide-react';
import { login } from '../lib/jmap';
import {
  AuthSplit,
  authButtonClass,
  authErrorClass,
  authFieldClass,
  authInputClass,
  authLabelClass,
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
      return;
    }
    setError(null);
    setIsSubmitting(true);
    try {
      await login(email.trim(), password, remember);
      onSuccess();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Sign in failed.');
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
      <h1 className="text-[26px] font-semibold leading-tight tracking-[-0.02em]">Welcome back</h1>
      <p className="mt-1.5 text-[13px] text-[#71717A] dark:text-[#A1A1AA]">
        Sign in to your mailbox to continue.
      </p>

      <form onSubmit={handleSubmit} className="mt-8 space-y-4">
        <div>
          <label className={authLabelClass} htmlFor="webmail-email">Email</label>
          <div className={`${authFieldClass} ${error ? 'auth-field-error' : ''}`}>
            <input
              id="webmail-email"
              type="email"
              autoComplete="username"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              placeholder="you@affinmail.local"
              className={authInputClass}
              autoFocus
            />
          </div>
        </div>

        <div>
          <label className={authLabelClass} htmlFor="webmail-password">Password</label>
          <div className={`${authFieldClass} ${error ? 'auth-field-error' : ''}`}>
            <input
              id="webmail-password"
              type={showPassword ? 'text' : 'password'}
              autoComplete="current-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder="Password"
              className={authInputClass}
            />
            <button
              type="button"
              onClick={() => setShowPassword((v) => !v)}
              aria-label={showPassword ? 'Hide password' : 'Show password'}
              title={showPassword ? 'Hide password' : 'Show password'}
              className="auth-icon-button shrink-0 rounded-md p-1 text-[#71717A] transition-[color,box-shadow] duration-150 hover:text-[#09090B] dark:text-[#A1A1AA] dark:hover:text-white"
            >
              {showPassword ? (
                <EyeOff aria-hidden="true" className="h-4 w-4 stroke-[1.5]" />
              ) : (
                <Eye aria-hidden="true" className="h-4 w-4 stroke-[1.5]" />
              )}
            </button>
          </div>
        </div>

        <label className="group flex w-fit cursor-pointer select-none items-center gap-2.5 py-0.5">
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
                ? 'border-[#18181B] bg-[#18181B] dark:border-[#FAFAFA] dark:bg-[#FAFAFA]'
                : 'border-[#D4D4D8] bg-white group-hover:border-[#A1A1AA] dark:border-white/25 dark:bg-transparent dark:group-hover:border-white/50'
            }`}
          >
            <Check
              className={`h-3 w-3 stroke-[3] text-white transition-opacity duration-150 dark:text-[#09090B] ${
                remember ? 'opacity-100' : 'opacity-0'
              }`}
            />
          </span>
          <span className="text-[13px] text-[#3F3F46] dark:text-[#D4D4D8]">Remember me</span>
        </label>

        {error && (
          <div role="alert" className={authErrorClass}>
            <AlertCircle aria-hidden="true" className="mt-0.5 h-4 w-4 shrink-0 stroke-[1.5]" />
            <span>{error}</span>
          </div>
        )}

        <button type="submit" disabled={isSubmitting} className={authButtonClass}>
          {isSubmitting && <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin stroke-[1.5]" />}
          <span>{isSubmitting ? 'Signing in…' : 'Sign in'}</span>
        </button>
      </form>

      <p className="mt-6 text-[13px] text-[#71717A] dark:text-[#A1A1AA]">
        New to AffinMail? Ask your administrator for a mailbox.
      </p>
    </AuthSplit>
  );
};
