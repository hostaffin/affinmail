import React, { useState } from 'react';
import { Clock, Trash2, Pencil, X, Check } from 'lucide-react';
import { ScheduledMessage } from '../lib/scheduled';
import {
  formatScheduleLabel,
  isFuture,
  minDateTimeLocalValue,
  toDateTimeLocalValue,
} from '../lib/scheduleTime';

interface ScheduledViewProps {
  messages: ScheduledMessage[];
  loading: boolean;
  onCancel: (id: string) => Promise<void> | void;
  onReschedule: (id: string, sendAt: Date) => Promise<void> | void;
  onCompose: () => void;
  onRefresh: () => void;
}

const STATUS_STYLE: Record<string, string> = {
  pending: 'bg-[var(--accent-soft)] text-[var(--accent)] dark:bg-[var(--accent)] dark:text-[var(--accent)]',
  sent: 'bg-[var(--success-soft)] text-[var(--success-text)] dark:bg-[var(--success-text)] dark:text-[var(--success-soft)]',
  failed: 'bg-[var(--danger-soft)] text-[var(--danger)] dark:bg-[#5C1A17] dark:text-[var(--danger)]',
  cancelled: 'bg-[var(--surface-muted)] text-[var(--text-muted)] dark:bg-[var(--surface-muted)] dark:text-[var(--text-muted)]',
};

export const ScheduledView: React.FC<ScheduledViewProps> = ({
  messages,
  loading,
  onCancel,
  onReschedule,
  onCompose,
  onRefresh,
}) => {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editValue, setEditValue] = useState('');
  const [busyId, setBusyId] = useState<string | null>(null);

  const pending = messages.filter((m) => m.status === 'pending');

  const beginEdit = (m: ScheduledMessage) => {
    setEditingId(m.id);
    setEditValue(toDateTimeLocalValue(new Date(m.sendAt)));
  };

  const saveEdit = async (m: ScheduledMessage) => {
    const when = new Date(editValue);
    if (!isFuture(when)) return;
    setBusyId(m.id);
    try {
      await onReschedule(m.id, when);
      setEditingId(null);
    } finally {
      setBusyId(null);
    }
  };

  const cancel = async (m: ScheduledMessage) => {
    setBusyId(m.id);
    try {
      await onCancel(m.id);
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="flex-1 flex flex-col min-h-0 overflow-y-auto">
      <div className="flex items-center justify-between px-4 py-3 border-b border-[var(--border)] dark:border-[var(--border)]">
        <div className="flex items-center gap-2 text-[var(--text)] dark:text-[var(--text)]">
          <Clock aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
          <span className="text-sm font-medium">Scheduled</span>
          <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
            {pending.length} pending
          </span>
        </div>
        <div className="flex items-center gap-2">
          <button
            onClick={onRefresh}
            className="h-8 px-3 rounded-md border border-[var(--text-secondary)] dark:border-[var(--text-muted)] text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)]"
          >
            Refresh
          </button>
          <button
            onClick={onCompose}
            className="h-8 px-3 rounded-md bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium"
          >
            New message
          </button>
        </div>
      </div>

      {loading ? (
        <div className="px-4 py-8 text-sm text-[var(--text-secondary)] dark:text-[var(--text-muted)]">Loading scheduled messages…</div>
      ) : messages.length === 0 ? (
        <div className="px-4 py-10 text-center text-sm text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
          Nothing scheduled. Use the arrow next to Send to schedule a message.
        </div>
      ) : (
        <ul className="divide-y divide-[var(--border)] dark:divide-[var(--border)]">
          {messages.map((m) => {
            const canEdit = m.status === 'pending';
            const when = new Date(m.sendAt);
            return (
              <li key={m.id} className="px-4 py-3 flex flex-col gap-1">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)] truncate">
                      {m.subject || '(no subject)'}
                    </div>
                    <div className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] truncate">
                      To: {[...m.to, ...m.cc, ...m.bcc].join(', ') || '(no recipients)'}
                    </div>
                  </div>
                  <span className={`shrink-0 px-2 py-0.5 rounded-md text-[10px] font-medium uppercase ${STATUS_STYLE[m.status] ?? STATUS_STYLE.cancelled}`}>
                    {m.status}
                  </span>
                </div>

                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                    <Clock aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                    <span>{formatScheduleLabel(when)}</span>
                    <span className="font-mono">({when.toLocaleString()})</span>
                  </div>

                  {canEdit && (
                    <div className="flex items-center gap-1.5">
                      {editingId === m.id ? (
                        <>
                          <input
                            type="datetime-local"
                            value={editValue}
                            min={minDateTimeLocalValue()}
                            onChange={(e) => setEditValue(e.target.value)}
                            aria-label="Scheduled time"
                            className="px-2 py-1 rounded border border-[var(--border)] dark:border-[var(--border)] bg-[var(--surface)] dark:bg-[var(--surface-muted)] text-xs text-[var(--text)] dark:text-[var(--text)]"
                          />
                          <button
                            onClick={() => saveEdit(m)}
                            disabled={busyId === m.id || !isFuture(new Date(editValue))}
                            className="h-10 w-10 flex items-center justify-center rounded-full text-[var(--success-text)] hover:bg-[var(--success-soft)] disabled:opacity-40"
                            title="Save new time" aria-label="Save new time"
                          >
                            <Check aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                          </button>
                          <button
                            onClick={() => setEditingId(null)}
                            className="h-10 w-10 flex items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)]"
                            title="Cancel edit" aria-label="Cancel edit"
                          >
                            <X aria-hidden="true" className="w-5 h-5 stroke-[1.5]" />
                          </button>
                        </>
                      ) : (
                        <>
                          <button
                            onClick={() => beginEdit(m)}
                            className="h-7 px-2 flex items-center gap-1 rounded-md text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)]"
                            title="Edit send time" aria-label="Edit send time"
                          >
                            <Pencil aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                            Edit time
                          </button>
                          <button
                            onClick={() => cancel(m)}
                            disabled={busyId === m.id}
                            className="h-7 px-2 flex items-center gap-1 rounded-md text-xs text-[var(--danger)] hover:bg-[var(--danger-soft)] disabled:opacity-40"
                            title="Cancel scheduled send" aria-label="Cancel scheduled send"
                          >
                            <Trash2 className="w-3.5 h-3.5 stroke-[1.5]" />
                            Cancel
                          </button>
                        </>
                      )}
                    </div>
                  )}
                </div>

                {m.lastError && (
                  <div className="text-xs text-[var(--danger)] dark:text-[var(--danger)]">Error: {m.lastError}</div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
};
