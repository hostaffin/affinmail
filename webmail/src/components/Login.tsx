import React, { useState } from 'react';
import { AlertCircle, Check, Eye, EyeOff, Loader2, Lock, Mail } from 'lucide-react';
import { login } from '../lib/jmap';
import { AffinMailLogo } from './AffinMailLogo';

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

  const fieldClass =
    'group flex items-center gap-2.5 h-12 px-3.5 rounded-[10px] border border-[#D0D5DD] dark:border-[#2A3A57] bg-white dark:bg-[#0D1526] shadow-[inset_0_1px_2px_rgba(16,24,40,0.04)] transition-all duration-150 hover:border-[#B8C2D4] dark:hover:border-[#3A4F73] focus-within:border-[#0B57D0] dark:focus-within:border-[#7FB0FF] focus-within:ring-4 focus-within:ring-[#0B57D0]/12 focus-within:shadow-none';
  const iconClass =
    'w-[18px] h-[18px] shrink-0 stroke-[1.6] text-[#98A2B3] dark:text-[#5B6B82] transition-colors group-focus-within:text-[#0B57D0] dark:group-focus-within:text-[#7FB0FF]';

  return (
    <div className="adm-root relative min-h-dvh w-full flex items-center justify-center overflow-x-hidden overflow-y-auto px-4 py-8 sm:px-6 bg-[radial-gradient(900px_520px_at_15%_-10%,rgba(11,87,208,0.16),transparent_60%),radial-gradient(800px_480px_at_90%_110%,rgba(56,189,248,0.14),transparent_60%),linear-gradient(160deg,#EEF4FE_0%,#F6F8FC_45%,#EDF2FA_100%)] dark:bg-[radial-gradient(900px_520px_at_15%_-10%,rgba(11,87,208,0.28),transparent_60%),radial-gradient(800px_480px_at_90%_110%,rgba(56,189,248,0.12),transparent_60%),linear-gradient(160deg,#0A1220_0%,#0A0F1A_55%,#0C1526_100%)]">
      <div className="w-full max-w-[420px] bg-white/95 dark:bg-[#101828]/95 backdrop-blur border border-white/70 dark:border-[#22304A] rounded-2xl shadow-[0_1px_2px_rgba(16,24,40,0.06),0_12px_32px_-8px_rgba(11,57,128,0.18),0_32px_64px_-24px_rgba(11,57,128,0.22)] p-6 min-[400px]:p-8 sm:p-10">
        <div className="flex items-center gap-3 mb-8 min-w-0">
          <AffinMailLogo variant="icon" size="md" />
          <div className="min-w-0">
            <p className="text-[15px] font-semibold leading-tight tracking-[-0.01em] text-[#101828] dark:text-white">AffinMail</p>
            <p className="text-[12px] font-medium text-[#667085] dark:text-[#8A94A6]">Webmail</p>
          </div>
        </div>

        <h1 className="text-[26px] sm:text-[28px] font-semibold leading-[1.15] tracking-[-0.02em] text-[#101828] dark:text-white mb-2">
          Sign in
        </h1>
        <p className="text-[14.5px] leading-relaxed text-[#667085] dark:text-[#8A94A6] mb-8">
          Use your AffinMail address and password.
        </p>

        <form onSubmit={handleSubmit} className="space-y-[18px]">
          <label className="block">
            <span className="text-[13px] font-medium text-[#344054] dark:text-[#C4CEDD] mb-1.5 block">Email</span>
            <div className={fieldClass}>
              <Mail aria-hidden="true" className={iconClass} />
              <input
                type="email"
                autoComplete="username"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="you@affinmail.local"
                className="flex-1 min-w-0 bg-transparent outline-none text-[15px] text-[#101828] dark:text-[#E6EAF2] placeholder:text-[#98A2B3] dark:placeholder:text-[#5B6B82]"
              />
            </div>
          </label>

          <label className="block">
            <span className="text-[13px] font-medium text-[#344054] dark:text-[#C4CEDD] mb-1.5 block">Password</span>
            <div className={fieldClass}>
              <Lock aria-hidden="true" className={iconClass} />
              <input
                type={showPassword ? 'text' : 'password'}
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="Password"
                className="flex-1 min-w-0 bg-transparent outline-none text-[15px] text-[#101828] dark:text-[#E6EAF2] placeholder:text-[#98A2B3] dark:placeholder:text-[#5B6B82]"
              />
              <button
                type="button"
                onClick={() => setShowPassword((v) => !v)}
                aria-label={showPassword ? 'Hide password' : 'Show password'}
                title={showPassword ? 'Hide password' : 'Show password'}
                className="shrink-0 rounded-md p-1 text-[#667085] hover:text-[#101828] dark:text-[#8A94A6] dark:hover:text-white"
              >
                {showPassword ? (
                  <EyeOff aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                ) : (
                  <Eye aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                )}
              </button>
            </div>
          </label>

          <label className="group flex w-fit items-center gap-2.5 cursor-pointer select-none py-0.5 -my-0.5">
            <input
              type="checkbox"
              checked={remember}
              onChange={(e) => setRemember(e.target.checked)}
              className="peer sr-only"
            />
            <span
              aria-hidden="true"
              className={`grid h-[18px] w-[18px] shrink-0 place-items-center rounded-[5px] border transition-all duration-150 peer-focus-visible:ring-4 peer-focus-visible:ring-[#0B57D0]/20 ${
                remember
                  ? 'border-[#0B57D0] bg-[#0B57D0] shadow-[0_1px_2px_rgba(11,87,208,0.4)]'
                  : 'border-[#C4CDDB] dark:border-[#3A4F73] bg-white dark:bg-[#0D1526] group-hover:border-[#0B57D0]/60'
              }`}
            >
              <Check className={`h-3 w-3 stroke-[3] text-white transition-opacity duration-100 ${remember ? 'opacity-100' : 'opacity-0'}`} />
            </span>
            <span className="text-[13.5px] font-medium text-[#344054] dark:text-[#C4CEDD]">Remember me</span>
          </label>

          {error && (
            <div role="alert" className="flex items-start gap-2 rounded-lg border border-[#FECDCA] dark:border-[#B42318]/40 bg-[#FEF3F2] dark:bg-[#B42318]/10 px-3.5 py-3 text-[13px] leading-relaxed text-[#B42318] dark:text-[#F97066]">
              <AlertCircle aria-hidden="true" className="w-4 h-4 stroke-[1.5] shrink-0" />
              <span>{error}</span>
            </div>
          )}

          <button
            type="submit"
            disabled={isSubmitting}
            className="w-full h-12 rounded-[10px] bg-gradient-to-b from-[#1463E0] to-[#0B57D0] hover:from-[#0F5AD4] hover:to-[#0A4DB8] active:translate-y-px disabled:opacity-60 disabled:active:translate-y-0 text-white text-[15px] font-semibold flex items-center justify-center gap-2 transition-all duration-150 shadow-[inset_0_1px_0_rgba(255,255,255,0.18),0_1px_2px_rgba(11,87,208,0.4),0_8px_20px_-8px_rgba(11,87,208,0.55)] focus-visible:outline-none focus-visible:ring-4 focus-visible:ring-[#0B57D0]/25"
          >
            {isSubmitting && <Loader2 className="w-4 h-4 stroke-[1.5] animate-spin" />}
            <span>{isSubmitting ? 'Signing in…' : 'Sign in'}</span>
          </button>
        </form>
        <p className="mt-8 text-center text-[12px] text-[#98A2B3] dark:text-[#5B6B82]">
          Secure sign-in to your AffinMail mailbox
        </p>
      </div>
    </div>
  );
};
