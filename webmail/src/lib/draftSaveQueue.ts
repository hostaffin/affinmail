/**
 * Serializes draft saves for one compose session.
 *
 * Autosave fires while typing and each save is a slow destroy+create round
 * trip. Without serialization, overlapping saves all start from the same
 * previous draft id (or none) and each creates its own copy in Drafts —
 * the duplicate-draft bug. Chaining saves means save N+1 always receives
 * the id save N produced, so it replaces that draft instead of adding one.
 */
export class DraftSaveQueue<TPayload> {
  private chain: Promise<string | undefined> = Promise.resolve(undefined);
  private generation = 0;

  /** Start a new compose session; completions from older sessions are stale. */
  beginSession(): number {
    this.generation += 1;
    return this.generation;
  }

  isCurrent(generation: number): boolean {
    return generation === this.generation;
  }

  /**
   * Enqueue a save. `save` receives the draft id produced by the previous
   * queued save (or `initialDraftId` for the first) and returns the new id.
   * Saves run strictly one at a time, in enqueue order.
   */
  enqueue(
    payload: TPayload,
    initialDraftId: string | undefined,
    save: (payload: TPayload, draftId: string | undefined) => Promise<string | undefined>
  ): Promise<string | undefined> {
    const run = this.chain.then((previousId) => save(payload, previousId ?? initialDraftId));
    // A failed save must not poison the chain for later saves.
    this.chain = run.catch(() => undefined);
    return run;
  }

  /** Resolves when every save queued so far has finished. */
  async drain(): Promise<string | undefined> {
    return this.chain;
  }
}
