import React, { useCallback, useEffect, useState } from 'react';
import { CornerUpRight, Loader2, Save } from 'lucide-react';
import {
  ForwardingSettings as IForwardingSettings,
  getForwardingSettings,
  saveForwardingSettings,
} from '../../lib/clientSelfService';

interface ForwardingSettingsProps {
  userEmail: string;
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
}

const inputClass =
  'mt-1.5 w-full h-10 px-3 rounded-lg border border-[var(--border)] bg-[var(--surface)] text-sm text-[var(--text)] outline-none transition-colors focus:border-[var(--primary)] disabled:opacity-50';
const labelClass = 'block text-[13px] font-medium text-[var(--text-secondary)]';

export const ForwardingSettings: React.FC<ForwardingSettingsProps> = ({
  userEmail,
  onNotify,
}) => {
  const [settings, setSettings] = useState<IForwardingSettings>({
    isEnabled: false,
    destination: '',
    keepCopy: true,
  });
  const [loading, setLoading] = useState(true);
  const [loadFailed, setLoadFailed] = useState(false);
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setSettings(await getForwardingSettings(userEmail));
      setLoadFailed(false);
    } catch (err) {
      setLoadFailed(true);
      onNotify(
        err instanceof Error ? err.message : 'Could not load forwarding settings',
        'error'
      );
    } finally {
      setLoading(false);
    }
  }, [userEmail, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (settings.isEnabled) {
      const destination = settings.destination.trim();
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(destination)) {
        onNotify('Enter a valid destination email address', 'error');
        return;
      }
      if (destination.toLowerCase() === userEmail.toLowerCase()) {
        onNotify('You cannot forward mail to your own address', 'error');
        return;
      }
    }
    setSaving(true);
    try {
      const saved = await saveForwardingSettings(userEmail, settings);
      setSettings(saved);
      onNotify(
        saved.isEnabled
          ? `Forwarding is on. New mail will also go to ${saved.destination}.`
          : 'Forwarding is off',
        'success'
      );
    } catch (err) {
      onNotify(
        err instanceof Error ? err.message : 'Could not save forwarding settings',
        'error'
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="w-full max-w-md space-y-6">
      <div>
        <div className="flex items-center gap-2">
          <CornerUpRight aria-hidden="true" className="h-5 w-5 text-[var(--text-secondary)]" />
          <h3 className="text-base font-semibold text-[var(--text)]">Forwarding</h3>
        </div>
        <p className="mt-1 text-[13px] leading-relaxed text-[var(--text-secondary)]">
          Automatically send a copy of new incoming mail to another address. The
          change takes effect as soon as you save.
        </p>
      </div>

      {loading ? (
        <p className="flex items-center gap-2 text-[13px] text-[var(--text-secondary)]">
          <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin" />
          Loading…
        </p>
      ) : loadFailed ? (
        <div className="space-y-2">
          <p className="text-[13px] text-[var(--danger-text)]">
            Forwarding settings could not be loaded.
          </p>
          <button
            type="button"
            onClick={() => void load()}
            className="h-9 rounded-lg border border-[var(--border)] px-3 text-[13px] font-medium text-[var(--text)] transition-colors hover:bg-[var(--surface-muted)]"
          >
            Try again
          </button>
        </div>
      ) : (
        <form onSubmit={handleSubmit} className="space-y-4">
          <div className="space-y-4 rounded-xl border border-[var(--border)] bg-[var(--surface)] p-4">
            <label className="flex cursor-pointer items-start gap-3">
              <input
                type="checkbox"
                checked={settings.isEnabled}
                onChange={(e) =>
                  setSettings({ ...settings, isEnabled: e.target.checked })
                }
                className="checkbox checkbox-sm checkbox-primary mt-0.5"
              />
              <span>
                <span className="block text-[13px] font-semibold text-[var(--text)]">
                  Forward incoming mail
                </span>
                <span className="block text-[13px] text-[var(--text-secondary)]">
                  Every new message is sent on to the address below.
                </span>
              </span>
            </label>

            <label className={labelClass}>
              Forward to
              <input
                type="email"
                disabled={!settings.isEnabled}
                placeholder="name@example.com"
                value={settings.destination}
                onChange={(e) =>
                  setSettings({ ...settings, destination: e.target.value })
                }
                className={inputClass}
              />
            </label>

            <label
              className={`flex items-start gap-3 ${
                settings.isEnabled ? 'cursor-pointer' : 'pointer-events-none opacity-50'
              }`}
            >
              <input
                type="checkbox"
                disabled={!settings.isEnabled}
                checked={settings.keepCopy}
                onChange={(e) =>
                  setSettings({ ...settings, keepCopy: e.target.checked })
                }
                className="checkbox checkbox-sm checkbox-primary mt-0.5"
              />
              <span>
                <span className="block text-[13px] font-medium text-[var(--text)]">
                  Keep a copy in this mailbox
                </span>
                <span className="block text-[13px] text-[var(--text-secondary)]">
                  When off, forwarded mail does not stay in your inbox.
                </span>
              </span>
            </label>
          </div>

          <button
            type="submit"
            disabled={saving}
            className="flex h-10 items-center gap-1.5 rounded-lg bg-[var(--primary)] px-4 text-[13px] font-medium text-[var(--primary-text)] transition-colors hover:bg-[var(--primary-hover)] disabled:opacity-60"
          >
            {saving ? (
              <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin" />
            ) : (
              <Save aria-hidden="true" className="h-4 w-4" />
            )}
            {saving ? 'Saving…' : 'Save forwarding'}
          </button>
        </form>
      )}
    </div>
  );
};
