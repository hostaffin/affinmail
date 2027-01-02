import React, { useCallback, useEffect, useState } from 'react';
import {
  Calendar,
  Filter,
  KeyRound,
  Loader2,
  Plus,
  Save,
  Trash2,
  Upload,
  User,
  Zap,
  Bot,
  Globe,
  CornerUpRight,
  Smartphone,
  Mail,
  Activity,
  Shield,
  Eye,
  EyeOff,
} from 'lucide-react';
import { ConfirmDialog } from './ConfirmDialog';
import {
  buildVacationSieve,
  changePassword,
  deleteSieveScript,
  getIdentity,
  getSieveScript,
  getVacation,
  listSieveScripts,
  saveSieveScript,
  setActiveSieveScript,
  setVacation,
  updateIdentity,
  VacationSettings,
} from '../lib/collab';
import { AiMcpSettings } from './settings/AiMcpSettings';
import { ForwardingSettings } from './settings/ForwardingSettings';
import { AppPasswordsSettings } from './settings/AppPasswordsSettings';
import { ClientConfigSettings } from './settings/ClientConfigSettings';
import { SpamSettings } from './settings/SpamSettings';

interface SettingsViewProps {
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
  userEmail: string;
  onOpenImport?: () => void;
  /** Section from the URL (/settings/<section>). */
  activeSection?: string;
  /** Called when a section is picked, so the URL can follow. */
  onSelectSection?: (section: Section) => void;
}

export type Section =
  | 'profile'
  | 'password'
  | 'filters'
  | 'vacation'
  | 'forwarding'
  | 'spam'
  | 'app_passwords'
  | 'client_setup'
  | 'ai_mcp';

const VALID_SECTIONS = new Set<Section>([
  'profile',
  'password',
  'filters',
  'vacation',
  'forwarding',
  'spam',
  'app_passwords',
  'client_setup',
  'ai_mcp',
]);

const NEW_SCRIPT = `require ["fileinto"];\n\n# Example: file invoices into a folder\n# if header :contains "subject" "invoice" {\n#     fileinto "Invoices";\n# }\n`;

export const SettingsView: React.FC<SettingsViewProps> = ({ onNotify, userEmail, onOpenImport, activeSection, onSelectSection }) => {
  const [section, setSection] = useState<Section>(() =>
    activeSection && VALID_SECTIONS.has(activeSection as Section) ? (activeSection as Section) : 'profile'
  );

  // Follow the URL when Back/Forward or a deep-link changes the section.
  useEffect(() => {
    if (activeSection && VALID_SECTIONS.has(activeSection as Section)) {
      setSection(activeSection as Section);
    } else if (activeSection === undefined) {
      setSection('profile');
    }
  }, [activeSection]);

  const selectSection = (next: Section) => {
    if (onSelectSection) onSelectSection(next);
    else setSection(next);
  };

  // Profile
  const [displayName, setDisplayName] = useState('');
  const [identityEmail, setIdentityEmail] = useState(userEmail);
  const [replyTo, setReplyTo] = useState('');
  const [signature, setSignature] = useState('');
  const [language, setLanguage] = useState('en');
  const [timezone, setTimezone] = useState(() => Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC');
  const [savingName, setSavingName] = useState(false);
  const [savedProfile, setSavedProfile] = useState('');

  // Password
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [savingPassword, setSavingPassword] = useState(false);
  const [showPasswords, setShowPasswords] = useState(false);

  // Filters
  const [scripts, setScripts] = useState<{ id: string; name: string; isActive: boolean }[]>([]);
  const [scriptId, setScriptId] = useState<string | null>(null);
  const [scriptName, setScriptName] = useState('filter');
  const [scriptBody, setScriptBody] = useState(NEW_SCRIPT);
  const [savingScript, setSavingScript] = useState(false);
  const [confirmDeleteScriptId, setConfirmDeleteScriptId] = useState<string | null>(null);
  const [ruleFrom, setRuleFrom] = useState('');
  const [ruleSubject, setRuleSubject] = useState('');
  const [ruleFolder, setRuleFolder] = useState('');

  // Vacation
  const [vacation, setVacationState] = useState<VacationSettings>({ isEnabled: false });
  const [savingVacation, setSavingVacation] = useState(false);

  const loadFunctions = useCallback(async () => {
    try {
      const identity = await getIdentity();
      if (identity) {
        setDisplayName(identity.name);
        setReplyTo(identity.replyTo);
        setSignature(identity.signature);
        setLanguage(identity.language);
        setTimezone(identity.timezone);
        setSavedProfile(JSON.stringify([identity.name, identity.replyTo, identity.signature, identity.language, identity.timezone]));
        setIdentityEmail(identity.email || userEmail);
      }
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not load profile', 'error');
    }
    try {
      setScripts(await listSieveScripts());
    } catch {
      setScripts([]);
    }
    try {
      setVacationState(await getVacation());
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not load vacation responder', 'error');
    }
  }, [onNotify, userEmail]);

  useEffect(() => {
    loadFunctions();
  }, [loadFunctions]);

  const saveName = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingName(true);
    try {
      const profile = { name: displayName.trim(), replyTo: replyTo.trim(), signature: signature.trim(), language, timezone };
      await updateIdentity(profile);
      setSavedProfile(JSON.stringify([profile.name, profile.replyTo, profile.signature, profile.language, profile.timezone]));
      onNotify('Profile updated', 'success');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not update profile', 'error');
    } finally {
      setSavingName(false);
    }
  };

  const savePassword = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!currentPassword.trim()) {
      onNotify('Enter your current password', 'error');
      return;
    }
    if (newPassword.length < 8) {
      onNotify('New password must be at least 8 characters', 'error');
      return;
    }
    if (newPassword !== confirmPassword) {
      onNotify('New passwords do not match', 'error');
      return;
    }
    setSavingPassword(true);
    try {
      await changePassword(newPassword);
      onNotify('Password changed', 'success');
      setCurrentPassword('');
      setNewPassword('');
      setConfirmPassword('');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Password change failed', 'error');
    } finally {
      setSavingPassword(false);
    }
  };

  const openScript = async (id: string) => {
    try {
      const content = await getSieveScript(id);
      const meta = scripts.find((s) => s.id === id);
      setScriptId(id);
      setScriptName(meta?.name ?? 'script');
      setScriptBody(content);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not load filter', 'error');
    }
  };

  const saveScript = async () => {
    if (!scriptName.trim()) {
      onNotify('Filter needs a name', 'error');
      return;
    }
    setSavingScript(true);
    try {
      const id = await saveSieveScript(scriptName.trim(), scriptBody, scriptId ?? undefined);
      setScriptId(id);
      setScripts(await listSieveScripts());
      onNotify('Filter saved', 'success');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not save filter', 'error');
    } finally {
      setSavingScript(false);
    }
  };

  const activateScript = async (id: string) => {
    try {
      await setActiveSieveScript(id);
      setScripts(await listSieveScripts());
      onNotify('Filter activated', 'success');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not activate filter', 'error');
    }
  };

  const removeScript = async (id: string) => {
    setConfirmDeleteScriptId(id);
  };

  const doRemoveScript = async (id: string) => {
    try {
      await deleteSieveScript(id);
      if (scriptId === id) {
        setScriptId(null);
        setScriptName('filter');
        setScriptBody(NEW_SCRIPT);
      }
      setScripts(await listSieveScripts());
      onNotify('Filter deleted', 'info');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not delete filter', 'error');
    }
  };

  const saveVacation = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingVacation(true);
    try {
      await setVacation(vacation);
      // Mirrored Sieve script: best effort, VacationResponse alone is enough when Sieve is read-only.
      if (vacation.isEnabled) {
        try {
          const name = 'affinmail-vacation';
          const existing = scripts.find((s) => s.name === name);
          await saveSieveScript(name, buildVacationSieve(vacation), existing?.id);
          setScripts(await listSieveScripts());
        } catch {
          onNotify('Vacation saved; Sieve mirror script could not be written', 'info');
        }
      }
      onNotify(vacation.isEnabled ? 'Vacation responder enabled' : 'Vacation responder disabled', 'success');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not save vacation responder', 'error');
    } finally {
      setSavingVacation(false);
    }
  };

  const sections: { id: Section; label: string; icon: React.ComponentType<{ className?: string }> }[] = [
    { id: 'profile', label: 'Profile', icon: User },
    { id: 'password', label: 'Password', icon: KeyRound },
    { id: 'filters', label: 'Filters', icon: Filter },
    { id: 'vacation', label: 'Vacation responder', icon: Calendar },
    { id: 'forwarding', label: 'Email forwarding', icon: CornerUpRight },
    { id: 'spam', label: 'Spam', icon: Shield },
    { id: 'app_passwords', label: 'App passwords', icon: Smartphone },
    { id: 'client_setup', label: 'Client setup', icon: Mail },
    { id: 'ai_mcp', label: 'AI & MCP integration', icon: Bot },
  ];

  const inputClass =
    'mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]';
  const labelClass = 'block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]';

  return (
    <div className="flex-1 flex flex-col md:flex-row min-h-0 min-w-0 bg-[var(--surface)] dark:bg-[var(--surface)]">
      <nav className="shrink-0 border-b md:border-b-0 md:border-r border-[var(--border)] dark:border-[var(--border)] p-2 md:w-56 flex md:flex-col flex-wrap md:flex-nowrap gap-0.5">
        <h2 className="px-3 py-2 text-xl font-semibold shrink-0 text-[var(--text)] dark:text-[var(--text)]">Settings</h2>
        {sections.map((s) => {
          const Icon = s.icon;
          return (
            <button
              key={s.id}
              onClick={() => selectSection(s.id)}
              className={`shrink-0 flex items-center gap-2.5 px-3 h-10 md:h-9 rounded-lg text-xs font-medium transition-colors whitespace-nowrap ${
                section === s.id
                  ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                  : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5'
              }`}
            >
              <Icon aria-hidden="true" className="w-4 h-4 stroke-[1.5] shrink-0" />
              <span className="truncate">{s.label}</span>
            </button>
          );
        })}
        {onOpenImport && (
          <button
            onClick={onOpenImport}
            className="shrink-0 flex items-center gap-2.5 px-3 h-10 md:h-9 rounded-lg text-xs font-medium transition-colors text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 whitespace-nowrap"
          >
            <Upload aria-hidden="true" className="w-4 h-4 stroke-[1.5] shrink-0" />
            <span className="truncate">Import mail</span>
          </button>
        )}
      </nav>

      <div className="flex-1 min-w-0 overflow-y-auto p-4 sm:p-5">
        {section === 'profile' && (
          <form onSubmit={saveName} className="max-w-md w-full space-y-3">
            <h3 className="text-base font-semibold text-[var(--text)]">Profile</h3>
            <label className={labelClass}>
              Display name
              <input value={displayName} onChange={(e) => setDisplayName(e.target.value)} placeholder="Your name" autoComplete="name" className={inputClass} />
              <span className="mt-1 block text-[11px] font-normal text-[var(--text-muted)]">Shown to people who receive your mail. Leave blank to show only your email address.</span>
            </label>
            <label className={labelClass}>
              Email
              <input value={identityEmail} readOnly aria-describedby="profile-email-hint" className={`${inputClass} opacity-70`} />
              <span id="profile-email-hint" className="mt-1 block text-[11px] font-normal text-[var(--text-muted)]">Your email address cannot be changed here.</span>
            </label>
            <label className={labelClass}>
              Reply-to address (optional)
              <input type="email" value={replyTo} onChange={(e) => setReplyTo(e.target.value)} placeholder={identityEmail} autoComplete="email" className={inputClass} />
            </label>
            <label className={labelClass}>
              Signature
              <textarea value={signature} onChange={(e) => setSignature(e.target.value)} rows={4} placeholder="Best regards" className="mt-1 w-full rounded-lg border border-[var(--border)] bg-transparent px-3 py-2 text-sm text-[var(--text)] outline-none focus:border-[var(--primary)]" />
              <span className="mt-1 block text-[11px] font-normal text-[var(--text-muted)]">Added to the end of messages you send.</span>
            </label>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className={labelClass}>
                Language
                <select value={language} onChange={(e) => setLanguage(e.target.value)} className={inputClass}>
                  <option value="en">English</option>
                  <option value="bn">বাংলা</option>
                </select>
              </label>
              <label className={labelClass}>
                Time zone
                <select value={timezone} onChange={(e) => setTimezone(e.target.value)} className={inputClass}>
                  {(((Intl as unknown as { supportedValuesOf?: (key: string) => string[] }).supportedValuesOf?.('timeZone')) ?? [timezone]).map((zone: string) => (
                    <option key={zone} value={zone}>{zone.split("_").join(" ")}</option>
                  ))}
                </select>
              </label>
            </div>
            <button
              type="submit"
              disabled={savingName || JSON.stringify([displayName.trim(), replyTo.trim(), signature.trim(), language, timezone]) === savedProfile}
              className="h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] transition-colors text-[var(--primary-text)] text-[13px] font-medium disabled:opacity-60"
            >
              {savingName ? 'Saving…' : 'Save changes'}
            </button>
          </form>
        )}

        {section === 'password' && (
          <form onSubmit={savePassword} className="max-w-md w-full space-y-3">
            <h3 className="text-base font-semibold text-[var(--text)] dark:text-[var(--text)]">Change password</h3>
            <label className={labelClass}>
              Current password
              <input
                type={showPasswords ? 'text' : 'password'}
                autoComplete="current-password"
                value={currentPassword}
                onChange={(e) => setCurrentPassword(e.target.value)}
                className={inputClass}
              />
            </label>
            <label className={labelClass}>
              New password
              <input
                type={showPasswords ? 'text' : 'password'}
                autoComplete="new-password"
                value={newPassword}
                onChange={(e) => setNewPassword(e.target.value)}
                className={inputClass}
              />
            </label>
            <label className={labelClass}>
              Confirm new password
              <input
                type={showPasswords ? 'text' : 'password'}
                autoComplete="new-password"
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
                className={inputClass}
              />
            </label>
            <button type="button" onClick={() => setShowPasswords(!showPasswords)} aria-pressed={showPasswords} className="flex h-9 items-center gap-1.5 rounded-lg px-2 text-[13px] font-medium text-[var(--text-secondary)] hover:bg-[var(--surface-muted)]">
              {showPasswords ? <EyeOff aria-hidden="true" className="h-4 w-4" /> : <Eye aria-hidden="true" className="h-4 w-4" />}
              {showPasswords ? 'Hide passwords' : 'Show passwords'}
            </button>
            <p className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
              Use at least 10 characters. A longer phrase you can remember is stronger than a short complex password.
            </p>
            <button
              type="submit"
              disabled={savingPassword}
              className="h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] transition-colors text-[var(--primary-text)] text-[13px] font-medium disabled:opacity-60"
            >
              {savingPassword ? 'Updating…' : 'Update password'}
            </button>
          </form>
        )}

        {section === 'filters' && (
          <div className="max-w-2xl w-full space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-base font-semibold text-[var(--text)] dark:text-[var(--text)]">Filters</h3>
              <button
                onClick={() => {
                  setScriptId(null);
                  setScriptName('filter');
                  setScriptBody(NEW_SCRIPT);
                }}
                className="flex items-center gap-1 h-10 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]"
              >
                <Plus aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
                New filter
              </button>
            </div>

            {scripts.length > 0 && (
              <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)]">
                {scripts.map((script) => (
                  <div key={script.id} className="flex items-center justify-between gap-2 px-3 py-2">
                    <button onClick={() => openScript(script.id)} className="flex items-center gap-2 min-w-0 text-left">
                      <Filter aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5] text-[var(--text-secondary)] dark:text-[var(--text-muted)] shrink-0" />
                      <span className="text-xs font-medium text-[var(--text)] dark:text-[var(--text)] truncate">{script.name}</span>
                      {script.isActive && (
                        <span className="text-xs text-[var(--success-text)] dark:text-[var(--success)] flex items-center gap-1">
                          <span className="w-1.5 h-1.5 rounded-full bg-[var(--success-text)] dark:bg-[var(--success)]" />
                          Active
                        </span>
                      )}
                    </button>
                    <div className="flex items-center gap-1 shrink-0">
                      {!script.isActive && (
                        <button
                          onClick={() => activateScript(script.id)}
                          className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center rounded-md text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 transition-colors"
                          title="Activate" aria-label="Activate"
                        >
                          <Zap aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                        </button>
                      )}
                      <button
                        onClick={() => removeScript(script.id)}
                        className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center rounded-md text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-red-50 dark:hover:bg-red-900/20 hover:text-red-600 dark:hover:text-red-400 transition-colors"
                        title="Delete" aria-label="Delete"
                      >
                        <Trash2 className="w-3.5 h-3.5 stroke-[1.5]" />
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}

            <p className="text-xs leading-relaxed text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
              Filters move matching mail into a folder automatically. Use the simple rule builder below, or edit the advanced source if you know it.
            </p>
            <div className="rounded-xl border border-[var(--border)] p-4 space-y-3">
              <h4 className="text-base font-semibold text-[var(--text)]">Simple rule builder</h4>
              <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                <label className={labelClass}>From contains<input value={ruleFrom} onChange={(e) => setRuleFrom(e.target.value)} placeholder="example.com" className={inputClass} /></label>
                <label className={labelClass}>Subject contains<input value={ruleSubject} onChange={(e) => setRuleSubject(e.target.value)} placeholder="invoice" className={inputClass} /></label>
                <label className={labelClass}>Move to folder<input value={ruleFolder} onChange={(e) => setRuleFolder(e.target.value)} placeholder="Invoices" className={inputClass} /></label>
              </div>
              <button type="button" className="h-9 px-3 rounded-lg border border-[var(--border)] text-[13px] font-medium text-[var(--text)] hover:bg-[var(--surface-muted)]" onClick={() => {
                const esc = (v: string) => v.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
                const conds: string[] = [];
                if (ruleFrom.trim()) conds.push(`header :contains "from" "${esc(ruleFrom.trim())}"`);
                if (ruleSubject.trim()) conds.push(`header :contains "subject" "${esc(ruleSubject.trim())}"`);
                if (!conds.length || !ruleFolder.trim()) { onNotify('Add a From or Subject match and a folder name', 'error'); return; }
                const block = `if ${conds.length > 1 ? `allof (${conds.join(', ')})` : conds[0]} {\n    fileinto "${esc(ruleFolder.trim())}";\n}\n`;
                setScriptBody((prev) => (prev.includes('require') ? prev : 'require ["fileinto"];\n\n' + prev) + '\n' + block);
                onNotify('Rule added below — save the filter to apply it', 'success');
              }}>Add rule</button>
            </div>
            <label className={labelClass}>
              Filter name
              <input value={scriptName} onChange={(e) => setScriptName(e.target.value)} className={inputClass} />
            </label>
            <label className={labelClass}>
              Advanced filter source
              <textarea
                value={scriptBody}
                onChange={(e) => setScriptBody(e.target.value)}
                rows={12}
                spellCheck={false}
                className="mt-1 w-full px-3 py-2 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-[var(--canvas)] dark:bg-[var(--canvas)] font-mono text-xs leading-relaxed text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)] resize-y"
              />
            </label>
            <button
              onClick={saveScript}
              disabled={savingScript}
              className="flex items-center gap-1.5 h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] transition-colors text-[var(--primary-text)] text-[13px] font-medium disabled:opacity-60"
            >
              {savingScript ? <Loader2 className="w-3.5 h-3.5 stroke-[1.5] animate-spin" /> : <Save aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />}
              {scriptId ? 'Save filter' : 'Create filter'}
            </button>
          </div>
        )}

        {section === 'vacation' && (
          <form onSubmit={saveVacation} className="max-w-md w-full space-y-4">
            <div>
              <h3 className="text-base font-semibold text-[var(--text)] dark:text-[var(--text)]">Vacation responder</h3>
              <p className="mt-0.5 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                Send automated responses to incoming emails while you are away from the office.
              </p>
            </div>

            <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-4 bg-[var(--surface)] dark:bg-[var(--surface)]">
              <label className="flex items-start gap-3 cursor-pointer">
                <input
                  type="checkbox"
                  checked={vacation.isEnabled}
                  onChange={(e) => setVacationState({ ...vacation, isEnabled: e.target.checked })}
                  className="checkbox checkbox-sm checkbox-primary mt-0.5"
                />
                <div>
                  <span className="text-xs font-semibold text-[var(--text)] dark:text-[var(--text)]">
                    Enable out-of-office replies
                  </span>
                  <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                    When active, AffinMail replies automatically to each unique sender.
                  </p>
                </div>
              </label>

              <label className={labelClass}>
                Subject
                <input
                  value={vacation.subject ?? ''}
                  onChange={(e) => setVacationState({ ...vacation, subject: e.target.value })}
                  placeholder="e.g. Out of office: On leave until next week"
                  className={inputClass}
                />
              </label>

              <label className={labelClass}>
                Message
                <textarea
                  value={vacation.textBody ?? ''}
                  onChange={(e) => setVacationState({ ...vacation, textBody: e.target.value })}
                  placeholder="Thank you for your message. I am currently out of the office with limited access to email..."
                  rows={6}
                  className="mt-1 w-full px-3 py-2 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)] resize-none"
                />
              </label>

              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <label className={labelClass}>
                  Start date (optional)
                  <input
                    type="date"
                    value={vacation.fromDate?.slice(0, 10) ?? ''}
                    onChange={(e) => setVacationState({ ...vacation, fromDate: e.target.value || undefined })}
                    className={`${inputClass} [color-scheme:light] dark:[color-scheme:dark]`}
                  />
                </label>
                <label className={labelClass}>
                  End date (optional)
                  <input
                    type="date"
                    value={vacation.toDate?.slice(0, 10) ?? ''}
                    onChange={(e) => setVacationState({ ...vacation, toDate: e.target.value || undefined })}
                    className={inputClass}
                  />
                </label>
              </div>
            </div>

            <button
              type="submit"
              disabled={savingVacation}
              className="h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] transition-colors text-[var(--primary-text)] text-[13px] font-medium disabled:opacity-60 flex items-center gap-1.5"
            >
              {savingVacation ? <Loader2 className="w-4 h-4 animate-spin" /> : <Save aria-hidden="true" className="w-4 h-4" />}
              {savingVacation ? 'Saving…' : 'Save vacation responder'}
            </button>
          </form>
        )}

        {section === 'forwarding' && <ForwardingSettings userEmail={userEmail} onNotify={onNotify} />}

        {section === 'spam' && <SpamSettings userEmail={userEmail} onNotify={onNotify} />}

        {section === 'app_passwords' && <AppPasswordsSettings userEmail={userEmail} onNotify={onNotify} />}

        {section === 'client_setup' && <ClientConfigSettings userEmail={userEmail} onNotify={onNotify} />}



        {section === 'ai_mcp' && <AiMcpSettings userEmail={userEmail} onNotify={onNotify} />}

      </div>

      <ConfirmDialog
        open={confirmDeleteScriptId !== null}
        message="Delete this filter?"
        actionText="Delete"
        onConfirm={async () => {
          const id = confirmDeleteScriptId;
          setConfirmDeleteScriptId(null);
          if (!id) return;
          await doRemoveScript(id);
        }}
        onCancel={() => setConfirmDeleteScriptId(null)}
      />
    </div>
  );
};
