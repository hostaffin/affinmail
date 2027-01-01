import React, { useState } from 'react';
import {
  Smartphone,
  Key,
  Plus,
  Trash2,
  Copy,
  Check,
  Sparkles,
  AlertCircle,
  ShieldAlert,
} from 'lucide-react';
import {
  AppPassword,
  listAppPasswords,
  generateAppPassword,
  revokeAppPassword,
} from '../../lib/clientSelfService';
import { ConfirmDialog } from '../ConfirmDialog';

interface AppPasswordsSettingsProps {
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
}

export const AppPasswordsSettings: React.FC<AppPasswordsSettingsProps> = ({ onNotify }) => {
  const [passwords, setPasswords] = useState<AppPassword[]>(() => listAppPasswords());
  const [appName, setAppName] = useState('');
  const [generatedPass, setGeneratedPass] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [confirmRevokeId, setConfirmRevokeId] = useState<string | null>(null);

  const handleGenerate = (e: React.FormEvent) => {
    e.preventDefault();
    if (!appName.trim()) {
      onNotify('Please enter a name for the app (e.g. "Mac Mail" or "Thunderbird")', 'error');
      return;
    }

    try {
      const { entry, rawPassword } = generateAppPassword(appName.trim());
      setPasswords(listAppPasswords());
      setGeneratedPass(rawPassword);
      setAppName('');
      onNotify(`App password generated for ${entry.name}`, 'success');
    } catch {
      onNotify('Failed to generate app password', 'error');
    }
  };

  const handleRevoke = (id: string) => {
    setConfirmRevokeId(id);
  };

  const doRevoke = (id: string) => {
    revokeAppPassword(id);
    setPasswords(listAppPasswords());
    onNotify('App password revoked', 'info');
  };

  const copyPassword = async () => {
    if (!generatedPass) return;
    try {
      await navigator.clipboard.writeText(generatedPass);
      setCopied(true);
      onNotify('App password copied to clipboard', 'success');
      setTimeout(() => setCopied(false), 2500);
    } catch {
      onNotify('Could not copy to clipboard', 'error');
    }
  };

  const inputClass =
    'mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]';
  const labelClass = 'block text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]';

  return (
    <div className="max-w-2xl w-full space-y-6">
      {/* Header */}
      <div>
        <div className="flex items-center gap-2">
          <Smartphone aria-hidden="true" className="w-5 h-5 text-gmail-blue dark:text-gmail-dark-blue-text" />
          <h3 className="text-base font-semibold text-[var(--text)] dark:text-[var(--text)]">
            App Passwords
          </h3>
        </div>
        <p className="mt-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
          App passwords allow external email clients (Thunderbird, Apple Mail, Outlook, iOS Mail) to connect securely over IMAP/SMTP without exposing your master mailbox password.
        </p>
      </div>

      {/* Generated Banner */}
      {generatedPass && (
        <div className="rounded-xl border border-[var(--accent-soft)] dark:border-[var(--accent)] bg-[var(--surface-muted)] dark:bg-[var(--accent)] p-4 space-y-3">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1.5 text-xs font-semibold text-[var(--accent)] dark:text-[var(--accent)]">
              <Sparkles aria-hidden="true" className="w-4 h-4 text-gmail-blue dark:text-gmail-dark-blue-text" />
              New 16-Character App Password
            </span>
            <button
              onClick={() => setGeneratedPass(null)}
              className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] hover:underline"
            >
              Done
            </button>
          </div>
          <p className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
            Enter this 16-character password into your email client. Spaces and hyphens are optional. This password is shown only once.
          </p>
          <div className="flex items-center gap-2">
            <code className="flex-1 px-4 py-2.5 rounded-lg bg-[var(--surface)] dark:bg-[var(--canvas)] border border-[var(--border)] dark:border-[var(--border)] font-mono text-sm tracking-widest font-bold text-[var(--text)] dark:text-[var(--text)] select-all text-center">
              {generatedPass}
            </code>
            <button
              onClick={copyPassword}
              className="h-10 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium flex items-center gap-1.5 shrink-0 transition-colors"
            >
              {copied ? <Check aria-hidden="true" className="w-4 h-4" /> : <Copy aria-hidden="true" className="w-4 h-4" />}
              {copied ? 'Copied' : 'Copy Password'}
            </button>
          </div>
        </div>
      )}

      {/* Generate Form */}
      <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-4 bg-[var(--surface)] dark:bg-[var(--surface)]">
        <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] flex items-center gap-2">
          <Key aria-hidden="true" className="w-4 h-4 text-[var(--text-secondary)] dark:text-[var(--text-muted)]" />
          Create an App Password
        </h4>
        <form onSubmit={handleGenerate} className="space-y-3">
          <label className={labelClass}>
            Application Name or Device
            <input
              type="text"
              placeholder="e.g. Apple Mail on MacBook, Thunderbird Laptop, Outlook"
              value={appName}
              onChange={(e) => setAppName(e.target.value)}
              className={inputClass}
            />
          </label>
          <button
            type="submit"
            className="h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium flex items-center gap-1.5 transition-colors"
          >
            <Plus aria-hidden="true" className="w-4 h-4" />
            Generate Password
          </button>
        </form>
      </div>

      {/* List Active Passwords */}
      <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-3 bg-[var(--surface)] dark:bg-[var(--surface)]">
        <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">
          Active App Passwords ({passwords.length})
        </h4>

        {passwords.length === 0 ? (
          <div className="py-6 text-center text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] flex flex-col items-center gap-1.5">
            <AlertCircle aria-hidden="true" className="w-5 h-5 opacity-40" />
            No app passwords generated. Generate one above to connect third-party mail apps.
          </div>
        ) : (
          <div className="divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] border border-[var(--border)] dark:border-[var(--border)] rounded-lg overflow-hidden">
            {passwords.map((p) => (
              <div key={p.id} className="p-3 flex items-center justify-between gap-3 hover:bg-black/[0.02] dark:hover:bg-[var(--surface)]/[0.02] transition-colors">
                <div className="min-w-0 space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="text-xs font-semibold text-[var(--text)] dark:text-[var(--text)] truncate">
                      {p.name}
                    </span>
                    <span className="text-[10px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                      Created {new Date(p.createdAt).toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' })}
                    </span>
                  </div>
                  <code className="text-[11px] font-mono text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                    {p.passwordPreview}
                  </code>
                </div>

                <button
                  onClick={() => handleRevoke(p.id)}
                  className="h-8 px-2.5 rounded-lg text-xs font-medium text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-900/20 flex items-center gap-1 transition-colors shrink-0"
                  title="Revoke app password" aria-label="Revoke app password"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Revoke</span>
                </button>
              </div>
            ))}
          </div>
        )}
      </div>

      <ConfirmDialog
        open={confirmRevokeId !== null}
        message="Revoke this app password? Any device or application using it will immediately be signed out."
        actionText="Revoke"
        onConfirm={async () => {
          const id = confirmRevokeId;
          setConfirmRevokeId(null);
          if (!id) return;
          doRevoke(id);
        }}
        onCancel={() => setConfirmRevokeId(null)}
      />
    </div>
  );
};
