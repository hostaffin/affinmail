import React, { useCallback, useEffect, useState } from 'react';
import { Shield, Save, Loader2, AlertCircle } from 'lucide-react';
import {
  getSpamPrefs,
  saveSpamPrefs,
  resolveMailboxId,
  parseAddressList,
  formatAddressList,
  validateSpamPrefs,
  type SpamPrefsPayload,
} from '../../lib/spamPrefs';

interface SpamSettingsProps {
  userEmail: string;
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
}

interface FormState {
  enabled: boolean;
  reject: string;
  header: string;
  greylist: string;
  whitelist: string;
  blacklist: string;
}

const EMPTY_FORM: FormState = {
  enabled: true,
  reject: '',
  header: '',
  greylist: '',
  whitelist: '',
  blacklist: '',
};

function thresholdToInput(value: number | null): string {
  return value === null || value === undefined ? '' : String(value);
}

function inputToThreshold(value: string): number | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const num = Number(trimmed);
  return Number.isFinite(num) ? num : null;
}

export const SpamSettings: React.FC<SpamSettingsProps> = ({ userEmail, onNotify }) => {
  const [mailboxId, setMailboxId] = useState<string | null>(null);
  const [form, setForm] = useState<FormState>(EMPTY_FORM);
  const [loading, setLoading] = useState(true);
  const [loadFailed, setLoadFailed] = useState(false);
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const id = await resolveMailboxId(userEmail);
      setMailboxId(id);
      const prefs = await getSpamPrefs(id);
      setForm({
        enabled: prefs.enabled,
        reject: thresholdToInput(prefs.reject_threshold),
        header: thresholdToInput(prefs.header_threshold),
        greylist: thresholdToInput(prefs.greylist_threshold),
        whitelist: formatAddressList(prefs.whitelist ?? []),
        blacklist: formatAddressList(prefs.blacklist ?? []),
      });
      setLoadFailed(false);
    } catch (err) {
      setLoadFailed(true);
      onNotify(err instanceof Error ? err.message : 'Could not load spam settings', 'error');
    } finally {
      setLoading(false);
    }
  }, [userEmail, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!mailboxId) {
      onNotify('Spam settings are not available yet', 'error');
      return;
    }

    const payload: SpamPrefsPayload = {
      enabled: form.enabled,
      reject_threshold: inputToThreshold(form.reject),
      header_threshold: inputToThreshold(form.header),
      greylist_threshold: inputToThreshold(form.greylist),
      whitelist: parseAddressList(form.whitelist),
      blacklist: parseAddressList(form.blacklist),
    };

    const invalid = validateSpamPrefs(payload);
    if (invalid) {
      onNotify(invalid, 'error');
      return;
    }

    setSaving(true);
    try {
      await saveSpamPrefs(mailboxId, payload);
      onNotify('Spam settings saved', 'success');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not save spam settings', 'error');
    } finally {
      setSaving(false);
    }
  };

  const inputClass =
    'mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)] disabled:opacity-50';
  const labelClass = 'block text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]';
  const cardClass =
    'rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-4 bg-[var(--surface)] dark:bg-[var(--surface)]';

  if (loading) {
    return (
      <div className="max-w-md w-full flex items-center gap-2 py-6 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
        <Loader2 className="w-4 h-4 animate-spin" />
        Loading spam settings…
      </div>
    );
  }

  return (
    <div className="max-w-md w-full space-y-5">
      <div>
        <div className="flex items-center gap-2">
          <Shield aria-hidden="true" className="w-5 h-5 text-[var(--accent)]" />
          <h3 className="text-base font-semibold text-[var(--text)] dark:text-[var(--text)]">Spam filtering</h3>
        </div>
        <p className="mt-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
          Tune how incoming mail to <span className="font-medium">{userEmail}</span> is scored, tagged
          and blocked. Changes are enforced by the mail server.
        </p>
      </div>

      {loadFailed && (
        <div className="rounded-lg bg-red-50 dark:bg-red-900/20 border border-red-200 dark:border-red-900/40 p-3 text-xs text-red-600 dark:text-red-400 flex items-start gap-2">
          <AlertCircle aria-hidden="true" className="w-4 h-4 shrink-0 mt-0.5" />
          <span className="flex items-center gap-2">
            Could not load saved spam settings.
            <button type="button" onClick={() => void load()} className="underline font-medium">
              Retry
            </button>
          </span>
        </div>
      )}

      <form onSubmit={handleSubmit} className="space-y-4" aria-busy={saving}>
        <fieldset disabled={loadFailed || saving} className="space-y-4 disabled:opacity-60">
        <div className={cardClass}>
          <label className="flex items-start gap-3 cursor-pointer">
            <input
              type="checkbox"
              checked={form.enabled}
              onChange={(e) => setForm({ ...form, enabled: e.target.checked })}
              className="checkbox checkbox-sm checkbox-primary mt-0.5"
            />
            <div>
              <span className="text-xs font-semibold text-[var(--text)] dark:text-[var(--text)]">
                Enable spam filtering for this mailbox
              </span>
              <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                When off, no reject, tagging or greylist actions apply to your mail.
              </p>
            </div>
          </label>

          <div>
            <span className="block text-xs font-medium text-[var(--text-secondary)]">Protection level</span>
            <div className="mt-1.5 flex flex-wrap gap-2" role="group" aria-label="Spam protection level">
              {([
                { label: 'Relaxed', reject: '20', header: '10', greylist: '8', hint: 'Fewer false positives' },
                { label: 'Standard', reject: '', header: '', greylist: '', hint: 'Server defaults' },
                { label: 'Strict', reject: '8', header: '4', greylist: '3', hint: 'Blocks more spam' },
              ] as const).map((preset) => {
                const active = form.reject === preset.reject && form.header === preset.header && form.greylist === preset.greylist;
                return (
                  <button key={preset.label} type="button" disabled={!form.enabled} aria-pressed={active}
                    onClick={() => setForm({ ...form, reject: preset.reject, header: preset.header, greylist: preset.greylist })}
                    className={`h-10 rounded-lg border px-3 text-[13px] font-medium transition-colors disabled:opacity-50 ${active ? 'border-[var(--primary)] bg-[var(--accent-soft)] text-[var(--text)]' : 'border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--surface-muted)]'}`}>
                    {preset.label} <span className="font-normal text-[var(--text-muted)]">· {preset.hint}</span>
                  </button>
                );
              })}
            </div>
            <p className="mt-1.5 text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Pick a level, or fine-tune the scores below.</p>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            <label className={labelClass}>
              Reject at score
              <input
                type="number"
                min={0}
                max={1000}
                step="0.1"
                disabled={!form.enabled}
                placeholder="Default"
                value={form.reject}
                onChange={(e) => setForm({ ...form, reject: e.target.value })}
                className={inputClass}
              />
            </label>
            <label className={labelClass}>
              Tag at score
              <input
                type="number"
                min={0}
                max={1000}
                step="0.1"
                disabled={!form.enabled}
                placeholder="Default"
                value={form.header}
                onChange={(e) => setForm({ ...form, header: e.target.value })}
                className={inputClass}
              />
            </label>
            <label className={labelClass}>
              Greylist at score
              <input
                type="number"
                min={0}
                max={1000}
                step="0.1"
                disabled={!form.enabled}
                placeholder="Default"
                value={form.greylist}
                onChange={(e) => setForm({ ...form, greylist: e.target.value })}
                className={inputClass}
              />
            </label>
          </div>
          <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
            Score thresholds use the spam score scale (0–1000). Leave a field empty to use the server
            default.
          </p>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className={labelClass}>
              Allowlist — always deliver
              <textarea
                rows={4}
                disabled={!form.enabled}
                placeholder="friend@example.com"
                value={form.whitelist}
                onChange={(e) => setForm({ ...form, whitelist: e.target.value })}
                className={`${inputClass} h-auto py-2 resize-y text-xs`}
              />
            </label>
            <label className={labelClass}>
              Blocklist — always block
              <textarea
                rows={4}
                disabled={!form.enabled}
                placeholder="spammer@example.com"
                value={form.blacklist}
                onChange={(e) => setForm({ ...form, blacklist: e.target.value })}
                className={`${inputClass} h-auto py-2 resize-y text-xs`}
              />
            </label>
          </div>
          <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
            One address per line (or comma-separated). Up to 100 entries per list.
          </p>
        </div>

        <button
          type="submit"
          disabled={saving || !mailboxId}
          className="h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium flex items-center gap-1.5 transition-colors disabled:opacity-60"
        >
          {saving ? <Loader2 className="w-4 h-4 animate-spin" /> : <Save aria-hidden="true" className="w-4 h-4" />}
          {saving ? 'Saving…' : 'Save spam settings'}
        </button>
        </fieldset>
      </form>
    </div>
  );
};
