import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { CalendarDays, ChevronLeft, ChevronRight, Clock, MapPin, Plus, Trash2, Users, X } from 'lucide-react';
import {
  CalCalendar,
  CalEvent,
  CalEventInput,
  createEvent,
  deleteEvent,
  listCalendars,
  queryEvents,
  updateEvent,
} from '../lib/collab';
import { getAuth } from '../lib/jmap';
import { ConfirmDialog } from './ConfirmDialog';

interface CalendarViewProps {
  onNotify: (message: string, type?: 'error' | 'success' | 'info') => void;
}

type Mode = 'month' | 'list';

interface FormState {
  id?: string;
  title: string;
  date: string;
  time: string;
  minutes: number;
  description: string;
  location: string;
  invitees: string;
  recurrence: 'none' | 'daily' | 'weekly' | 'monthly' | 'yearly';
  count: string;
}

function todayInput(): string {
  const now = new Date();
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

const EMPTY_FORM: FormState = {
  title: '',
  date: todayInput(),
  time: '10:00',
  minutes: 60,
  description: '',
  location: '',
  invitees: '',
  recurrence: 'none',
  count: '',
};

function pad(n: number): string {
  return String(n).padStart(2, '0');
}

function localDateTime(date: string, time: string): string {
  return `${date}T${time.length === 5 ? `${time}:00` : time}`;
}

function timeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
}

function eventDate(event: CalEvent): Date {
  return new Date(event.allDay ? `${event.start}T00:00:00` : event.start);
}

function durationMinutes(duration: string): number {
  const match = /^P(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?)?$/.exec(duration || '');
  if (!match) return 60;
  return Number(match[1] ?? 0) * 1440 + Number(match[2] ?? 0) * 60 + Number(match[3] ?? 0);
}

function toDuration(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return `PT${h > 0 ? `${h}H` : ''}${m > 0 ? `${m}M` : ''}` || 'PT0M';
}

function monthMatrix(cursor: Date): Date[] {
  const first = new Date(cursor.getFullYear(), cursor.getMonth(), 1);
  const offset = (first.getDay() + 6) % 7; // Monday-first grid
  const start = new Date(first);
  start.setDate(1 - offset);
  return Array.from({ length: 42 }, (_, i) => {
    const d = new Date(start);
    d.setDate(start.getDate() + i);
    return d;
  });
}

function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

export const CalendarView: React.FC<CalendarViewProps> = ({ onNotify }) => {
  const [calendars, setCalendars] = useState<CalCalendar[]>([]);
  const [events, setEvents] = useState<CalEvent[]>([]);
  const [mode, setMode] = useState<Mode>('month');
  const [cursor, setCursor] = useState(() => new Date());
  const [form, setForm] = useState<FormState | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<CalEvent | null>(null);

  // Calendar event dialog a11y: Escape closes, initial focus moves inside,
  // focus returns to opener on close.
  const dialogRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!form) return;
    const opener = document.activeElement as HTMLElement | null;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setForm(null);
    };
    document.addEventListener('keydown', onKey);
    const first = dialogRef.current?.querySelector<HTMLElement>(
      'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
    );
    first?.focus();
    return () => {
      document.removeEventListener('keydown', onKey);
      if (opener && document.contains(opener)) opener.focus();
    };
  }, [form]);

  const load = useCallback(async () => {
    try {
      const [books, list] = await Promise.all([listCalendars(), queryEvents()]);
      setCalendars(books);
      setEvents(list);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not load calendar', 'error');
    }
  }, [onNotify]);

  useEffect(() => {
    load();
  }, [load]);

  const days = useMemo(() => monthMatrix(cursor), [cursor]);
  const monthLabel = cursor.toLocaleDateString([], { month: 'long', year: 'numeric' });
  const upcoming = useMemo(
    () => events.filter((e) => eventDate(e).getTime() >= new Date(new Date().setHours(0, 0, 0, 0)).getTime()),
    [events]
  );

  const openCreate = (date?: Date) => {
    setForm({
      ...EMPTY_FORM,
      date: date
        ? `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
        : todayInput(),
      time: '10:00',
    });
  };

  const openEdit = (event: CalEvent) => {
    const start = eventDate(event);
    setForm({
      id: event.id,
      title: event.title,
      date: `${start.getFullYear()}-${pad(start.getMonth() + 1)}-${pad(start.getDate())}`,
      time: `${pad(start.getHours())}:${pad(start.getMinutes())}`,
      minutes: durationMinutes(event.duration),
      description: event.description ?? '',
      location: event.location ?? '',
      invitees: event.participants.map((p) => p.email).join(', '),
      recurrence: event.recurrence?.frequency ?? 'none',
      count: event.recurrence?.count ? String(event.recurrence.count) : '',
    });
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!form) return;
    if (!form.title.trim()) {
      onNotify('Event needs a title', 'error');
      return;
    }
    if (!(form.minutes > 0)) {
      onNotify('Duration must be at least 1 minute', 'error');
      return;
    }
    const ownDomain = (getAuth()?.email.split('@')[1] ?? '').toLowerCase();
    const emails = form.invitees
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    const foreign = emails.filter((email) => ownDomain && email.split('@')[1]?.toLowerCase() !== ownDomain);
    if (foreign.length > 0) {
      onNotify(`Invitees must be ${ownDomain} users: ${foreign.join(', ')}`, 'error');
      return;
    }

    const input: CalEventInput = {
      calendarId: calendars[0]?.id,
      title: form.title.trim(),
      start: localDateTime(form.date, form.time),
      duration: toDuration(form.minutes),
      timeZone: timeZone(),
      description: form.description.trim() || undefined,
      location: form.location.trim() || undefined,
      participants: emails.map((email) => ({ email })),
      recurrence:
        form.recurrence === 'none'
          ? undefined
          : {
              frequency: form.recurrence,
              interval: 1,
              count: Number(form.count) > 0 ? Number(form.count) : undefined,
            },
    };
    setBusy(true);
    try {
      if (form.id) await updateEvent(form.id, input);
      else await createEvent(input);
      onNotify(form.id ? 'Event updated' : 'Event created', 'success');
      setForm(null);
      await load();
    } catch (err) {
      onNotify(err instanceof Error ? err.message : 'Could not save event', 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (event: CalEvent) => {
    setConfirmDelete(event);
  };

  const eventsForDay = (day: Date) => events.filter((e) => sameDay(eventDate(e), day));

  return (
    <div className="flex-1 flex flex-col min-h-0 bg-[var(--surface)] dark:bg-[var(--surface)]">
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 sm:px-6 py-2 sm:py-3 border-b border-[var(--border)] dark:border-[var(--border)] shrink-0">
        <div className="flex flex-wrap items-center gap-1 sm:gap-2 min-w-0">
          <CalendarDays aria-hidden="true" className="w-5 h-5 stroke-[1.5] shrink-0 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]" />
          <h2 className="text-base font-medium text-[var(--text)] dark:text-[var(--text)]">Calendar</h2>
          <div className="flex items-center gap-0.5 sm:gap-1 sm:ml-2">
            <button
              onClick={() => setCursor(new Date(cursor.getFullYear(), cursor.getMonth() - 1, 1))}
              className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center rounded-md text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 transition-colors"
              title="Previous month" aria-label="Previous month"
            >
              <ChevronLeft aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>
            <span className="text-xs sm:text-sm font-medium min-w-[7.5rem] text-center tabular-nums text-[var(--text)] dark:text-[var(--text)]">
              {monthLabel}
            </span>
            <button
              onClick={() => setCursor(new Date(cursor.getFullYear(), cursor.getMonth() + 1, 1))}
              className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center rounded-md text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 transition-colors"
              title="Next month" aria-label="Next month"
            >
              <ChevronRight aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            </button>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex rounded-lg bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] p-0.5">
            <button
              onClick={() => setMode('month')}
              className={`px-3 h-9 sm:h-8 rounded-md text-xs font-medium transition-colors ${mode === 'month' ? 'bg-[var(--surface)] dark:bg-[var(--surface)] text-[var(--text)] dark:text-[var(--text)] border border-[var(--border)] dark:border-[var(--border)]' : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-[var(--text)] dark:hover:text-[var(--text)]'}`}
            >
              Month
            </button>
            <button
              onClick={() => setMode('list')}
              className={`px-3 h-9 sm:h-8 rounded-md text-xs font-medium transition-colors ${mode === 'list' ? 'bg-[var(--surface)] dark:bg-[var(--surface)] text-[var(--text)] dark:text-[var(--text)] border border-[var(--border)] dark:border-[var(--border)]' : 'text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:text-[var(--text)] dark:hover:text-[var(--text)]'}`}
            >
              Agenda
            </button>
          </div>
          <button
            onClick={() => openCreate()}
            className="flex items-center gap-1.5 h-9 sm:h-8 px-3 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium"
          >
            <Plus aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
            <span>New event</span>
          </button>
        </div>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto overflow-x-hidden p-2 sm:p-5">
  {mode === 'month' ? (
    events.length === 0 ? (
      <div className="flex-1 flex flex-col items-center justify-center p-12 text-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] bg-[var(--surface)] dark:bg-[var(--surface)]">
        <div className="w-16 h-16 rounded-full bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] flex items-center justify-center mb-4 text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
          <CalendarDays aria-hidden="true" className="w-8 h-8 stroke-[1.5]" />
        </div>
        <h3 className="font-medium text-base text-[var(--text)] dark:text-[var(--text)]">No events scheduled</h3>
        <p className="text-sm text-[var(--text-secondary)] dark:text-[var(--text-muted)] mt-2 max-w-sm">
          Create an event to add it to your calendar.
        </p>
      </div>
    ) : (
      <div className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] overflow-hidden">
            <div className="grid grid-cols-7 bg-[var(--canvas)] dark:bg-[var(--canvas)] text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              {['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'].map((d) => (
                <div key={d} className="px-0.5 sm:px-2 py-1.5 text-center">
                  <span className="sm:hidden">{d.charAt(0)}</span>
                  <span className="hidden sm:inline">{d}</span>
                </div>
              ))}
            </div>
            <div className="grid grid-cols-7">
              {days.map((day) => {
                const inMonth = day.getMonth() === cursor.getMonth();
                const isToday = sameDay(day, new Date());
                return (
                  <div
                    key={day.toISOString()}
                    className={`min-h-[64px] sm:min-h-[92px] min-w-0 border-t border-r border-[var(--border)] dark:border-[var(--border)] p-0.5 sm:p-1.5 text-xs overflow-hidden ${
                      inMonth ? 'bg-[var(--surface)] dark:bg-[var(--surface)]' : 'bg-[var(--canvas)] dark:bg-[var(--canvas)]'
                    }`}
                    onDoubleClick={() => openCreate(day)}
                  >
                    <div className="flex items-center justify-between mb-1">
                      <span
                        className={`w-6 h-6 flex items-center justify-center rounded-full text-xs ${
                          isToday ? 'bg-gmail-blue dark:bg-[var(--accent)] text-white dark:text-[var(--primary-text)] font-medium' : inMonth ? 'text-[var(--text)] dark:text-[var(--text)]' : 'text-[var(--text-muted)]'
                        }`}
                      >
                        {day.getDate()}
                      </span>
                    </div>
                    <div className="space-y-0.5">
                      {eventsForDay(day).slice(0, 3).map((event) => (
                        <button
                          key={event.id}
                          onClick={() => openEdit(event)}
                          className="w-full text-left pl-1 sm:pl-1.5 pr-0.5 sm:pr-1 py-0.5 rounded border-l-2 border-l-gmail-blue dark:border-l-gmail-dark-blue-text bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] text-[var(--text)] dark:text-[var(--text)] text-xs truncate hover:bg-[var(--surface-muted)] dark:hover:bg-[var(--surface-muted)] transition-colors"
                          title={event.title}
                        >
                          <span className="hidden sm:inline">
                            {event.allDay ? '' : `${pad(eventDate(event).getHours())}:${pad(eventDate(event).getMinutes())} `}
                          </span>
                          {event.title}
                        </button>
                      ))}
                      {eventsForDay(day).length > 3 && (
                        <div className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] px-1">
                          +{eventsForDay(day).length - 3} more
                        </div>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )) : (
          <div className="space-y-2">
            {upcoming.length === 0 && (
              <p className="text-sm text-[var(--text-secondary)] dark:text-[var(--text-muted)] py-8 text-center">No upcoming events.</p>
            )}
            {upcoming.map((event) => (
              <div
                key={event.id}
                className="rounded-xl border border-[var(--border)] dark:border-[var(--border)] p-4 flex items-start justify-between gap-3"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="text-xs font-medium text-[var(--text)] dark:text-[var(--text)] truncate">{event.title}</span>
                    {event.recurrence && (
                      <span className="text-xs px-1.5 py-0.5 rounded bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                        {event.recurrence.frequency}
                      </span>
                    )}
                  </div>
                  <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)]">
                    <span className="flex items-center gap-1">
                      <Clock aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                      {event.allDay
                        ? eventDate(event).toLocaleDateString()
                        : `${eventDate(event).toLocaleDateString()} ${pad(eventDate(event).getHours())}:${pad(eventDate(event).getMinutes())}`}
                      {' · '}
                      {durationMinutes(event.duration)} min
                    </span>
                    {event.location && (
                      <span className="flex items-center gap-1">
                        <MapPin aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                        {event.location}
                      </span>
                    )}
                    {event.participants.length > 0 && (
                      <span className="flex items-center gap-1">
                        <Users aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                        {event.participants.map((p) => p.email).join(', ')}
                      </span>
                    )}
                  </div>
                  {event.description && (
                    <p className="mt-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)] line-clamp-2">{event.description}</p>
                  )}
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  <button
                    onClick={() => openEdit(event)}
                    className="h-8 px-3 rounded-lg text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-black/5 dark:hover:bg-[var(--surface)]/10 text-xs font-medium transition-colors"
                  >
                    Edit
                  </button>
                  <button
                    onClick={() => remove(event)}
                    className="p-1.5 rounded-md text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-red-50 dark:hover:bg-red-900/20 hover:text-red-600 dark:hover:text-red-400 transition-colors"
                    title="Delete event" aria-label="Delete event"
                  >
                    <Trash2 className="w-4 h-4 stroke-[1.5]" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {form && (
        <div ref={dialogRef} className="am-fade fixed inset-0 z-50 flex items-end sm:items-center justify-center bg-black/40 p-0 sm:p-4" role="dialog" aria-modal="true" aria-label={form.id ? 'Edit event' : 'New event'}>
          <form
            onSubmit={submit}
            className="am-sheet sm:am-pop w-full sm:max-w-lg bg-[var(--surface)] dark:bg-[var(--surface)] rounded-t-2xl sm:rounded-xl border border-[var(--border)] dark:border-[var(--border)] shadow-gmail-modal p-5 space-y-3 max-h-[90vh] overflow-y-auto"
          >
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-medium text-[var(--text)] dark:text-[var(--text)]">
                {form.id ? 'Edit event' : 'New event'}
              </h3>
              <button type="button" onClick={() => setForm(null)} className="p-1 rounded-md hover:bg-black/5 dark:hover:bg-[var(--surface)]/10" aria-label="Close">
                <X aria-hidden="true" className="w-4 h-4 stroke-[1.5] text-[var(--text-secondary)] dark:text-[var(--text-secondary)]" />
              </button>
            </div>

            <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              Title
              <input
                autoFocus
                value={form.title}
                onChange={(e) => setForm({ ...form, title: e.target.value })}
                className="mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
              />
            </label>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                Date
                <input
                  type="date"
                  value={form.date}
                  onChange={(e) => setForm({ ...form, date: e.target.value })}
                  className="mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
                />
              </label>
              <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                Start time
                <input
                  type="time"
                  value={form.time}
                  onChange={(e) => setForm({ ...form, time: e.target.value })}
                  className="mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
                />
              </label>
              <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                Duration (minutes)
                <input
                  type="number"
                  min={5}
                  step={5}
                  value={form.minutes}
                  onChange={(e) => setForm({ ...form, minutes: Number(e.target.value) })}
                  className="mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
                />
              </label>
              <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                Repeat
                <select
                  value={form.recurrence}
                  onChange={(e) => setForm({ ...form, recurrence: e.target.value as FormState['recurrence'] })}
                  className="mt-1 w-full h-9 px-2 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
                >
                  <option value="none">None</option>
                  <option value="daily">Daily</option>
                  <option value="weekly">Weekly</option>
                  <option value="monthly">Monthly</option>
                  <option value="yearly">Yearly</option>
                </select>
              </label>
            </div>

            {form.recurrence !== 'none' && (
              <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
                Occurrences (blank = forever)
                <input
                  type="number"
                  min={1}
                  value={form.count}
                  onChange={(e) => setForm({ ...form, count: e.target.value })}
                  className="mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
                />
              </label>
            )}

            <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              Location
              <input
                value={form.location}
                onChange={(e) => setForm({ ...form, location: e.target.value })}
                className="mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
              />
            </label>

            <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              Invitees (comma separated local users)
              <input
                value={form.invitees}
                onChange={(e) => setForm({ ...form, invitees: e.target.value })}
                placeholder="bob@affinmail.local"
                className="mt-1 w-full h-9 px-3 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)]"
              />
            </label>

            <label className="block text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              Description
              <textarea
                value={form.description}
                onChange={(e) => setForm({ ...form, description: e.target.value })}
                rows={3}
                className="mt-1 w-full px-3 py-2 rounded-lg border border-[var(--border)] dark:border-[var(--border)] bg-transparent text-sm text-[var(--text)] dark:text-[var(--text)] outline-none focus:border-[var(--primary)] resize-none"
              />
            </label>

            <div className="flex items-center justify-between pt-1">
              {form.id ? (
                <button
                  type="button"
                  onClick={() => {
                    const existing = events.find((e) => e.id === form.id);
                    setForm(null);
                    if (existing) remove(existing);
                  }}
                  className="text-xs font-medium text-red-600 dark:text-red-400 hover:underline"
                >
                  Delete
                </button>
              ) : (
                <span />
              )}
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setForm(null)}
                  className="h-9 px-4 rounded-lg border border-[var(--border)] dark:border-[var(--border)] text-xs font-medium text-[var(--text-secondary)] dark:text-[var(--text-secondary)]"
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  disabled={busy}
                  className="h-9 px-4 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] transition-colors text-[var(--primary-text)] text-[13px] font-medium disabled:opacity-60"
                >
                  {busy ? 'Saving…' : form.id ? 'Save' : 'Create event'}
                </button>
              </div>
            </div>
          </form>
        </div>
      )}

      <ConfirmDialog
        open={confirmDelete !== null}
        message={`Delete "${confirmDelete?.title}"?`}
        actionText="Delete"
        onConfirm={async () => {
          const event = confirmDelete;
          setConfirmDelete(null);
          if (!event) return;
          try {
            await deleteEvent(event.id);
            setEvents((prev) => prev.filter((e) => e.id !== event.id));
            onNotify('Event deleted', 'info');
          } catch (err) {
            onNotify(err instanceof Error ? err.message : 'Could not delete event', 'error');
          }
        }}
        onCancel={() => setConfirmDelete(null)}
      />
    </div>
  );
};
