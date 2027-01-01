import React, { useState, useRef, useEffect, useMemo } from 'react';
import {
  Star,
  Reply,
  ReplyAll,
  Forward,
  Paperclip,
  Download,
  FileText,
  Printer,
  ExternalLink,
  ChevronDown,
  MoreVertical,
  Columns2,
  Trash2,
  Link2,
  X,
} from 'lucide-react';
import { Attachment, EmailThread } from '../types';
import { ContactHovercard } from './ContactHovercard';
import { SenderAvatar } from './SenderAvatar';
import { downloadBlob, fetchBlobUrl } from '../lib/jmap';
import { authRows, AuthTone } from '../lib/authResults';
import { sanitizeEmailHtml } from '../lib/emailHtml';

interface ConversationViewProps {
  thread: EmailThread;
  currentUserEmail: string;
  onToggleStar: (threadId: string) => void;
  onSendQuickReply: (text: string, recipients?: string[]) => void;
  onForward?: (thread: EmailThread) => void;
  maxAttachmentMb: number;
  onComposeTo?: (email: string) => void;
  /** Side-by-side pane: tighter padding, no reply UI. */
  compact?: boolean;
  /** Shows a close (X) button in the header - used by compare panes. */
  onClose?: () => void;
  /** Shows a "compare side by side" button in the header. */
  onCompare?: (thread: EmailThread) => void;
}

const ICON_BTN =
  'h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-[var(--text)] dark:hover:text-[var(--text)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors';
const MENU_ITEM =
  'w-full text-left px-4 py-2 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] transition-colors';
const OUTLINED_BUTTON =
  'flex items-center gap-2 px-5 py-2 rounded-lg border border-[var(--text-secondary)] dark:border-[var(--text-muted)] text-sm font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] hover:text-[var(--text)] dark:hover:text-[var(--text)] transition-colors';

const AUTH_TONE: Record<AuthTone, string> = {
  pass: 'text-[#0F7A4D] dark:text-[#6EE7B7]',
  fail: 'text-[var(--danger-text)] dark:text-[var(--danger)]',
  none: 'text-[var(--text-secondary)] dark:text-[var(--text-muted)]',
};

/**
 * Render untrusted email HTML inside a sandboxed iframe. The sandbox blocks
 * scripts (no allow-scripts) so even sanitizer gaps cannot execute; the
 * iframe body is sanitised first as defence in depth.
 */
const HtmlBody: React.FC<{ html: string }> = ({ html }) => {
  const frameRef = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(140);

  const srcDoc = useMemo(() => {
    const clean = sanitizeEmailHtml(html);
    return `<!DOCTYPE html><html><head><meta charset="utf-8"><style>
      html,body{margin:0;padding:0;background:#fff;}
      body{font-family:system-ui,-apple-system,"Segoe UI",Roboto,Arial,sans-serif;font-size:14px;line-height:1.5;color:#101828;word-break:break-word;overflow-wrap:anywhere;}
      img{max-width:100%;height:auto;}
      table{max-width:100%;}
      a{color:var(--accent);}
    </style></head><body>${clean}</body></html>`;
  }, [html]);

  const handleLoad = () => {
    const doc = frameRef.current?.contentDocument;
    if (doc?.documentElement) {
      setHeight(Math.max(140, doc.documentElement.scrollHeight));
    }
  };

  return (
    <iframe
      ref={frameRef}
      title="Message body"
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
      srcDoc={srcDoc}
      onLoad={handleLoad}
      style={{ width: '100%', height }}
      className="block w-full border-0"
    />
  );
};

function formatSize(bytes: number): string {
  if (!bytes || bytes < 0) return '—';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** One attachment as a flat, square card: real size, type, working download. */
const AttachmentCard: React.FC<{ att: Attachment }> = ({ att }) => {
  const [previewUrl, setPreviewUrl] = useState<string>();
  const isImage = Boolean(att.type?.startsWith('image/') && att.blobId);

  useEffect(() => {
    if (!isImage || !att.blobId) return;
    let cancelled = false;
    let created: string | undefined;
    fetchBlobUrl(att.blobId, att.name)
      .then((url) => {
        if (cancelled) {
          URL.revokeObjectURL(url);
          return;
        }
        created = url;
        setPreviewUrl(url);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (created) URL.revokeObjectURL(created);
    };
  }, [isImage, att.blobId, att.name]);

  return (
    <div className="group w-full max-w-[14rem] sm:w-56 border border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface)]">
      <div className="h-24 bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] flex items-center justify-center overflow-hidden">
        {previewUrl ? (
          <img src={previewUrl} alt={att.name} className="h-full w-full object-contain" />
        ) : (
          <FileText aria-hidden="true" className="w-10 h-10 stroke-[1.5] text-[var(--text-secondary)] dark:text-[var(--text-muted)]" />
        )}
      </div>
      <div className="p-3 border-t border-[var(--border)] dark:border-[var(--border)]">
        <p className="text-xs font-medium text-[var(--text)] dark:text-[var(--text)] truncate" title={att.name}>
          {att.name}
        </p>
        <p className="text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)] font-mono tabular-nums mt-0.5">
          {formatSize(att.size)} · {(att.type || 'application/octet-stream').split('/')[1]?.toUpperCase()}
        </p>
        <button
          onClick={() => downloadBlob(att.blobId ?? att.id, att.name)}
          className="mt-2 w-full flex items-center justify-center gap-1.5 border border-[var(--text-secondary)] dark:border-[var(--text-muted)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] transition-colors"
        >
          <Download aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
          <span>Download</span>
        </button>
      </div>
    </div>
  );
};

export const ConversationView: React.FC<ConversationViewProps> = ({
  thread,
  currentUserEmail,
  onToggleStar,
  onSendQuickReply,
  onForward,
  onComposeTo,
  compact = false,
  onClose,
  onCompare,
}) => {
  const [replyText, setReplyText] = useState('');
  const [showReplyBox, setShowReplyBox] = useState(false);
  const [replyMode, setReplyMode] = useState<'reply' | 'all'>('reply');
  const [linkUrl, setLinkUrl] = useState('');
  const [showLinkInput, setShowLinkInput] = useState(false);
  const [showDetailsDropdown, setShowDetailsDropdown] = useState(false);
  const [showMoreMenu, setShowMoreMenu] = useState(false);

  const detailsRef = useRef<HTMLDivElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (detailsRef.current && !detailsRef.current.contains(e.target as Node)) {
        setShowDetailsDropdown(false);
      }
      if (moreMenuRef.current && !moreMenuRef.current.contains(e.target as Node)) {
        setShowMoreMenu(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  const latestMessage = (thread.messages ?? [])[(thread.messages ?? []).length - 1];
  const replyAllRecipients = Array.from(new Set([
    latestMessage?.senderEmail ?? thread.senderEmail,
    ...(latestMessage?.recipientTo ?? []),
    ...(latestMessage?.recipientCc ?? []),
  ].map((e) => e.trim().toLowerCase()).filter((e) => e && e !== currentUserEmail.trim().toLowerCase())));
  const replyRecipients = replyMode === 'all' && replyAllRecipients.length ? replyAllRecipients : [thread.senderEmail];
  const handleSend = () => {
    if (!replyText.trim()) return;
    onSendQuickReply(replyText, replyRecipients);
    setReplyText('');
    setShowReplyBox(false);
  };

  const attachmentCount = (thread.messages ?? []).reduce(
    (n, m) => n + (m.attachments ?? []).length,
    0
  );

  // Auth is per-message; the header names the latest sender, so show that
  // message's real Authentication-Results (never a static badge).
  const messages = thread.messages ?? [];
  const latestAuth = messages[messages.length - 1]?.authResults;
  const auth = authRows(latestAuth);

  return (
    <div
      className={`flex-1 overflow-y-auto overflow-x-hidden bg-[var(--surface)] dark:bg-[var(--surface)] flex flex-col select-none ${
        compact ? 'p-3 sm:p-4 space-y-3' : 'p-3 sm:p-6 space-y-4'
      }`}
    >
      {/* Thread header */}
      <div className="flex items-start justify-between border-b border-[var(--border)] dark:border-[var(--border)] pb-4 gap-2 sm:gap-4">
        <div className="space-y-2 max-w-4xl min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h1 className="text-lg sm:text-xl font-normal text-[var(--text)] dark:text-[var(--text)] break-words min-w-0">
              {thread.subject}
            </h1>
            {thread.labels
              .filter((l) => l !== 'inbox')
              .map((lbl) => (
                <span
                  key={lbl}
                  className="px-2 py-1 rounded bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] text-xs font-normal text-[var(--text-secondary)] dark:text-[var(--text-secondary)] border border-[var(--border)] dark:border-[var(--border)]"
                >
                  {lbl}
                </span>
              ))}
          </div>
          <p className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] tabular-nums">
            {thread.messageCount} message{thread.messageCount === 1 ? '' : 's'}
          </p>
        </div>

        <div className="flex items-center gap-1 shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
          <button
            onClick={() => window.print()}
            className={`${ICON_BTN} hidden sm:inline-flex`}
            title="Print all" aria-label="Print all"
          >
            <Printer aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
          <button
            className={`${ICON_BTN} hidden sm:inline-flex`}
            title="Open in new window" aria-label="Open in new window"
          >
            <ExternalLink aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
          {onCompare && !compact && (
            <button
              onClick={() => onCompare(thread)}
              className={`${ICON_BTN} hidden sm:inline-flex`}
              title="Compare side by side" aria-label="Compare side by side"
            >
              <Columns2 className="w-4 h-4 stroke-[1.5]" />
            </button>
          )}
          {onClose && (
            <button
              onClick={onClose}
              className={ICON_BTN}
              title="Close this pane" aria-label="Close this pane"
            >
              <X aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>
          )}
          <button
            onClick={() => onToggleStar(thread.id)}
            className={`${ICON_BTN} hover:text-[var(--warning-text)] dark:hover:text-[var(--warning)]`}
            title={thread.isStarred ? 'Unstar conversation' : 'Star conversation'}
            aria-label={thread.isStarred ? 'Unstar conversation' : 'Star conversation'}
          >
            <Star
              className={`w-4 h-4 stroke-[1.5] ${
                thread.isStarred
                  ? 'fill-[var(--warning)] text-[var(--warning-text)] dark:fill-[var(--warning)] dark:text-[var(--warning)]'
                  : 'text-[var(--text-muted)]'
              }`}
            />
          </button>
        </div>
      </div>

      {/* Message card */}
      <div className="border border-[var(--border)] dark:border-[var(--border)] rounded-xl overflow-hidden bg-[var(--surface)] dark:bg-[var(--surface)]">
        <div className="p-3 sm:p-5 bg-[var(--surface)] dark:bg-[var(--surface)] flex items-start justify-between gap-2 sm:gap-3 border-b border-[var(--border)] dark:border-[var(--border)]">
          <div className="flex items-start gap-3 min-w-0 flex-1">
            <ContactHovercard
              senderName={thread.senderName}
              senderEmail={thread.senderEmail}
              onComposeTo={onComposeTo}
            >
              <SenderAvatar
                name={thread.senderName}
                email={thread.senderEmail}
                className="w-10 h-10 text-sm hover:ring-2 hover:ring-gmail-blue/40 dark:hover:ring-white/20 transition-[box-shadow]"
              />
            </ContactHovercard>
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-x-2 gap-y-1 min-w-0">
                <ContactHovercard
                  senderName={thread.senderName}
                  senderEmail={thread.senderEmail}
                  onComposeTo={onComposeTo}
                >
                  <span className="font-medium text-sm text-[var(--text)] dark:text-[var(--text)] block max-w-full truncate hover:underline cursor-pointer">
                    {thread.senderName}
                  </span>
                </ContactHovercard>
                <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] font-normal truncate max-w-full">
                  &lt;{thread.senderEmail}&gt;
                </span>
              </div>

              {/* Transport details */}
              <div className="relative inline-block mt-1" ref={detailsRef}>
                <button
                  type="button"
                  onClick={() => setShowDetailsDropdown((prev) => !prev)}
                  className="flex items-center gap-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] hover:text-[var(--text)] dark:hover:text-[var(--text)] transition-colors py-1 px-1 rounded-md hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)]"
                >
                  <span>to me</span>
                  <ChevronDown aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                </button>

                {showDetailsDropdown && (
                  <div className="absolute top-full left-0 mt-1 max-sm:fixed max-sm:inset-x-2 max-sm:top-20 max-sm:w-auto w-[min(24rem,calc(100vw-2rem))] max-h-[70dvh] overflow-y-auto bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl shadow-gmail-modal border border-[var(--border)] dark:border-[var(--border)] p-4 z-50 text-xs space-y-2 select-text">
                    <div className="grid grid-cols-[4.5rem_minmax(0,1fr)] gap-2 text-xs">
                      <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)]">From</span>
                      <span className="font-medium text-[var(--text)] dark:text-[var(--text)] break-all">
                        {thread.senderName} &lt;{thread.senderEmail}&gt;
                      </span>

                      <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Reply-to</span>
                      <span className="text-[var(--text)] dark:text-[var(--text)]">{thread.senderEmail}</span>

                      <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)]">To</span>
                      <span className="text-[var(--text)] dark:text-[var(--text)]">{currentUserEmail}</span>

                      <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Date</span>
                      <span className="text-[var(--text)] dark:text-[var(--text)]">
                        {thread.receivedAtIso ? new Date(thread.receivedAtIso).toLocaleString() : thread.latestReceivedAt}
                      </span>

                      <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Subject</span>
                      <span className="text-[var(--text)] dark:text-[var(--text)]">{thread.subject}</span>

                      <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Mailed by</span>
                      <span className="text-[var(--text)] dark:text-[var(--text)] font-mono text-xs">
                        {thread.senderEmail.split('@')[1] ?? ''}
                      </span>

                    </div>

                    <p className="mt-3 text-[11px] text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                      SPF, DKIM and DMARC are shown below the sender, read from this
                      message&apos;s own Authentication-Results header.
                    </p>
                  </div>
                )}
              </div>

              {/* Real auth strip: SPF / DKIM / DMARC from the message header */}
              <div className="mt-2 inline-flex flex-wrap items-stretch border border-[var(--border)] dark:border-[var(--text-secondary)] bg-[var(--surface)] dark:bg-[var(--surface)] divide-x divide-[var(--border)] dark:divide-[var(--text-secondary)]">
                {auth.map((row) => (
                  <div
                    key={row.key}
                    className={`flex items-center gap-1.5 px-2.5 py-1 text-[11px] font-mono uppercase tracking-wide ${AUTH_TONE[row.tone]}`}
                    title={
                      row.detail
                        ? `${row.label}: ${row.value} (${row.detail})`
                        : `${row.label}: ${row.value}`
                    }
                  >
                    <span className="font-semibold">{row.label}</span>
                    <span className="text-[var(--text-muted)] dark:text-[var(--text-muted)]">·</span>
                    <span>{row.value}</span>
                    {row.detail && (
                      <span className="normal-case tracking-normal text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                        {row.detail}
                      </span>
                    )}
                  </div>
                ))}
              </div>
            </div>
          </div>

          <div className="flex items-center gap-1 shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
            <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] mr-2 hidden sm:inline tabular-nums">
              {thread.latestReceivedAt}
            </span>

            <button
              onClick={() => onToggleStar(thread.id)}
              className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center hover:text-[var(--warning-text)] dark:hover:text-[var(--warning)] rounded-full transition-colors"
              title="Star" aria-label="Star"
            >
              <Star
                className={`w-4 h-4 stroke-[1.5] ${
                  thread.isStarred
                    ? 'fill-[var(--warning)] text-[var(--warning-text)] dark:fill-[var(--warning)] dark:text-[var(--warning)]'
                    : 'text-[var(--text-muted)]'
                }`}
              />
            </button>

            {!compact && (
              <button
                onClick={() => setShowReplyBox(true)}
                className={ICON_BTN}
                title="Reply" aria-label="Reply"
              >
                <Reply aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
            )}

            <div className={`relative ${compact ? 'hidden' : ''}`} ref={moreMenuRef}>
              <button
                onClick={() => setShowMoreMenu((prev) => !prev)}
                className={ICON_BTN}
                title="More options" aria-label="More options"
              >
                <MoreVertical aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              {showMoreMenu && (
                <div className="absolute top-full right-0 mt-1 w-48 bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl shadow-gmail-modal border border-[var(--border)] dark:border-[var(--border)] py-1.5 z-40 text-xs font-normal text-[var(--text)] dark:text-[var(--text)]">
                  <button
                    onClick={() => {
                      setShowReplyBox(true);
                      setShowMoreMenu(false);
                    }}
                    className={MENU_ITEM}
                  >
                    Reply
                  </button>
                  <button
                    onClick={() => {
                      setShowMoreMenu(false);
                      onForward?.(thread);
                    }}
                    className={MENU_ITEM}
                  >
                    Forward
                  </button>
                  <button
                    onClick={() => {
                      window.print();
                      setShowMoreMenu(false);
                    }}
                    className={MENU_ITEM}
                  >
                    Print
                  </button>
                  <button
                    onClick={() => setShowMoreMenu(false)}
                    className={MENU_ITEM}
                  >
                    Show original
                  </button>
                  <button
                    onClick={() => setShowMoreMenu(false)}
                    className="w-full text-left px-4 py-2 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] text-red-600 dark:text-red-400 transition-colors"
                  >
                    Delete message
                  </button>
                </div>
              )}
            </div>
          </div>
        </div>

        {/* Body */}
        <div className="p-4 sm:p-6 text-sm text-[var(--text)] dark:text-[var(--text)] leading-relaxed space-y-4 font-normal select-text break-words">
          {messages.length > 0 ? (
            messages.map((msg) => (
              <div key={msg.id} className="space-y-3 min-w-0">
                {msg.bodyHtml ? (
                  <HtmlBody html={msg.bodyHtml} />
                ) : (
                  <p className="whitespace-pre-wrap break-words">{msg.bodyText || msg.snippet}</p>
                )}
              </div>
            ))
          ) : (
            <p className="whitespace-pre-wrap break-words">{thread.snippet}</p>
          )}

          <div className="pt-6 border-t border-[var(--border)] dark:border-[var(--border)] text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] space-y-0.5">
            <p className="font-medium text-[var(--text)] dark:text-[var(--text)]">{thread.senderName}</p>
            <p className="font-mono text-xs">{thread.senderEmail}</p>
          </div>
        </div>

        {/* Attachments */}
        {attachmentCount > 0 && (
          <div className="p-5 bg-[var(--canvas)] dark:bg-[var(--canvas)] border-t border-[var(--border)] dark:border-[var(--border)] space-y-3">
            <div className="flex items-center gap-1.5 text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              <Paperclip aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              <span>
                {attachmentCount} attachment{attachmentCount === 1 ? '' : 's'}
              </span>
            </div>

            <div className="flex flex-wrap gap-2 sm:gap-4">
              {messages.flatMap((m, mi) =>
                (m.attachments ?? []).map((att, ai) => (
                  <AttachmentCard key={`${mi}-${ai}-${att.id}`} att={att} />
                ))
              )}
            </div>
          </div>
        )}

        {/* Reply / forward */}
        {!compact && !showReplyBox && (
          <div className="p-4 bg-[var(--surface)] dark:bg-[var(--surface)] border-t border-[var(--border)] dark:border-[var(--border)] flex flex-wrap items-center gap-2 sm:gap-3">
            <button onClick={() => { setReplyMode('reply'); setShowReplyBox(true); }} className={OUTLINED_BUTTON}>
              <Reply aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              <span>Reply</span>
            </button>

            {replyAllRecipients.length > 1 && (
            <button onClick={() => { setReplyMode('all'); setShowReplyBox(true); }} className={OUTLINED_BUTTON}>
              <ReplyAll aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              <span>Reply all</span>
            </button>
            )}

            <button onClick={() => onForward?.(thread)} className={OUTLINED_BUTTON}>
              <Forward aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              <span>Forward</span>
            </button>
          </div>
        )}
      </div>

      {/* Inline reply */}
      {!compact && showReplyBox && (
        <div className="border border-[var(--border)] dark:border-[var(--border)] rounded-xl bg-[var(--surface)] dark:bg-[var(--surface)] overflow-hidden space-y-3 p-4">
          <div className="flex items-center justify-between gap-2 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] border-b border-[var(--border)] dark:border-[var(--border)] pb-2">
            <div className="flex items-center gap-2 min-w-0">
              <Reply aria-hidden="true" className="w-4 h-4 stroke-[1.5] shrink-0" />
              <span className="truncate">
                {replyMode === 'all' ? 'Reply all to ' : 'Reply to '}
                <strong className="font-medium text-[var(--text)] dark:text-[var(--text)]">{replyRecipients.join(', ')}</strong>
              </span>
            </div>
            <button
              onClick={() => setShowReplyBox(false)}
              className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full text-[var(--text-secondary)] dark:text-[var(--text-muted)]"
              title="Close reply"
              aria-label="Close reply"
            >
              <X aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>
          </div>

          <textarea
            value={replyText}
            onChange={(e) => setReplyText(e.target.value)}
            placeholder="Write your reply"
            aria-label="Reply message"
            className="w-full h-32 text-sm bg-transparent border-none outline-none resize-none text-[var(--text)] dark:text-[var(--text)] placeholder:text-[var(--text-secondary)] dark:placeholder:text-[var(--text-muted)] leading-relaxed"
            autoFocus
          ></textarea>

          {showLinkInput && (
            <form className="flex flex-wrap gap-2" onSubmit={(e) => { e.preventDefault(); const url = linkUrl.trim(); if (!/^https?:\/\//i.test(url)) return; setReplyText((t) => `${t}${t && !t.endsWith(' ') ? ' ' : ''}${url} `); setLinkUrl(''); setShowLinkInput(false); }}>
              <label className="sr-only" htmlFor="quick-reply-link">Link URL</label>
              <input id="quick-reply-link" type="url" required placeholder="https://example.com" value={linkUrl} onChange={(e) => setLinkUrl(e.target.value)} className="h-9 min-w-0 flex-1 rounded-lg border border-[var(--border)] bg-transparent px-3 text-sm text-[var(--text)]" />
              <button type="submit" className="h-9 rounded-lg bg-[var(--primary)] px-3 text-[13px] font-medium text-[var(--primary-text)]">Insert</button>
            </form>
          )}
          <div className="flex items-center justify-between pt-2 border-t border-[var(--border)] dark:border-[var(--border)]">
            <div className="flex items-center gap-2">
              <button
                onClick={handleSend}
                className="bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-sm font-medium px-5 py-2 rounded-lg flex items-center gap-1.5 transition-colors"
              >
                <span>Send</span>
              </button>

              <button
                type="button"
                onClick={() => setShowLinkInput((v) => !v)}
                aria-expanded={showLinkInput}
                className={ICON_BTN}
                title="Insert link" aria-label="Insert link"
              >
                <Link2 className="w-4 h-4 stroke-[1.5]" />
              </button>
            </div>

            <button
              onClick={() => {
                setReplyText('');
                setShowReplyBox(false);
              }}
              className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-red-600 dark:hover:text-red-400 rounded-full transition-colors"
              title="Discard reply" aria-label="Discard reply"
            >
              <Trash2 className="w-4 h-4 stroke-[1.5]" />
            </button>
          </div>
        </div>
      )}
    </div>
  );
};
