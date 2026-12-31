import { describe, expect, it } from 'vitest';
import { DraftSaveQueue } from './draftSaveQueue';

describe('DraftSaveQueue', () => {
  it('serializes overlapping autosaves and chains the draft id (no duplicates)', async () => {
    const queue = new DraftSaveQueue<string>();
    const seen: Array<string | undefined> = [];
    let releaseFirst: () => void = () => {};
    const firstGate = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });
    let counter = 0;
    const save = async (_payload: string, draftId: string | undefined) => {
      seen.push(draftId);
      counter += 1;
      if (counter === 1) await firstGate;
      return `Drafts:${counter}`;
    };

    // Three autosaves fire while the first is still in flight, all starting
    // from no draft — the exact duplicate-draft scenario.
    const p1 = queue.enqueue('a', undefined, save);
    const p2 = queue.enqueue('ab', undefined, save);
    const p3 = queue.enqueue('abc', undefined, save);
    releaseFirst();

    await expect(p1).resolves.toBe('Drafts:1');
    await expect(p2).resolves.toBe('Drafts:2');
    await expect(p3).resolves.toBe('Drafts:3');
    // Each later save replaced the previous draft instead of creating a copy.
    expect(seen).toEqual([undefined, 'Drafts:1', 'Drafts:2']);
  });

  it('a failed save does not block later saves', async () => {
    const queue = new DraftSaveQueue<string>();
    const failing = queue.enqueue('a', 'Drafts:1', async () => {
      throw new Error('boom');
    });
    await expect(failing).rejects.toThrow('boom');
    await expect(
      queue.enqueue('b', 'Drafts:1', async (_p, id) => {
        expect(id).toBe('Drafts:1');
        return 'Drafts:2';
      })
    ).resolves.toBe('Drafts:2');
  });

  it('marks completions from a previous compose session as stale', () => {
    const queue = new DraftSaveQueue<string>();
    const first = queue.beginSession();
    expect(queue.isCurrent(first)).toBe(true);
    const second = queue.beginSession();
    expect(queue.isCurrent(first)).toBe(false);
    expect(queue.isCurrent(second)).toBe(true);
  });
});
