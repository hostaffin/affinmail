import React, { useCallback, useEffect, useState } from 'react';
import { Bot, Check, Copy, Info, Loader2, Plus, Trash2 } from 'lucide-react';
import {
  McpScope,
  McpToken,
  createMcpToken,
  listMcpTokens,
  revokeMcpToken,
} from '../../lib/clientSelfService';
import { ConfirmDialog } from '../ConfirmDialog';

interface AiMcpSettingsProps {
  userEmail: string;
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
}

const inputClass =
  'mt-1.5 w-full h-10 px-3 rounded-lg border border-[var(--border)] bg-[var(--surface)] text-sm text-[var(--text)] outline-none transition-colors focus:border-[var(--primary)]';
const labelClass = 'block text-[13px] font-medium text-[var(--text-secondary)]';

const SCOPE_LABELS: Record<McpScope, { title: string; detail: string }> = {
  'mcp:read': { title: 'Read mail', detail: 'Search and read messages' },
  'mcp:write': { title: 'Write', detail: 'Draft and organise messages' },
  'mcp:send': { title: 'Send mail', detail: 'Send messages as you' },
};

export const AiMcpSettings: React.FC<AiMcpSettingsProps> = ({ userEmail, onNotify }) => {
  const [tokens, setTokens] = useState<McpToken[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadFailed, setLoadFailed] = useState(false);
  const [tokenName, setTokenName] = useState('');
  const [scopes, setScopes] = useState<Record<McpScope, boolean>>({
    'mcp:read': true,
    'mcp:write': false,
    'mcp:send': false,
  });
  const [creating, setCreating] = useState(false);
  const [createdSecret, setCreatedSecret] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [confirmRevokeId, setConfirmRevokeId] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setTokens(await listMcpTokens(userEmail));
      setLoadFailed(false);
    } catch (err) {
      setLoadFailed(true);
      onNotify(err instanceof Error ? err.message : 'Could not load AI tokens', 'error');
    } finally {
      setLoading(false);
    }
  }, [userEmail, onNotify]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleGenerate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!tokenName.trim()) {
      onNotify('Enter a name for the token, for example "Claude Desktop"', 'error');
      return;
    }
    const selected = (Object.keys(scopes) as McpScope[]).filter((s) => scopes[s]);
    if (selected.length === 0) {
      onNotify('Select at least one permission', 'error');
      return;
    }
    setCreating(true);
    try {
      const { token, rawSecret } = await createMcpToken(
        userEmail,
        tokenName.trim(),
        selected
      );
      setTokens((prev) => [token, ...prev]);
      setCreatedSecret(rawSecret);
      setTokenName('');
      onNotify('AI token created', 'success');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not create token', 'error');
    } finally {
      setCreating(false);
    }
  };

  const doRevoke = async (id: string) => {
    try {
      await revokeMcpToken(userEmail, id);
      setTokens((prev) => prev.filter((t) => t.id !== id));
      onNotify('AI token revoked', 'info');
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not revoke token', 'error');
    }
  };

  const copySecret = async () => {
    if (!createdSecret) return;
    try {
      await navigator.clipboard.writeText(createdSecret);
      setCopied(true);
      onNotify('Token copied', 'success');
      setTimeout(() => setCopied(false), 2500);
    } catch {
      onNotify('Could not copy. Select the token and copy it manually.', 'error');
    }
  };

  return (
    <div className="w-full max-w-2xl space-y-6">
      <div>
        <div className="flex items-center gap-2">
          <Bot aria-hidden="true" className="h-5 w-5 text-[var(--text-secondary)]" />
          <h3 className="text-base font-semibold text-[var(--text)]">AI access tokens</h3>
        </div>
        <p className="mt-1 text-[13px] leading-relaxed text-[var(--text-secondary)]">
          Tokens let an AI assistant work with your mailbox through MCP, limited to
          the permissions you choose. Only a hash of each token is stored.
        </p>
      </div>

      <div className="flex items-start gap-2 rounded-xl border border-[var(--border)] bg-[var(--surface-muted)] p-4">
        <Info aria-hidden="true" className="mt-0.5 h-4 w-4 shrink-0 text-[var(--text-secondary)]" />
        <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
          Coming soon: AI access is not switched on yet, so new tokens cannot be created or used today. Existing tokens below can still be revoked.
        </p>
      </div>

      {createdSecret && (
        <div className="space-y-3 rounded-xl border border-[var(--border)] bg-[var(--surface-muted)] p-4">
          <div className="flex items-center justify-between gap-3">
            <span className="text-[13px] font-semibold text-[var(--text)]">
              Your new AI token
            </span>
            <button
              type="button"
              onClick={() => setCreatedSecret(null)}
              className="text-[13px] font-medium text-[var(--accent)] hover:underline"
            >
              Done
            </button>
          </div>
          <p className="text-[13px] text-[var(--text-secondary)]">
            Copy it now. It is shown only once and cannot be seen again.
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <code className="min-w-0 flex-1 select-all break-all rounded-lg border border-[var(--border)] bg-[var(--surface)] px-4 py-2.5 font-mono text-[13px] text-[var(--text)]">
              {createdSecret}
            </code>
            <button
              type="button"
              onClick={copySecret}
              className="flex h-10 shrink-0 items-center gap-1.5 rounded-lg bg-[var(--primary)] px-4 text-[13px] font-medium text-[var(--primary-text)] transition-colors hover:bg-[var(--primary-hover)]"
            >
              {copied ? (
                <Check aria-hidden="true" className="h-4 w-4" />
              ) : (
                <Copy aria-hidden="true" className="h-4 w-4" />
              )}
              {copied ? 'Copied' : 'Copy token'}
            </button>
          </div>
        </div>
      )}

      <div aria-disabled="true" className="space-y-4 rounded-xl border border-[var(--border)] bg-[var(--surface-muted)] p-4 opacity-60">
        <h4 className="text-base font-semibold text-[var(--text)]">Create a token <span className="ml-1 rounded-md bg-[var(--surface)] px-1.5 py-0.5 text-[11px] font-medium text-[var(--text-secondary)]">Coming soon</span></h4>
        <form onSubmit={handleGenerate} className="space-y-4">
          <label className={labelClass}>
            Token name
            <input
              type="text"
              placeholder="For example: Claude Desktop"
              value={tokenName}
              maxLength={80} disabled
              onChange={(e) => setTokenName(e.target.value)}
              className={inputClass}
            />
          </label>
          <fieldset className="space-y-2">
            <legend className="text-[13px] font-medium text-[var(--text-secondary)]">
              Permissions
            </legend>
            {(Object.keys(SCOPE_LABELS) as McpScope[]).map((scope) => (
              <label key={scope} className="flex cursor-pointer items-start gap-3">
                <input
                  type="checkbox"
                  checked={scopes[scope]}
                  onChange={(e) =>
                    setScopes({ ...scopes, [scope]: e.target.checked })
                  }
                  disabled className="checkbox checkbox-sm checkbox-primary mt-0.5"
                />
                <span>
                  <span className="block text-[13px] font-medium text-[var(--text)]">
                    {SCOPE_LABELS[scope].title}
                  </span>
                  <span className="block text-[13px] text-[var(--text-secondary)]">
                    {SCOPE_LABELS[scope].detail}
                  </span>
                </span>
              </label>
            ))}
          </fieldset>
          <button
            type="submit"
            disabled
            className="flex h-10 items-center gap-1.5 rounded-lg bg-[var(--primary)] px-4 text-[13px] font-medium text-[var(--primary-text)] transition-colors hover:bg-[var(--primary-hover)] disabled:opacity-60"
          >
            {creating ? (
              <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin" />
            ) : (
              <Plus aria-hidden="true" className="h-4 w-4" />
            )}
            {creating ? 'Creating…' : 'Create token'}
          </button>
        </form>
      </div>

      <div className="space-y-3 rounded-xl border border-[var(--border)] bg-[var(--surface)] p-4">
        <h4 className="text-base font-semibold text-[var(--text)]">
          Active tokens ({tokens.length})
        </h4>
        {loading ? (
          <p className="flex items-center gap-2 py-4 text-[13px] text-[var(--text-secondary)]">
            <Loader2 aria-hidden="true" className="h-4 w-4 animate-spin" />
            Loading…
          </p>
        ) : loadFailed ? (
          <div className="space-y-2 py-2">
            <p className="text-[13px] text-[var(--danger-text)]">
              AI tokens could not be loaded.
            </p>
            <button
              type="button"
              onClick={() => void load()}
              className="h-9 rounded-lg border border-[var(--border)] px-3 text-[13px] font-medium text-[var(--text)] transition-colors hover:bg-[var(--surface-muted)]"
            >
              Try again
            </button>
          </div>
        ) : tokens.length === 0 ? (
          <p className="py-4 text-[13px] text-[var(--text-secondary)]">
            No AI tokens yet.
          </p>
        ) : (
          <div className="overflow-hidden rounded-lg border border-[var(--border)]">
            {tokens.map((t) => (
              <div
                key={t.id}
                className="flex items-center justify-between gap-3 border-b border-[var(--border)] p-3 transition-colors last:border-b-0 hover:bg-[var(--surface-muted)]"
              >
                <div className="min-w-0 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                    <span className="truncate text-[13px] font-semibold text-[var(--text)]">
                      {t.name}
                    </span>
                    <span className="text-xs text-[var(--text-muted)]">
                      Created{' '}
                      {new Date(t.createdAt).toLocaleDateString([], {
                        month: 'short',
                        day: 'numeric',
                        year: 'numeric',
                      })}
                    </span>
                  </div>
                  <p className="text-xs text-[var(--text-secondary)]">
                    <code className="font-mono">{t.tokenPrefix}…</code>
                    {' · '}
                    {t.scopes.map((s) => SCOPE_LABELS[s].title).join(', ')}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => setConfirmRevokeId(t.id)}
                  className="flex h-9 shrink-0 items-center gap-1 rounded-lg px-2.5 text-[13px] font-medium text-[var(--danger-text)] transition-colors hover:bg-[var(--danger-soft)]"
                  aria-label={`Revoke AI token ${t.name}`}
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
        message="Revoke this AI token? Anything using it will lose access."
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
