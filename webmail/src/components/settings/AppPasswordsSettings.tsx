import React, { useCallback, useEffect, useState } from 'react';
import { Check, Copy, KeyRound, Loader2, Plus, Trash2 } from 'lucide-react';
import {
  AppPassword,
  createAppPassword,
  listAppPasswords,
  revokeAppPassword,
} from '../../lib/clientSelfService';
import { ConfirmDialog } from '../ConfirmDialog';

interface AppPasswordsSettingsProps {
  userEmail: string;
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
}

const inputClass =
  'mt-1.5 w-full h-10 px-3 rounded-lg border border-[var(--border)] bg-[var(--surface)] text-sm text-[var(--text)] outline-none transition-colors focus:border-[var(--primary)]';
const labelClass = 'block text-[13px] font-medium text-[var(--text-secondary)]';

export const AppPasswordsSettings: React.FC<AppPasswordsSettingsProps> = ({
  userEmail,
  onNotify,
}) => {
  const [passwords, setPasswords] = useState<AppPassword[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadFailed, setLoadFailed] = useState(false);
  const [appName, setAppName] = useState('');
  const [creating, setCreating] = useState(false);
  const [generatedPass, setGeneratedPass] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [confirmRevokeId, setConfirmRevokeId] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setPasswords(await listAppPasswords(userEmail));
      setLoadFailed(false);
    } catch (err) {
      setLoadFailed(true);
      onNotify(
        err instanceof Error ? err.message : 'Could not load app passwords',
        'error'
      );
    } finally {
      setLoading(false);
    }
  }, [userEmail, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleGenerate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!appName.trim()) {
      onNotify('Enter a name for the app, for example "Thunderbird"', 'error');
      return;
    }
    setCreating(true);
    try {
      const { entry, rawPassword } = await createAppPassword(userEmail, appName.trim());
      setPasswords((prev) => [entry, ...prev]);
      setGeneratedPass(rawPassword);
      setAppName('');
      onNotify(`App password created for ${entry.label}`, 'success');
    } catch (err) {
      onNotify(
        err instanceof Error ? err.message : 'Could not create app password',
        'error'
      );
    } finally {
      setCreating(false);
    }
  };

  const doRevoke = async (id: string) => {
    try {
      await revokeAppPassword(userEmail, id);
      setPasswords((prev) => prev.filter((p) => p.id !== id));
      onNotify('App password revoked', 'info');
    } catch (err) {
      onNotify(
        err instanceof Error ? err.message : 'Could not revoke app password',
        'error'
      );
    }
  };

  const copyPassword = async () => {
    if (!generatedPass) return;
    try {
      await navigator.clipboard.writeText(generatedPass);
      setCopied(true);
      onNotify('App password copied', 'success');
      setTimeout(() => setCopied(false), 2500);
    } catch {
      onNotify('Could not copy. Select the password and copy it manually.', 'error');
    }
  };

  return (
    <div className="w-full max-w-2xl space-y-6">
      <div>
        <div className="flex items-center gap-2">
          <KeyRound aria-hidden="true" className="h-5 w-5 text-[var(--text-secondary)]" />
          <h3 className="text-base font-semibold text-[var(--text)]">App passwords</h3>
        </div>
        <p className="mt-1 text-[13px] leading-relaxed text-[var(--text-secondary)]">
          Use an app password to sign in from an email app such as Thunderbird, Apple
          Mail or Outlook over IMAP and SMTP, without using your mailbox password.
          Each app gets its own password. App passwords do not expire automatically — revoke one here if a device is lost or no longer used, and it stops working immediately.
        </p>
      </div>

      {generatedPass && (
        <div className="space-y-3 rounded-xl border border-[var(--border)] bg-[var(--surface-muted)] p-4">
          <div className="flex items-center justify-between gap-3">
            <span className="text-[13px] font-semibold text-[var(--text)]">
              Your new app password
            </span>
            <button
              type="button"
              onClick={() => setGeneratedPass(null)}
              className="text-[13px] font-medium text-[var(--accent)] hover:underline"
            >
              Done
            </button>
          </div>
          <p className="text-[13px] text-[var(--text-secondary)]">
            Copy it now and enter it in your email app exactly as shown, hyphens
            included. It is shown only once and cannot be seen again.
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <code className="min-w-0 flex-1 select-all rounded-lg border border-[var(--border)] bg-[var(--surface)] px-4 py-2.5 text-center font-mono text-sm font-semibold tracking-widest text-[var(--text)]">
              {generatedPass}
            </code>
            <button
              type="button"
              onClick={copyPassword}
              className="flex h-10 shrink-0 items-center gap-1.5 rounded-lg bg-[var(--primary)] px-4 text-[13px] font-medium text-[var(--primary-text)] transition-colors hover:bg-[var(--primary-hover)]"
            >
              {copied ? (
                <Check aria-hidden="true" className="h-4 w-4" />
              ) : (
                <Copy aria-hidden="true" className="h-4 w-4" />
              )}
              {copied ? 'Copied' : 'Copy password'}
            </button>
          </div>
        </div>
      )}

      <div className="space-y-4 rounded-xl border border-[var(--border)] bg-[var(--surface)] p-4">
        <h4 className="text-base font-semibold text-[var(--text)]">Create an app password</h4>
        <form onSubmit={handleGenerate} className="space-y-4">
          <label className={labelClass}>
            App or device name
            <input
              type="text"
              placeholder="For example: Apple Mail on MacBook"
              value={appName}
              maxLength={80}
              onChange={(e) => setAppName(e.target.value)}
              className={inputClass}
            />
          </label>
          <button
            type="submit"
            disabled={creating}
            className="flex h-10 items-center gap-1.5 rounded-lg bg-[var(--primary)] px-4 text-[13px] font-medium text-[var(--primary-text)] transition-colors hover:bg-[var(--primary-hover)] disabled:opacity-60"
          >
            {creating ? (
              <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin" />
            ) : (
              <Plus aria-hidden="true" className="h-4 w-4" />
            )}
            {creating ? 'Creating…' : 'Create app password'}
          </button>
        </form>
      </div>

      <div className="space-y-3 rounded-xl border border-[var(--border)] bg-[var(--surface)] p-4">
        <h4 className="text-base font-semibold text-[var(--text)]">
          Active app passwords ({passwords.length})
        </h4>
        {loading ? (
          <p className="flex items-center gap-2 py-4 text-[13px] text-[var(--text-secondary)]">
            <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin" />
            Loading…
          </p>
        ) : loadFailed ? (
          <div className="space-y-2 py-2">
            <p className="text-[13px] text-[var(--danger-text)]">
              App passwords could not be loaded.
            </p>
            <button
              type="button"
              onClick={() => void load()}
              className="h-9 rounded-lg border border-[var(--border)] px-3 text-[13px] font-medium text-[var(--text)] transition-colors hover:bg-[var(--surface-muted)]"
            >
              Try again
            </button>
          </div>
        ) : passwords.length === 0 ? (
          <p className="py-4 text-[13px] text-[var(--text-secondary)]">
            No app passwords yet. Create one above to connect an email app.
          </p>
        ) : (
          <div className="overflow-hidden rounded-lg border border-[var(--border)]">
            {passwords.map((p) => (
              <div
                key={p.id}
                className="flex items-center justify-between gap-3 border-b border-[var(--border)] p-3 transition-colors last:border-b-0 hover:bg-[var(--surface-muted)]"
              >
                <div className="min-w-0 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                    <span className="truncate text-[13px] font-semibold text-[var(--text)]">
                      {p.label}
                    </span>
                    <span className="text-xs text-[var(--text-muted)]">
                      Created{' '}
                      {new Date(p.createdAt).toLocaleDateString([], {
                        month: 'short',
                        day: 'numeric',
                        year: 'numeric',
                      })}
                    </span>
                  </div>
                  <code className="font-mono text-xs text-[var(--text-secondary)]">
                    {p.preview}
                  </code>
                </div>
                <button
                  type="button"
                  onClick={() => setConfirmRevokeId(p.id)}
                  className="flex h-9 shrink-0 items-center gap-1 rounded-lg px-2.5 text-[13px] font-medium text-[var(--danger-text)] transition-colors hover:bg-[var(--danger-soft)]"
                  aria-label={`Revoke app password for ${p.label}`}
                >
                  <Trash2 aria-hidden="true" className="h-4 w-4" />
                  Revoke
                </button>
              </div>
            ))}
          </div>
        )}
      </div>

      <ConfirmDialog
        open={confirmRevokeId !== null}
        message="Revoke this app password? Any app or device using it will stop being able to sign in."
        actionText="Revoke"
        onConfirm={async () => {
          const id = confirmRevokeId;
          setConfirmRevokeId(null);
          if (id) await doRevoke(id);
        }}
        onCancel={() => setConfirmRevokeId(null)}
      />
    </div>
  );
};
