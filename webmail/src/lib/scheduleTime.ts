// Pure helpers for the schedule-send menu. Kept dependency-free so they can be
// unit tested without React.

export interface SchedulePreset {
  key: string;
  label: string;
  at: Date;
}

function atTime(day: Date, hour: number, minute = 0): Date {
  const d = new Date(day);
  d.setHours(hour, minute, 0, 0);
  return d;
}

function addDays(day: Date, n: number): Date {
  const d = new Date(day);
  d.setDate(d.getDate() + n);
  return d;
}

/** The next Monday at 08:00 strictly after `now` (includes today if still ahead). */
function nextMondayMorning(now: Date): Date {
  const daysUntilMonday = (1 - now.getDay() + 7) % 7;
  let candidate = atTime(addDays(now, daysUntilMonday), 8);
  if (candidate.getTime() <= now.getTime()) {
    candidate = atTime(addDays(now, daysUntilMonday + 7), 8);
  }
  return candidate;
}

/** Presets shown in the schedule menu, based on the current clock. */
export function schedulePresets(now: Date = new Date()): SchedulePreset[] {
  const tomorrow = addDays(now, 1);
  const presets: SchedulePreset[] = [
    { key: 'tomorrow-morning', label: 'Tomorrow morning', at: atTime(tomorrow, 8) },
    { key: 'tomorrow-afternoon', label: 'Tomorrow afternoon', at: atTime(tomorrow, 13) },
    { key: 'tomorrow-evening', label: 'Tomorrow evening', at: atTime(tomorrow, 18) },
    { key: 'monday-morning', label: 'Monday morning', at: nextMondayMorning(now) },
  ];
  return presets.filter((p) => p.at.getTime() > now.getTime());
}

/** Format a Date as an RFC 3339 string with the local timezone offset. */
export function toRfc3339(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  const offset = -date.getTimezoneOffset();
  const sign = offset >= 0 ? '+' : '-';
  const abs = Math.abs(offset);
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}` +
    `T${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}` +
    `${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`
  );
}

/** True when the value is a valid date strictly in the future. */
export function isFuture(date: Date, now: Date = new Date()): boolean {
  return !Number.isNaN(date.getTime()) && date.getTime() > now.getTime();
}

/** Human label for a chosen send time, e.g. "Tomorrow, 8:00 AM". */
export function formatScheduleLabel(date: Date, now: Date = new Date()): string {
  const sameDay = date.toDateString() === now.toDateString();
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  const isTomorrow = date.toDateString() === tomorrow.toDateString();
  const time = date.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  if (sameDay) return `Today, ${time}`;
  if (isTomorrow) return `Tomorrow, ${time}`;
  return `${date.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' })}, ${time}`;
}

/** value for <input type="datetime-local"> (local time, no timezone). */
export function toDateTimeLocalValue(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** Minimum value for a future-only datetime-local input. */
export function minDateTimeLocalValue(now: Date = new Date()): string {
  const d = new Date(now.getTime() + 60_000);
  return toDateTimeLocalValue(d);
}
