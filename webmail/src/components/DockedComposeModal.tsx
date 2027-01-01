import React, { useState, useRef, useEffect } from 'react';
import {
  X as XIcon,
  Minus,
  Maximize2,
  Minimize2,
  Paperclip,
  Trash2,
  Send,
  Bold,
  Italic,
  Underline as UnderlineIcon,
  List,
  ListOrdered,
  Code,
  Link2,
  ChevronDown,
  Smile,
  HardDrive,
  Image,
  Lock,
} from 'lucide-react';
import { EditorContent, useEditor } from '@tiptap/react';
import StarterKit from '@tiptap/starter-kit';
import Underline from '@tiptap/extension-underline';
import { ConfirmDialog } from './ConfirmDialog';
import { validateAttachment, formatFileSize } from '../utils/attachmentValidator';
import { Contact, searchContacts } from '../lib/collab';
import { DraftSaveQueue } from '../lib/draftSaveQueue';
import {
  formatScheduleLabel,
  isFuture,
  minDateTimeLocalValue,
  schedulePresets,
} from '../lib/scheduleTime';

export interface ComposePayload {
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  body: string;
  htmlBody?: string;
  attachments: File[];
  /** Autosaved/resumed draft backing this compose, so send can discard it. */
  draftId?: string;
}

interface DockedComposeModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSend: (message: ComposePayload) => Promise<void> | void;
  /** Schedule the current message for a real future time (server-side). */
  onScheduleSend?: (message: ComposePayload, sendAt: Date) => Promise<void> | void;
  /** Persist the current contents server-side (Drafts). Returns the draft email id. */
  onSaveDraft?: (message: ComposePayload, draftId?: string, options?: { silent?: boolean }) => Promise<string | undefined>;
  onDiscardDraft?: (draftId: string) => void;
  planLimitMb: number;
  onErrorToast: (msg: string) => void;
  initialTo?: string;
  initialCc?: string;
  initialSubject?: string;
  initialBody?: string;
  initialHtml?: string;
  /** Files carried into the composer (forwarded / resumed-draft attachments). */
  initialAttachments?: File[];
  initialDraftId?: string;
}

type RecipientField = 'to' | 'cc' | 'bcc';

function plainTextToHtml(text: string): string {
  if (!text.trim()) return '';
  const escape = (s: string) => s.replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c] as string);
  return text
    .split(/\n{2,}/)
    .map((para) => `<p>${escape(para).replace(/\n/g, '<br>')}</p>`)
    .join('');
}

/** Split a comma/semicolon-separated address string into trimmed, non-empty chips. */
function splitAddressList(value?: string): string[] {
  if (!value) return [];
  return value
    .split(/[;,]/)
    .map((s) => s.trim())
    .filter(Boolean);
}

interface RecipientRowProps {
  label: string;
  field: RecipientField;
  chips: string[];
  onRemoveChip: (index: number) => void;
  input: string;
  onInputChange: (value: string) => void;
  onCommit: (value: string) => void;
  placeholder?: string;
  onBackspaceEmpty?: () => void;
  children?: React.ReactNode;
}

const RecipientRow: React.FC<RecipientRowProps> = ({
  label,
  field,
  chips,
  onRemoveChip,
  input,
  onInputChange,
  onCommit,
  placeholder,
  onBackspaceEmpty,
  children,
}) => {
  const [suggestions, setSuggestions] = useState<Contact[]>([]);
  const [showSuggestions, setShowSuggestions] = useState(false);

  useEffect(() => {
    const term = input.trim();
    if (term.length < 2 || term.includes('@') && term.includes('.')) {
      setSuggestions([]);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      searchContacts(term)
        .then((found) => {
          if (!cancelled) {
            setSuggestions(found.filter((c) => c.emails.length > 0));
            setShowSuggestions(true);
          }
        })
        .catch(() => undefined);
    }, 250);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [input]);

  const pick = (contact: Contact) => {
    onCommit(contact.emails[0]);
    setSuggestions([]);
    setShowSuggestions(false);
  };

  return (
    <div className="flex flex-wrap items-center px-4 py-2 gap-1 min-h-[40px]">
      <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)] w-8 font-normal">{label}</span>
      <div className="flex-1 flex flex-wrap items-center gap-1.5 min-w-[120px] relative">
        {chips.map((chip, idx) => (
          <span
            key={`${chip}-${idx}`}
            className="flex items-center gap-1 px-2 py-1 rounded bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] text-[var(--text)] dark:text-[var(--text)] text-xs font-normal border border-[var(--border)] dark:border-[var(--border)]"
          >
            <span>{chip}</span>
            <button
              onClick={() => onRemoveChip(idx)}
              className="text-gmail-blue dark:text-gmail-dark-blue-text hover:text-red-600 ml-0.5"
              aria-label={`Remove ${chip}`}
            >
              <XIcon aria-hidden="true" className="w-3 h-3 stroke-[1.5]" />
            </button>
          </span>
        ))}
        <input
          type="text"
          value={input}
          onChange={(e) => onInputChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ',') {
              e.preventDefault();
              onCommit(input);
            } else if (e.key === 'Backspace' && !input) {
              onBackspaceEmpty?.();
            } else if (e.key === 'Escape') {
              setShowSuggestions(false);
            }
          }}
          onBlur={() => {
            if (input.trim()) onCommit(input);
            setShowSuggestions(false);
          }}
          placeholder={placeholder}
          aria-label={placeholder || undefined}
          className="flex-1 bg-transparent border-none outline-none text-[var(--text)] dark:text-[var(--text)] text-xs min-w-[100px] placeholder:text-[var(--text-secondary)]"
          data-field={field}
        />
        {showSuggestions && suggestions.length > 0 && (
          <div className="absolute left-0 top-full mt-1 z-50 w-full max-w-72 max-h-56 overflow-y-auto bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl border border-[var(--border)] dark:border-[var(--border)] shadow-gmail-modal py-1">
            {suggestions.map((contact) => (
              <button
                key={contact.id}
                type="button"
                onMouseDown={(e) => {
                  e.preventDefault();
                  pick(contact);
                }}
                className="w-full text-left px-3 py-2 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] flex flex-col"
              >
                <span className="text-xs font-medium text-[var(--text)] dark:text-[var(--text)] truncate">{contact.fullName}</span>
                <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] truncate">{contact.emails[0]}</span>
              </button>
            ))}
          </div>
        )}
      </div>
      {children}
    </div>
  );
};

export const DockedComposeModal: React.FC<DockedComposeModalProps> = ({
  isOpen,
  onClose,
  onSend,
  onScheduleSend,
  onSaveDraft,
  onDiscardDraft,
  planLimitMb,
  onErrorToast,
  initialTo,
  initialCc,
  initialSubject,
  initialBody,
  initialHtml,
  initialAttachments,
  initialDraftId,
}) => {
  const [isMinimized, setIsMinimized] = useState(false);
  const [isMaximized, setIsMaximized] = useState(false);

  const [toInput, setToInput] = useState('');
  const [toChips, setToChips] = useState<string[]>([]);
  const [ccInput, setCcInput] = useState('');
  const [ccChips, setCcChips] = useState<string[]>([]);
  const [showCc, setShowCc] = useState(false);
  const [showBcc, setShowBcc] = useState(false);
  const [bccInput, setBccInput] = useState('');
  const [bccChips, setBccChips] = useState<string[]>([]);

  const [subject, setSubject] = useState('');
  const [body, setBody] = useState('');
  const [attachments, setAttachments] = useState<File[]>([]);
  const [showFormatting, setShowFormatting] = useState(false);
  const [showScheduleMenu, setShowScheduleMenu] = useState(false);
  const [customSchedule, setCustomSchedule] = useState('');
  const [isSending, setIsSending] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [draftId, setDraftId] = useState<string | undefined>(undefined);

  const fileInputRef = useRef<HTMLInputElement>(null);
  const scheduleMenuRef = useRef<HTMLDivElement>(null);
  // Rising-edge guard: hydrate once when the composer opens. Autosave later
  // changes `initialDraftId`, which must NOT re-hydrate and wipe the form.
  const wasOpenRef = useRef(false);
  const draftIdRef = useRef<string | undefined>(undefined);
  const isSendingRef = useRef(false);
  const lastSavedSigRef = useRef<string>('');
  const saveQueueRef = useRef(new DraftSaveQueue<ComposePayload>());
  const sessionRef = useRef(0);

  const editor = useEditor({
    extensions: [StarterKit, Underline],
    content: '',
    immediatelyRender: false,
    editorProps: {
      attributes: {
        class:
          'tiptap outline-none w-full h-full min-h-[140px] text-sm leading-relaxed text-[var(--text)] dark:text-[var(--text)]',
      },
    },
    onUpdate: ({ editor: instance }) => {
      setBody(instance.getText());
    },
  });

  // Hydrate the form once per open. Prefer the HTML body for the editor so
  // resumed drafts keep their formatting.
  useEffect(() => {
    if (!isOpen) {
      wasOpenRef.current = false;
      return;
    }
    if (wasOpenRef.current) return;
    wasOpenRef.current = true;
    sessionRef.current = saveQueueRef.current.beginSession();

    setToChips(splitAddressList(initialTo));
    setToInput('');
    setCcChips(splitAddressList(initialCc));
    setCcInput('');
    setShowCc(Boolean(initialCc));
    setBccChips([]);
    setBccInput('');
    setSubject(initialSubject ?? '');
    setBody(initialBody ?? '');
    setAttachments(initialAttachments ?? []);
    setDraftId(initialDraftId);
    draftIdRef.current = initialDraftId;
    lastSavedSigRef.current = '';
  }, [isOpen, initialDraftId, initialTo, initialCc, initialSubject, initialBody, initialAttachments]);

  // The editor is created asynchronously (immediatelyRender: false); seed it
  // when it becomes available, using HTML when we have it.
  useEffect(() => {
    if (!isOpen || !editor) return;
    const content = initialHtml || (initialBody ? plainTextToHtml(initialBody) : '');
    editor.commands.setContent(content);
  }, [isOpen, editor, initialHtml, initialBody]);

  useEffect(() => {
    isSendingRef.current = isSending;
  }, [isSending]);

  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (scheduleMenuRef.current && !scheduleMenuRef.current.contains(e.target as Node)) {
        setShowScheduleMenu(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const files = e.target.files;
    if (!files) return;

    const newFiles: File[] = [];
    for (let i = 0; i < files.length; i++) {
      const file = files[i];
      const validation = validateAttachment(file, planLimitMb);
      if (!validation.valid) {
        onErrorToast(validation.error || 'Attachment size limit exceeded.');
        return;
      }
      newFiles.push(file);
    }

    setAttachments((prev) => [...prev, ...newFiles]);
    if (fileInputRef.current) fileInputRef.current.value = '';
  };

  const removeAttachment = (index: number) => {
    setAttachments((prev) => prev.filter((_, i) => i !== index));
  };

  const addRecipientChip = (type: RecipientField, val: string) => {
    const clean = val.trim().replace(/,$/, '');
    if (!clean) return;
    if (type === 'to') {
      if (!toChips.includes(clean)) setToChips((prev) => [...prev, clean]);
      setToInput('');
    } else if (type === 'cc') {
      if (!ccChips.includes(clean)) setCcChips((prev) => [...prev, clean]);
      setCcInput('');
    } else {
      if (!bccChips.includes(clean)) setBccChips((prev) => [...prev, clean]);
      setBccInput('');
    }
  };

  const currentPayload = (): ComposePayload => {
    const allTo = [...toChips];
    if (toInput.trim()) allTo.push(toInput.trim());
    const allCc = [...ccChips];
    if (ccInput.trim()) allCc.push(ccInput.trim());
    const allBcc = [...bccChips];
    if (bccInput.trim()) allBcc.push(bccInput.trim());
    const plain = editor ? editor.getText() : body;
    const html = editor && !editor.isEmpty ? editor.getHTML() : '';
    return {
      to: allTo.join(', '),
      cc: allCc.join(', '),
      bcc: allBcc.join(', '),
      subject: subject || '(no subject)',
      body: plain,
      htmlBody: html || undefined,
      attachments,
    };
  };

  const resetFields = () => {
    setToInput('');
    setToChips([]);
    setCcInput('');
    setCcChips([]);
    setBccInput('');
    setBccChips([]);
    setSubject('');
    setBody('');
    setAttachments([]);
    setDraftId(undefined);
    draftIdRef.current = undefined;
    lastSavedSigRef.current = '';
    setCustomSchedule('');
    editor?.commands.setContent('');
  };

  const hasContent = () =>
    Boolean(toChips.length || toInput.trim() || subject.trim() || body.trim() || attachments.length);

  const saveSignature = () =>
    JSON.stringify({
      to: [...toChips, toInput.trim()].filter(Boolean),
      cc: [...ccChips, ccInput.trim(), ...bccChips, bccInput.trim()].filter(Boolean),
      subject,
      body,
      att: attachments.map((f) => `${f.name}:${f.size}`),
    });

  // Debounced autosave to the real Drafts folder while composing. Silent (no
  // toast) so it does not spam; skips a save when nothing changed.
  useEffect(() => {
    if (!isOpen || !onSaveDraft) return;
    if (!hasContent()) return;
    if (isSending) return;
    const sig = saveSignature();
    if (sig === lastSavedSigRef.current) return;
    const timer = setTimeout(() => {
      if (isSendingRef.current) return;
      const session = sessionRef.current;
      const payload = currentPayload();
      // Serialized: overlapping autosaves replace the previous draft instead
      // of each creating a duplicate copy in Drafts.
      void saveQueueRef.current
        .enqueue(payload, draftIdRef.current, (p, id) => onSaveDraft(p, id, { silent: true }))
        .then((id) => {
          if (!saveQueueRef.current.isCurrent(session)) return;
          if (id) {
            draftIdRef.current = id;
            setDraftId(id);
          }
          lastSavedSigRef.current = sig;
        })
        .catch(() => {
          // onSaveDraft reports failures; the dirty signature stays so it retries.
        });
    }, 1500);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, onSaveDraft, isSending, toChips, toInput, ccChips, ccInput, bccChips, bccInput, subject, body, attachments]);

  const handleSend = async () => {
    const payload = currentPayload();
    if (!payload.to.trim()) {
      onErrorToast('Please specify at least one recipient.');
      return;
    }
    setIsSending(true);
    isSendingRef.current = true;
    try {
      // Let any in-flight autosave finish first, or it recreates a residual
      // draft after the message is sent.
      const savedId = await saveQueueRef.current.drain();
      await onSend({ ...payload, draftId: savedId ?? draftIdRef.current });
      resetFields();
      onClose();
    } catch (err) {
      onErrorToast(err instanceof Error ? err.message : 'Send failed');
    } finally {
      setIsSending(false);
    }
  };

  const handleClose = () => {
    if (hasContent() && onSaveDraft && saveSignature() !== lastSavedSigRef.current) {
      const session = sessionRef.current;
      const payload = currentPayload();
      // Queue behind any in-flight autosave (no duplicate), but close now —
      // Save & close must not wait on a slow IMAP round trip.
      void saveQueueRef.current
        .enqueue(payload, draftIdRef.current, (p, id) => onSaveDraft(p, id))
        .then((id) => {
          if (!saveQueueRef.current.isCurrent(session)) return;
          if (id) {
            draftIdRef.current = id;
            setDraftId(id);
          }
        })
        .catch(() => {
          // onSaveDraft already reports failures.
        });
    }
    onClose();
  };

  // Modal a11y: Escape closes, initial focus moves inside, focus returns to opener.
  const dialogRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef<() => void>(() => {});
  closeRef.current = () => handleClose();

  useEffect(() => {
    if (!isOpen) return;
    const opener = document.activeElement as HTMLElement | null;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeRef.current();
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      if (opener && document.contains(opener)) opener.focus();
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const first = dialogRef.current?.querySelector<HTMLElement>(
      'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
    );
    first?.focus();
  }, [isOpen]);

  const handleScheduleSend = async (sendAt: Date) => {
    if (!onScheduleSend) {
      onErrorToast('Scheduling is unavailable.');
      return;
    }
    const payload = currentPayload();
    if (!payload.to.trim()) {
      onErrorToast('Please specify at least one recipient.');
      return;
    }
    if (payload.attachments.length > 0) {
      onErrorToast('Attachments cannot be scheduled yet; remove them or send now.');
      return;
    }
    if (!isFuture(sendAt)) {
      onErrorToast('Choose a time in the future.');
      return;
    }
    setShowScheduleMenu(false);
    setIsSending(true);
    isSendingRef.current = true;
    try {
      const savedId = await saveQueueRef.current.drain();
      await onScheduleSend({ ...payload, draftId: savedId ?? draftIdRef.current }, sendAt);
      resetFields();
      onClose();
    } catch (err) {
      onErrorToast(err instanceof Error ? err.message : 'Could not schedule message');
    } finally {
      setIsSending(false);
    }
  };

  const handleCustomSchedule = async () => {
    if (!customSchedule) return;
    const when = new Date(customSchedule);
    if (!isFuture(when)) {
      onErrorToast('Choose a time in the future.');
      return;
    }
    await handleScheduleSend(when);
  };

  if (!isOpen) return null;

  return (
    <div
      ref={dialogRef}
      role="dialog"
      aria-modal="true"
      aria-label={subject ? subject : 'New message'}
      className={`am-sheet fixed z-50 transition-[transform,opacity,width,height] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] border border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface)] flex flex-col shadow-gmail-modal select-none ${
        isMaximized
          ? 'inset-0 sm:inset-4 rounded-none sm:rounded-xl'
          : isMinimized
          ? 'bottom-0 right-2 w-[min(18rem,calc(100vw-1rem))] h-10 rounded-t-xl'
          : 'bottom-0 right-0 sm:bottom-4 sm:right-4 w-full sm:w-[min(560px,calc(100vw-2rem))] h-dvh sm:h-[540px] sm:max-h-[calc(100dvh-2rem)] rounded-none sm:rounded-xl'
      }`}
    >
      {/* 1. Modal Top Bar */}
      <div className="bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] px-2 sm:px-4 min-h-12 sm:h-10 py-1 sm:py-0 flex items-center justify-between select-none shrink-0 rounded-t-xl border-b border-[var(--border)] dark:border-[var(--border)] pt-[max(0.25rem,env(safe-area-inset-top))] sm:pt-0 gap-2">
        <span className="font-medium text-xs text-[var(--text)] dark:text-[var(--text)] truncate min-w-0">
          {subject ? subject : 'New message'}
        </span>
        <div className="flex items-center gap-1 shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
          <button
            onClick={() => setIsMinimized(!isMinimized)}
            className="p-1.5 h-10 w-10 min-h-10 sm:h-8 sm:w-8 sm:min-h-8 flex items-center justify-center hover:text-[var(--text)] dark:hover:text-[var(--text)] hover:bg-[var(--surface-muted)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
            title={isMinimized ? 'Expand' : 'Minimize'}
            aria-label={isMinimized ? 'Expand' : 'Minimize'}
          >
            <Minus aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
          </button>
          <button
            onClick={() => {
              setIsMaximized(!isMaximized);
              setIsMinimized(false);
            }}
            className="p-1.5 h-10 w-10 min-h-10 sm:h-8 sm:w-8 sm:min-h-8 flex items-center justify-center hover:text-[var(--text)] dark:hover:text-[var(--text)] hover:bg-[var(--surface-muted)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors hidden sm:flex"
            title={isMaximized ? 'Restore' : 'Maximize'}
            aria-label={isMaximized ? 'Restore' : 'Maximize'}
          >
            {isMaximized ? (
              <Minimize2 className="w-3.5 h-3.5 stroke-[1.5]" />
            ) : (
              <Maximize2 className="w-3.5 h-3.5 stroke-[1.5]" />
            )}
          </button>
          <button
            onClick={handleClose}
            className="p-1.5 h-10 w-10 min-h-10 sm:h-8 sm:w-8 sm:min-h-8 flex items-center justify-center hover:text-[var(--text)] dark:hover:text-[var(--text)] hover:bg-[var(--surface-muted)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
            title="Save & close" aria-label="Save & close"
          >
            <XIcon aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          </button>
        </div>
      </div>

      {!isMinimized && (
        <div className="flex-1 flex flex-col min-h-0 bg-[var(--surface)] dark:bg-[var(--surface)]">
          {/* 2. Recipients & Subject Inputs */}
          <div className="divide-y divide-[var(--surface-muted)] dark:divide-[var(--border)] text-xs">
            <RecipientRow
              label="To"
              field="to"
              chips={toChips}
              onRemoveChip={(idx) => setToChips((prev) => prev.filter((_, i) => i !== idx))}
              input={toInput}
              onInputChange={setToInput}
              onCommit={(val) => addRecipientChip('to', val)}
              onBackspaceEmpty={() => setToChips((prev) => prev.slice(0, -1))}
              placeholder={toChips.length === 0 ? 'Recipients' : ''}
            >
              <div className="flex items-center gap-2 text-[var(--text-secondary)] dark:text-[var(--text-muted)] shrink-0 font-medium">
                {!showCc && (
                  <button onClick={() => setShowCc(true)} className="hover:text-[var(--text)] dark:hover:text-[var(--text)] text-xs">
                    Cc
                  </button>
                )}
                {!showBcc && (
                  <button onClick={() => setShowBcc(true)} className="hover:text-[var(--text)] dark:hover:text-[var(--text)] text-xs">
                    Bcc
                  </button>
                )}
              </div>
            </RecipientRow>

            {showCc && (
              <RecipientRow
                label="Cc"
                placeholder="Cc"
                field="cc"
                chips={ccChips}
                onRemoveChip={(idx) => setCcChips((prev) => prev.filter((_, i) => i !== idx))}
                input={ccInput}
                onInputChange={setCcInput}
                onCommit={(val) => addRecipientChip('cc', val)}
              />
            )}

            {showBcc && (
              <RecipientRow
                label="Bcc"
                placeholder="Bcc"
                field="bcc"
                chips={bccChips}
                onRemoveChip={(idx) => setBccChips((prev) => prev.filter((_, i) => i !== idx))}
                input={bccInput}
                onInputChange={setBccInput}
                onCommit={(val) => addRecipientChip('bcc', val)}
              />
            )}

            {/* Subject Line */}
            <div className="flex items-center px-4 py-2 gap-2">
              <input
                type="text"
                value={subject}
                onChange={(e) => setSubject(e.target.value)}
                placeholder="Subject"
                aria-label="Subject"
                className="w-full bg-transparent border-none outline-none text-[var(--text)] dark:text-[var(--text)] text-xs font-medium placeholder:text-[var(--text-secondary)]"
              />
            </div>
          </div>

          {/* 3. Formatting Toolbar (Toggleable) */}
          {showFormatting && editor && (
            <div className="min-h-9 border-y border-[var(--border)] dark:border-[var(--border)] bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] px-3 flex flex-wrap items-center gap-1 select-none shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => editor.chain().focus().toggleBold().run()}
                className={`p-2 hover:bg-[var(--surface)] dark:hover:bg-[var(--surface)] rounded ${editor.isActive('bold') ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-gmail-blue dark:text-gmail-dark-blue-text' : ''}`}
                title="Bold" aria-label="Bold"
              >
                <Bold aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              </button>
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => editor.chain().focus().toggleItalic().run()}
                className={`p-1.5 hover:bg-[var(--surface)] dark:hover:bg-[var(--surface)] rounded ${editor.isActive('italic') ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-gmail-blue dark:text-gmail-dark-blue-text' : ''}`}
                title="Italic" aria-label="Italic"
              >
                <Italic aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              </button>
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => editor.chain().focus().toggleUnderline().run()}
                className={`p-1.5 hover:bg-[var(--surface)] dark:hover:bg-[var(--surface)] rounded ${editor.isActive('underline') ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-gmail-blue dark:text-gmail-dark-blue-text' : ''}`}
                title="Underline" aria-label="Underline"
              >
                <UnderlineIcon aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              </button>
              <div className="h-4 w-px bg-[var(--surface-muted)] dark:bg-[var(--surface-muted)] mx-1 shrink-0"></div>
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => editor.chain().focus().toggleBulletList().run()}
                className={`p-1.5 hover:bg-[var(--surface)] dark:hover:bg-[var(--surface)] rounded ${editor.isActive('bulletList') ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-gmail-blue dark:text-gmail-dark-blue-text' : ''}`}
                title="Bulleted list" aria-label="Bulleted list"
              >
                <List aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              </button>
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => editor.chain().focus().toggleOrderedList().run()}
                className={`p-1.5 hover:bg-[var(--surface)] dark:hover:bg-[var(--surface)] rounded ${editor.isActive('orderedList') ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-gmail-blue dark:text-gmail-dark-blue-text' : ''}`}
                title="Numbered list" aria-label="Numbered list"
              >
                <ListOrdered aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              </button>
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => editor.chain().focus().toggleCode().run()}
                className={`p-1.5 hover:bg-[var(--surface)] dark:hover:bg-[var(--surface)] rounded ${editor.isActive('code') ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-gmail-blue dark:text-gmail-dark-blue-text' : ''}`}
                title="Code" aria-label="Code"
              >
                <Code aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              </button>
            </div>
          )}

          {/* 4. Email Body Area */}
          <div className="flex-1 p-4 flex flex-col min-h-0 overflow-y-auto">
            <EditorContent editor={editor} className="flex-1 min-h-[140px]" />

            {/* Attached Files Chips */}
            {attachments.length > 0 && (
              <div className="pt-2 border-t border-[var(--border)] dark:border-[var(--border)] flex flex-wrap gap-2 max-h-24 overflow-y-auto">
                {attachments.map((file, idx) => (
                  <div
                    key={idx}
                    className="flex items-center gap-1.5 px-3 py-1 bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] rounded-lg text-xs border border-[var(--border)] dark:border-[var(--border)] text-[var(--text)] dark:text-[var(--text)]"
                  >
                    <Paperclip aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5] text-gmail-blue" />
                    <span className="truncate max-w-[140px] font-medium">{file.name}</span>
                    <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] tabular-nums">
                      ({formatFileSize(file.size)})
                    </span>
                    <button
                      onClick={() => removeAttachment(idx)}
                      className="text-[var(--text-secondary)] dark:text-[var(--text-muted)] hover:text-red-600 ml-1"
                      aria-label={`Remove ${file.name}`}
                    >
                      <XIcon aria-hidden="true" className="w-3 h-3 stroke-[1.5]" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>

          {/* Hidden File Input */}
          <input ref={fileInputRef} type="file" multiple className="hidden" onChange={handleFileChange} />

          {/* 5. Authentic Gmail Bottom Action Bar */}
          <div className="px-2 sm:px-4 py-2 sm:py-3 border-t border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface)] flex flex-wrap items-center justify-between gap-2 sm:gap-3 shrink-0 pb-[max(0.5rem,env(safe-area-inset-bottom))] sm:pb-3">
            {/* Left: Split Send Button & Toolbar Icons */}
            <div className="flex items-center gap-0.5 sm:gap-1.5 min-w-0">
              {/* Split Send Pill Button */}
              <div className="relative flex items-center mr-1 sm:mr-2 shrink-0" ref={scheduleMenuRef}>
                <button
                  onClick={handleSend}
                  disabled={isSending}
                  className="bg-[var(--primary)] hover:bg-[var(--primary-hover)] disabled:opacity-60 text-[var(--primary-text)] text-[13px] font-medium px-3 sm:px-4 h-10 sm:h-9 rounded-l-lg flex items-center gap-1.5 transition-colors"
                >
                  <Send aria-hidden="true" className="w-3.5 h-3.5" />
                  <span>{isSending ? 'Sending…' : 'Send'}</span>
                </button>
                <button
                  type="button"
                  onClick={() => setShowScheduleMenu((prev) => !prev)}
                  className="bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] h-10 sm:h-9 px-2 rounded-r-lg border-l border-[var(--primary-text)]/20 flex items-center justify-center transition-colors"
                  title="Schedule send" aria-label="Schedule send"
                >
                  <ChevronDown aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                </button>

                {/* Schedule Send Popup Menu */}
                {showScheduleMenu && (
                  <div className="absolute bottom-full left-0 mb-2 w-64 bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl shadow-gmail-modal border border-[var(--border)] dark:border-[var(--border)] py-2 z-50 text-xs text-[var(--text)] dark:text-[var(--text)]">
                    <div className="px-4 py-1.5 text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                      Schedule send
                    </div>
                    {schedulePresets().map((preset) => (
                      <button
                        key={preset.key}
                        onClick={() => handleScheduleSend(preset.at)}
                        className="w-full text-left px-4 py-2 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] flex items-center justify-between"
                      >
                        <span>{preset.label}</span>
                        <span className="text-[var(--text-secondary)] dark:text-[var(--text-muted)] font-mono text-xs">
                          {preset.at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}
                        </span>
                      </button>
                    ))}
                    <div className="border-t border-[var(--border)] dark:border-[var(--border)] mt-1 pt-2 px-4">
                      <label htmlFor="custom-schedule" className="block text-[var(--text-secondary)] dark:text-[var(--text-muted)] pb-1">Pick a date &amp; time</label>
                      <input
                        id="custom-schedule"
                        type="datetime-local"
                        value={customSchedule}
                        min={minDateTimeLocalValue()}
                        onChange={(e) => setCustomSchedule(e.target.value)}
                        className="w-full mb-2 px-2 py-1 rounded border border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface-muted)] text-xs text-[var(--text)] dark:text-[var(--text)]"
                      />
                      <button
                        onClick={handleCustomSchedule}
                        disabled={!customSchedule}
                        className="w-full mb-1 px-3 py-1.5 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] disabled:opacity-50 text-[var(--primary-text)] text-[13px] font-medium transition-colors"
                      >
                        {customSchedule
                          ? `Schedule for ${formatScheduleLabel(new Date(customSchedule))}`
                          : 'Schedule'}
                      </button>
                    </div>
                  </div>
                )}
              </div>

              {/* Formatting Toggle */}
              <button
                onClick={() => setShowFormatting(!showFormatting)}
                className={`p-2 rounded-full transition-colors ${
                  showFormatting
                    ? 'bg-[var(--accent-soft)] dark:bg-[var(--accent)] text-gmail-blue dark:text-gmail-dark-blue-text'
                    : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)]'
                }`}
                title="Formatting options" aria-label="Formatting options"
              >
                <UnderlineIcon aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              {/* Attach File */}
              <button
                onClick={() => fileInputRef.current?.click()}
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
                title={`Attach files (Max ${planLimitMb}MB)`}
              >
                <Paperclip aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              {/* Insert Link */}
              <button
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors hidden sm:flex"
                title="Insert link" aria-label="Insert link"
              >
                <Link2 className="w-4 h-4 stroke-[1.5]" />
              </button>

              {/* Insert Emoji */}
              <button
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors hidden sm:flex"
                title="Insert emoji" aria-label="Insert emoji"
              >
                <Smile aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              {/* Insert Files using Drive */}
              <button
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors hidden sm:flex"
                title="Insert files from Storage Box" aria-label="Insert files from Storage Box"
              >
                <HardDrive aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              {/* Insert Photo */}
              <button
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors hidden md:flex"
                title="Insert photo" aria-label="Insert photo"
              >
                <Image aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              {/* Confidential Mode */}
              <button
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors hidden md:flex"
                title="Toggle confidential mode" aria-label="Toggle confidential mode"
              >
                <Lock aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
            </div>

            {/* Right: Discard Draft */}
            <button
              onClick={() => {
                setConfirmDiscard(true);
              }}
              className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-red-600 dark:hover:text-red-400 hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
              title="Discard draft" aria-label="Discard draft"
            >
              <Trash2 className="w-4 h-4 stroke-[1.5]" />
            </button>
          </div>
        </div>
      )}

      <ConfirmDialog
        open={confirmDiscard}
        message="Discard this draft?"
        actionText="Discard"
        onConfirm={async () => {
          setConfirmDiscard(false);
          // Drain pending autosaves first, or one recreates the discarded draft.
          const savedId = await saveQueueRef.current.drain();
          const id = savedId ?? draftIdRef.current ?? draftId;
          if (id) onDiscardDraft?.(id);
          resetFields();
          onClose();
        }}
        onCancel={() => setConfirmDiscard(false)}
      />
    </div>
  );
};
