import { afterEach, describe, expect, it, vi } from 'vitest';
import { storePasswordCredential } from './credentialStore';

describe('storePasswordCredential', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('returns false without id or password', async () => {
    expect(await storePasswordCredential('', 'x')).toBe(false);
    expect(await storePasswordCredential('a@b.c', '')).toBe(false);
  });

  it('stores via PasswordCredential when available', async () => {
    const store = vi.fn(async (_cred: unknown) => undefined);
    class FakePasswordCredential {
      constructor(public init: { id: string; password: string; name?: string }) {}
    }
    vi.stubGlobal('window', { isSecureContext: true, PasswordCredential: FakePasswordCredential });
    vi.stubGlobal('navigator', { credentials: { store } });
    expect(await storePasswordCredential('user@demo.local', 'secret')).toBe(true);
    expect(store).toHaveBeenCalledTimes(1);
    const cred = store.mock.calls[0][0] as unknown as FakePasswordCredential;
    expect(cred.init).toEqual({ id: 'user@demo.local', password: 'secret', name: 'user@demo.local' });
  });

  it('fails silently when the API is missing or rejects', async () => {
    vi.stubGlobal('window', { isSecureContext: true });
    vi.stubGlobal('navigator', { credentials: { store: vi.fn() } });
    expect(await storePasswordCredential('a@b.c', 'secret')).toBe(false);

    class FakePasswordCredential {
      constructor(public init: unknown) {}
    }
    vi.stubGlobal('window', { isSecureContext: true, PasswordCredential: FakePasswordCredential });
    vi.stubGlobal('navigator', {
      credentials: { store: vi.fn(async () => { throw new Error('declined'); }) },
    });
    expect(await storePasswordCredential('a@b.c', 'secret')).toBe(false);
  });
});
