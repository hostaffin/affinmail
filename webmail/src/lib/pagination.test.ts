import { describe, expect, it } from 'vitest';
import { paginate } from './pagination';
describe('paginate', () => {
  it('slices and clamps page', () => {
    const items = Array.from({ length: 60 }, (_, i) => i + 1);
    expect(paginate(items, 2, 25).pageItems[0]).toBe(26);
    expect(paginate(items, 99, 25)).toMatchObject({ page: 3, start: 51, end: 60, totalPages: 3 });
    expect(paginate([], 4, 25)).toMatchObject({ page: 1, start: 0, end: 0, total: 0 });
  });
});
