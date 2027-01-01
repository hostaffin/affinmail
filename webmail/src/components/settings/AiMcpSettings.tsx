import React, { useState } from 'react';
import {
  Bot,
  Check,
  Copy,
  Key,
  Plus,
  RefreshCw,
  Terminal,
  Trash2,
  AlertCircle,
  Clock,
  Sparkles,
} from 'lucide-react';
import {
  McpToken,
  McpActivityLog,
  listMcpTokens,
  generateMcpToken,
  revokeMcpToken,
  listMcpActivityLogs,
  clearMcpActivityLogs,
  addMcpActivityLog,
} from '../../lib/clientSelfService';
import { ConfirmDialog } from '../ConfirmDialog';

interface AiMcpSettingsProps {
  userEmail: string;
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
}

type AssistantTarget = 'claude' | 'gemini' | 'cursor';

export const AiMcpSettings: React.FC<AiMcpSettingsProps> = ({ userEmail, onNotify }) => {
  const [tokens, setTokens] = useState<McpToken[]>(() => listMcpTokens());
  const [logs, setLogs] = useState<McpActivityLog[]>(() => listMcpActivityLogs());
  const [confirmRevokeId, setConfirmRevokeId] = useState<string | null>(null);

  // Token form state
  const [tokenName, setTokenName] = useState('');
  const [scopeRead, setScopeRead] = useState(true);
  const [scopeWrite, setScopeWrite] = useState(true);
  const [scopeSend, setScopeSend] = useState(false);
  const [isGenerating, setIsGenerating] = useState(false);

  // Newly minted token display
  const [createdSecret, setCreatedSecret] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);

  // AI Assistant Setup state
  const [assistantTarget, setAssistantTarget] = useState<AssistantTarget>('claude');
  const [selectedTokenId, setSelectedTokenId] = useState<string>(tokens[0]?.id ?? '');

  const domain = userEmail.includes('@') ? userEmail.split('@')[1] : 'affinmail.com';
  const mailHost = `mail.${domain}`;
  const jmapUrl = typeof window !== 'undefined' ? `${window.location.origin}/jmap` : `https://${mailHost}/jmap`;
  const adminApiUrl = typeof window !== 'undefined' ? `${window.location.origin}/api/v1` : `https://${mailHost}/api/v1`;

  const copyToClipboard = async (text: string, id: string, label = 'Copied to clipboard') => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      onNotify(label, 'success');
      setTimeout(() => setCopiedId(null), 2500);
    } catch {
      onNotify('Failed to copy', 'error');
    }
  };

  const handleGenerate = (e: React.FormEvent) => {
    e.preventDefault();
    if (!tokenName.trim()) {
      onNotify('Please enter a name for the MCP token', 'error');
      return;
    }
    const scopes: ('mcp:read' | 'mcp:write' | 'mcp:send')[] = [];
    if (scopeRead) scopes.push('mcp:read');
    if (scopeWrite) scopes.push('mcp:write');
    if (scopeSend) scopes.push('mcp:send');

    if (scopes.length === 0) {
      onNotify('Select at least one scope', 'error');
      return;
    }

    setIsGenerating(true);
    try {
      const { token, rawSecret } = generateMcpToken(tokenName.trim(), scopes);
      setTokens(listMcpTokens());
      setCreatedSecret(rawSecret);
      setSelectedTokenId(token.id);
      setTokenName('');
      onNotify('MCP Token generated successfully', 'success');
    } catch {
      onNotify('Failed to generate token', 'error');
    } finally {
      setIsGenerating(false);
    }
  };

  const handleRevoke = (id: string) => {
    setConfirmRevokeId(id);
  };

  const doRevoke = (id: string) => {
    revokeMcpToken(id);
    setTokens(listMcpTokens());
    if (selectedTokenId === id) {
      setSelectedTokenId(tokens.find((t) => t.id !== id)?.id ?? '');
    }
    onNotify('MCP Token revoked', 'info');
  };

  const handleClearLogs = () => {
    clearMcpActivityLogs();
    setLogs([]);
    onNotify('Activity log cleared', 'info');
  };

  const handleSimulateLog = () => {
    const sampleTools = ['affinmail_search_emails', 'affinmail_get_thread', 'affinmail_draft_email', 'affinmail_get_quota'];
    const tool = sampleTools[Math.floor(Math.random() * sampleTools.length)];
    addMcpActivityLog(tool, 'success', 'Tool executed via MCP JSON-RPC stdio');
    setLogs(listMcpActivityLogs());
    onNotify('Simulated MCP test call recorded', 'info');
  };

  // Build snippet config
  const activeToken = tokens.find((t) => t.id === selectedTokenId) ?? tokens[0];
  const tokenSecretVal = activeToken ? (createdSecret && activeToken.id === tokens[0]?.id ? createdSecret : activeToken.token) : 'YOUR_MCP_TOKEN_HERE';

  const getAssistantSnippet = (): { filename: string; snippet: string } => {
    if (assistantTarget === 'claude') {
      return {
        filename: 'claude_desktop_config.json',
        snippet: JSON.stringify(
          {
            mcpServers: {
              affinmail: {
                command: 'affinmail-mcp-server',
                env: {
                  AFFINMAIL_JMAP_URL: jmapUrl,
                  AFFINMAIL_API_TOKEN: `${userEmail}:${tokenSecretVal}`,
                  AFFINMAIL_ADMIN_API_URL: adminApiUrl,
                  AFFINMAIL_AGENT_ID: 'claude-desktop',
                },
              },
            },
          },
          null,
          2
        ),
      };
    }

    if (assistantTarget === 'cursor') {
      return {
        filename: '.cursor/mcp.json',
        snippet: JSON.stringify(
          {
            mcpServers: {
              affinmail: {
                command: 'affinmail-mcp-server',
                env: {
                  AFFINMAIL_JMAP_URL: jmapUrl,
                  AFFINMAIL_API_TOKEN: `${userEmail}:${tokenSecretVal}`,
                  AFFINMAIL_AGENT_ID: 'cursor-ide',
                },
              },
            },
          },
          null,
          2
        ),
      };
    }

    // Gemini CLI
    return {
      filename: 'gemini-cli-mcp.json',
      snippet: JSON.stringify(
        {
          mcpServers: {
            affinmail: {
              command: 'affinmail-mcp-server',
              args: [],
              env: {
                AFFINMAIL_JMAP_URL: jmapUrl,
                AFFINMAIL_API_TOKEN: `${userEmail}:${tokenSecretVal}`,
                AFFINMAIL_AGENT_ID: 'gemini-cli',
              },
            },
          },
        },
        null,
        2
      ),
    };
  };

  const currentSnippet = getAssistantSnippet();

  const inputClass =
    'mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]';
  const labelClass = 'block text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]';

  return (
    <div className="max-w-3xl w-full space-y-6">
      {/* Header */}
      <div>
        <div className="flex items-center gap-2">
          <Bot aria-hidden="true" className="w-5 h-5 text-gmail-blue dark:text-gmail-dark-blue-text" />
          <h3 className="text-base font-semibold text-[var(--text)] dark:text-[var(--text)]">
            AI & Model Context Protocol (MCP) Integration
          </h3>
        </div>
        <p className="mt-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
          Connect autonomous AI agents (Claude Desktop, Cursor, Gemini CLI) securely to your AffinMail mailbox using native MCP tool calls over JMAP.
        </p>
      </div>

      {/* Generated Token Banner */}
      {createdSecret && (
        <div className="rounded-xl border border-[var(--accent-soft)] dark:border-[var(--accent)] bg-[var(--surface-muted)] dark:bg-[var(--accent)] p-4 space-y-2">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1.5 text-xs font-semibold text-[var(--accent)] dark:text-[var(--accent)]">
              <Sparkles aria-hidden="true" className="w-4 h-4 text-gmail-blue dark:text-gmail-dark-blue-text" />
              New MCP Token Generated
            </span>
            <button
              onClick={() => setCreatedSecret(null)}
              className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] hover:underline"
            >
              Dismiss
            </button>
          </div>
          <p className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
            Copy this token now. For your security, this raw token will never be displayed in plain text again.
          </p>
          <div className="flex items-center gap-2">
            <code className="flex-1 px-3 py-2 rounded-lg bg-[var(--surface)] dark:bg-[var(--canvas)] border border-[var(--border)] dark:border-[var(--border)] font-mono text-xs text-[var(--text)] dark:text-[var(--text)] break-all select-all">
              {createdSecret}
            </code>
            <button
              onClick={() => copyToClipboard(createdSecret, 'raw-new-secret', 'Token copied!')}
              className="h-9 px-3 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium flex items-center gap-1.5 shrink-0 transition-colors"
            >
              {copiedId === 'raw-new-secret' ? <Check aria-hidden="true" className="w-4 h-4" /> : <Copy aria-hidden="true" className="w-4 h-4" />}
              {copiedId === 'raw-new-secret' ? 'Copied' : 'Copy Token'}
            </button>
          </div>
        </div>
      )}

      {/* 1. Generate MCP Token Form */}
      <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-4 bg-[var(--surface)] dark:bg-[var(--surface)]">
        <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] flex items-center gap-2">
          <Key aria-hidden="true" className="w-4 h-4 text-[var(--text-secondary)] dark:text-[var(--text-muted)]" />
          Generate New MCP Token
        </h4>
        <form onSubmit={handleGenerate} className="space-y-3">
          <label className={labelClass}>
            Token Name / Description
            <input
              type="text"
              placeholder="e.g., Claude Desktop Workstation, Cursor Agent"
              value={tokenName}
              onChange={(e) => setTokenName(e.target.value)}
              className={inputClass}
            />
          </label>

          <div>
            <span className={labelClass}>Permissions & Scopes</span>
            <div className="mt-2 grid grid-cols-1 sm:grid-cols-3 gap-3">
              <label className="flex items-center gap-2 text-xs text-[var(--text)] dark:text-[var(--text)] cursor-pointer">
                <input
                  type="checkbox"
                  checked={scopeRead}
                  onChange={(e) => setScopeRead(e.target.checked)}
                  className="checkbox checkbox-sm checkbox-primary"
                />
                <div>
                  <span className="font-mono text-[11px] font-semibold text-gmail-blue dark:text-gmail-dark-blue-text">mcp:read</span>
                  <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Search & read emails</p>
                </div>
              </label>

              <label className="flex items-center gap-2 text-xs text-[var(--text)] dark:text-[var(--text)] cursor-pointer">
                <input
                  type="checkbox"
                  checked={scopeWrite}
                  onChange={(e) => setScopeWrite(e.target.checked)}
                  className="checkbox checkbox-sm checkbox-primary"
                />
                <div>
                  <span className="font-mono text-[11px] font-semibold text-gmail-blue dark:text-gmail-dark-blue-text">mcp:write</span>
                  <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Create drafts & labels</p>
                </div>
              </label>

              <label className="flex items-center gap-2 text-xs text-[var(--text)] dark:text-[var(--text)] cursor-pointer">
                <input
                  type="checkbox"
                  checked={scopeSend}
                  onChange={(e) => setScopeSend(e.target.checked)}
                  className="checkbox checkbox-sm checkbox-primary"
                />
                <div>
                  <span className="font-mono text-[11px] font-semibold text-gmail-blue dark:text-gmail-dark-blue-text">mcp:send</span>
                  <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Send emails directly</p>
                </div>
              </label>
            </div>
          </div>

          <div className="pt-1">
            <button
              type="submit"
              disabled={isGenerating}
              className="h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium flex items-center gap-1.5 transition-colors disabled:opacity-60"
            >
              <Plus aria-hidden="true" className="w-4 h-4" />
              {isGenerating ? 'Generating…' : 'Generate MCP Token'}
            </button>
          </div>
        </form>
      </div>

      {/* 2. Active MCP Tokens List */}
      <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-3 bg-[var(--surface)] dark:bg-[var(--surface)]">
        <div className="flex items-center justify-between">
          <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">
            Active MCP Tokens ({tokens.length})
          </h4>
          <span className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
            Scoped Bearer access
          </span>
        </div>

        {tokens.length === 0 ? (
          <div className="py-6 text-center text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] flex flex-col items-center gap-1.5">
            <AlertCircle aria-hidden="true" className="w-5 h-5 opacity-40" />
            No active MCP tokens. Generate one above to connect an AI client.
          </div>
        ) : (
          <div className="divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] border border-[var(--border)] dark:border-[var(--border)] rounded-lg overflow-hidden">
            {tokens.map((token) => (
              <div key={token.id} className="p-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2 hover:bg-black/[0.02] dark:hover:bg-[var(--surface)]/[0.02] transition-colors">
                <div className="min-w-0 space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="text-xs font-semibold text-[var(--text)] dark:text-[var(--text)] truncate">
                      {token.name}
                    </span>
                    <span className="text-[10px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                      {new Date(token.createdAt).toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' })}
                    </span>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <code className="text-[11px] font-mono text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                      {token.maskedToken}
                    </code>
                    {token.scopes.map((scope) => (
                      <span
                        key={scope}
                        className="px-1.5 py-0.5 rounded text-[10px] font-mono font-medium bg-[var(--surface-muted)] dark:bg-[var(--accent)] text-[var(--accent)] dark:text-[var(--accent)]"
                      >
                        {scope}
                      </span>
                    ))}
                  </div>
                </div>

                <div className="flex items-center gap-1 shrink-0 self-end sm:self-auto">
                  <button
                    onClick={() => copyToClipboard(token.token, `copy-${token.id}`, 'Token copied')}
                    className="h-8 px-2.5 rounded-lg border border-[var(--border)] dark:border-[var(--border)] text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5 flex items-center gap-1 transition-colors"
                    title="Copy token" aria-label="Copy token"
                  >
                    {copiedId === `copy-${token.id}` ? <Check aria-hidden="true" className="w-3.5 h-3.5 text-green-600" /> : <Copy aria-hidden="true" className="w-3.5 h-3.5" />}
                    <span>{copiedId === `copy-${token.id}` ? 'Copied' : 'Copy'}</span>
                  </button>
                  <button
                    onClick={() => handleRevoke(token.id)}
                    className="h-8 px-2.5 rounded-lg text-xs font-medium text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-900/20 flex items-center gap-1 transition-colors"
                    title="Revoke token" aria-label="Revoke token"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    <span>Revoke</span>
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* 3. AI Assistant Setup */}
      <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-4 bg-[var(--surface)] dark:bg-[var(--surface)]">
        <div className="flex items-center justify-between">
          <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] flex items-center gap-2">
            <Terminal aria-hidden="true" className="w-4 h-4 text-[var(--text-secondary)] dark:text-[var(--text-muted)]" />
            AI Assistant Setup
          </h4>
          <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">1-Click Copy Config</span>
        </div>

        {/* Tab selection */}
        <div className="flex items-center gap-2 border-b border-[var(--border)] dark:border-[var(--border)] pb-2">
          {(['claude', 'cursor', 'gemini'] as AssistantTarget[]).map((target) => (
            <button
              key={target}
              onClick={() => setAssistantTarget(target)}
              className={`px-3 py-1.5 rounded-lg text-xs font-medium transition-colors ${
                assistantTarget === target
                  ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-[var(--accent)] dark:text-[var(--accent)]'
                  : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/5'
              }`}
            >
              {target === 'claude' ? 'Claude Desktop' : target === 'cursor' ? 'Cursor IDE' : 'Gemini CLI'}
            </button>
          ))}
        </div>

        {/* Active token selector for snippet */}
        {tokens.length > 1 && (
          <div className="flex items-center gap-2">
            <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Populate with token:</span>
            <select
              aria-label="Populate with token"
              value={selectedTokenId}
              onChange={(e) => setSelectedTokenId(e.target.value)}
              className="h-8 px-2 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-xs text-[var(--text)] dark:text-[var(--text)] outline-none min-w-0 max-w-xs"
            >
              {tokens.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name} ({t.maskedToken})
                </option>
              ))}
            </select>
          </div>
        )}

        {/* Snippet box */}
        <div className="relative rounded-lg bg-[var(--canvas)] dark:bg-[var(--canvas)] border border-[var(--border)] dark:border-[var(--border)] overflow-hidden">
          <div className="flex items-center justify-between px-3 py-1.5 bg-[#EEF2F6] dark:bg-[#1D1E20] border-b border-[var(--border)] dark:border-[var(--border)] text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)] font-mono">
            <span>{currentSnippet.filename}</span>
            <button
              onClick={() => copyToClipboard(currentSnippet.snippet, 'snippet-box', 'Configuration copied')}
              className="flex items-center gap-1 hover:text-[var(--text)] dark:hover:text-[var(--text)] transition-colors"
            >
              {copiedId === 'snippet-box' ? <Check aria-hidden="true" className="w-3.5 h-3.5 text-green-600" /> : <Copy aria-hidden="true" className="w-3.5 h-3.5" />}
              <span>{copiedId === 'snippet-box' ? 'Copied' : 'Copy JSON'}</span>
            </button>
          </div>
          <pre className="p-3 font-mono text-xs text-[var(--text)] dark:text-[var(--text)] whitespace-pre-wrap break-words leading-relaxed">
            {currentSnippet.snippet}
          </pre>
        </div>

        <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
          {assistantTarget === 'claude'
            ? 'Paste this config into %APPDATA%\\Claude\\claude_desktop_config.json on Windows, or ~/Library/Application Support/Claude/claude_desktop_config.json on macOS.'
            : assistantTarget === 'cursor'
            ? 'Paste this into your project root under .cursor/mcp.json or in Cursor Settings > Features > MCP.'
            : 'Save this configuration file or pass the command arguments to Gemini CLI to bind AffinMail tools.'}
        </p>
      </div>

      {/* 4. MCP Activity Log */}
      <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 space-y-3 bg-[var(--surface)] dark:bg-[var(--surface)]">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Clock aria-hidden="true" className="w-4 h-4 text-[var(--text-secondary)] dark:text-[var(--text-muted)]" />
            <h4 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">
              MCP Activity Log
            </h4>
          </div>
          <div className="flex items-center gap-2">
            <button
              onClick={handleSimulateLog}
              className="text-xs text-gmail-blue dark:text-gmail-dark-blue-text hover:underline flex items-center gap-1"
            >
              <RefreshCw aria-hidden="true" className="w-3 h-3" />
              Test Call
            </button>
            {logs.length > 0 && (
              <button
                onClick={handleClearLogs}
                className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] hover:text-red-600 dark:hover:text-red-400 hover:underline"
              >
                Clear Log
              </button>
            )}
          </div>
        </div>

        {logs.length === 0 ? (
          <div className="py-4 text-center text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
            No recent MCP tool calls recorded.
          </div>
        ) : (
          <div className="overflow-hidden border border-[var(--border)] dark:border-[var(--border)] rounded-lg">
            <div className="am-table-scroll"><table className="am-table-fit w-full text-left text-xs">
              <thead className="bg-[var(--canvas)] dark:bg-[var(--canvas)] text-[var(--text-secondary)] dark:text-[var(--text-secondary)] border-b border-[var(--border)] dark:border-[var(--border)]">
                <tr>
                  <th className="py-2 px-3 font-medium">Timestamp</th>
                  <th className="py-2 px-3 font-medium">Tool Name</th>
                  <th className="py-2 px-3 font-medium">Status</th>
                    <th className="py-2 px-3 font-medium hidden sm:table-cell">Details</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] text-[var(--text)] dark:text-[var(--text)]">
                {logs.map((log) => (
                  <tr key={log.id} className="hover:bg-black/[0.02] dark:hover:bg-[var(--surface)]/[0.02]">
                    <td className="py-2 px-3 font-mono text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                      {new Date(log.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })}
                    </td>
                    <td className="py-2 px-3 font-mono text-[11px] font-semibold text-gmail-blue dark:text-gmail-dark-blue-text break-all min-w-0">{log.tool}</td>
                    <td className="py-2 px-3 text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                      <span
                        className={`inline-flex items-center px-1.5 py-0.5 rounded text-[10px] font-medium ${
                          log.status === 'success'
                            ? 'bg-[var(--success-soft)] dark:bg-[var(--success-text)]/30 text-[var(--success-text)] dark:text-[var(--success)]'
                            : 'bg-[var(--danger-soft)] dark:bg-[#5C1D18]/30 text-[var(--danger)] dark:text-[var(--danger)]'
                        }`}
                      >
                        {log.status === 'success' ? 'Success' : 'Failed'}
                      </span>
                    </td>
                    <td className="py-2 px-3 text-[var(--text-secondary)] dark:text-[var(--text-muted)] truncate max-w-xs hidden sm:table-cell" title={log.details}>
                      {log.details || '—'}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table></div>
          </div>
        )}
      </div>

      <ConfirmDialog
        open={confirmRevokeId !== null}
        message="Are you sure you want to revoke this MCP token? Any AI assistant using it will lose access."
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
