import React, { useState } from 'react';
import { AlertCircle, Eye, EyeOff, Loader2 } from 'lucide-react';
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
    'flex items-center gap-2 h-11 px-3.5 rounded-lg border border-[#D0D5DD] dark:border-[#2A3A57] bg-white dark:bg-[#0D1526] transition focus-within:border-[#0B57D0] dark:focus-within:border-[#7FB0FF] focus-within:ring-4 focus-within:ring-[#0B57D0]/10';

  return (
    <div className="adm-root min-h-dvh w-full flex items-center justify-center bg-[#F4F5F7] dark:bg-[#0A0F1A] p-4 overflow-y-auto">
      <div className="w-full max-w-[400px] bg-white dark:bg-[#101828] border border-[#E4E7EC] dark:border-[#22304A] rounded-xl shadow-[0_1px_2px_rgba(16,24,40,0.05),0_8px_24px_rgba(16,24,40,0.04)] p-7 sm:p-8">
        <div className="flex items-center gap-3 mb-7 min-w-0">
          <AffinMailLogo variant="icon" size="md" />
          <div className="min-w-0">
            <p className="text-[15px] font-semibold leading-tight tracking-[-0.01em] text-[#101828] dark:text-white">AffinMail</p>
            <p className="text-[12px] font-medium text-[#667085] dark:text-[#8A94A6]">Webmail</p>
          </div>
        </div>

        <h1 className="text-[24px] font-semibold leading-tight tracking-[-0.01em] text-[#101828] dark:text-white mb-1.5">
          Sign in
        </h1>
        <p className="text-[14px] leading-relaxed text-[#667085] dark:text-[#8A94A6] mb-7">
          Use your AffinMail address and password.
        </p>

        <form onSubmit={handleSubmit} className="space-y-4">
          <label className="block">
            <span className="text-[13px] font-medium text-[#344054] dark:text-[#C4CEDD] mb-1.5 block">Email</span>
            <div className={fieldClass}>
              <input
                type="email"
                autoComplete="username"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="you@affinmail.local"
                className="flex-1 min-w-0 bg-transparent outline-none text-[14px] text-[#101828] dark:text-[#E6EAF2] placeholder:text-[#98A2B3] dark:placeholder:text-[#5B6B82]"
              />
            </div>
          </label>

          <label className="block">
            <span className="text-[13px] font-medium text-[#344054] dark:text-[#C4CEDD] mb-1.5 block">Password</span>
            <div className={fieldClass}>
              <input
                type={showPassword ? 'text' : 'password'}
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="Password"
                className="flex-1 min-w-0 bg-transparent outline-none text-[14px] text-[#101828] dark:text-[#E6EAF2] placeholder:text-[#98A2B3] dark:placeholder:text-[#5B6B82]"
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

          <label className="flex items-center gap-2 cursor-pointer select-none">
            <input
              type="checkbox"
              checked={remember}
              onChange={(e) => setRemember(e.target.checked)}
              className="h-4 w-4 rounded accent-[#0B57D0]"
            />
            <span className="text-[13.5px] text-[#344054] dark:text-[#C4CEDD]">Remember me</span>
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
            className="w-full h-11 rounded-lg bg-[#0B57D0] hover:bg-[#0A4DB8] disabled:opacity-60 text-white text-[14px] font-semibold flex items-center justify-center gap-2 transition-colors shadow-[0_1px_2px_rgba(11,87,208,0.35)]"
          >
            {isSubmitting && <Loader2 className="w-4 h-4 stroke-[1.5] animate-spin" />}
            <span>{isSubmitting ? 'Signing in…' : 'Sign in'}</span>
          </button>
        </form>
      </div>
    </div>
  );
};
