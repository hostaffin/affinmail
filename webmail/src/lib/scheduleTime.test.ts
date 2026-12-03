import { describe, expect, it } from 'vitest';
import {
  formatScheduleLabel,
  isFuture,
  minDateTimeLocalValue,
  schedulePresets,
  toDateTimeLocalValue,
  toRfc3339,
} from './scheduleTime';

describe('scheduleTime', () => {
  const now = new Date('2026-12-03T10:00:00'); // Thursday

  it('offers tomorrow and next-Monday presets in the future', () => {
    const presets = schedulePresets(now);
    const labels = presets.map((p) => p.label);
    expect(labels).toContain('Tomorrow morning');
    expect(labels).toContain('Tomorrow afternoon');
    expect(labels).toContain('Tomorrow evening');
    expect(labels).toContain('Monday morning');
    for (const p of presets) {
      expect(p.at.getTime()).toBeGreaterThan(now.getTime());
    }
    const monday = presets.find((p) => p.key === 'monday-morning')!;
    expect(monday.at.getDay()).toBe(1);
    expect(monday.at.getHours()).toBe(8);
  });

  it('everything but Monday morning is tomorrow', () => {
    const presets = schedulePresets(now);
    const tomorrowMorning = presets.find((p) => p.key === 'tomorrow-morning')!;
    const expected = new Date(now);
    expected.setDate(expected.getDate() + 1);
    expected.setHours(8, 0, 0, 0);
    expect(tomorrowMorning.at.getTime()).toBe(expected.getTime());
  });

  it('rolls Monday morning to the next week once this Monday 08:00 has passed', () => {
    const lateMonday = new Date('2026-12-07T09:00:00'); // Monday 09:00
    const presets = schedulePresets(lateMonday);
    const monday = presets.find((p) => p.key === 'monday-morning');
    expect(monday).toBeDefined();
    expect(monday!.at.getDay()).toBe(1);
    expect(monday!.at.getHours()).toBe(8);
    expect(monday!.at.getTime()).toBeGreaterThan(lateMonday.getTime());
    // Exactly 7 days later than the same-day 08:00 slot.
    expect(monday!.at.getDate()).toBe(14);
  });

  it('rejects past and accepts future times', () => {
    expect(isFuture(new Date('2026-12-03T09:00:00'), now)).toBe(false);
    expect(isFuture(new Date('2026-12-03T11:00:00'), now)).toBe(true);
  });

  it('formats labels relative to today', () => {
    const tomorrow = new Date(now);
    tomorrow.setDate(tomorrow.getDate() + 1);
    tomorrow.setHours(8, 0, 0, 0);
    expect(formatScheduleLabel(tomorrow, now)).toMatch(/^Tomorrow, /);
    const later = new Date('2026-12-15T14:30:00');
    expect(formatScheduleLabel(later, now)).toContain('Dec');
  });

  it('produces local datetime values the input understands', () => {
    expect(toDateTimeLocalValue(new Date('2026-12-03T08:05:00'))).toBe('2026-12-03T08:05');
    expect(minDateTimeLocalValue(now)).toBe('2026-12-03T10:01');
  });

  it('serializes with a timezone offset', () => {
    const iso = toRfc3339(new Date('2026-12-03T10:00:00'));
    expect(iso).toMatch(/^2026-12-03T10:00:00[+-]\d{2}:\d{2}$/);
  });
});
