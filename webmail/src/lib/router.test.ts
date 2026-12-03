import { describe, expect, it } from 'vitest';
import { parsePath, routeToPath, AppRoute } from './router';

describe('route parsing', () => {
  it('maps every real folder to a mail route', () => {
    for (const folder of ['inbox', 'sent', 'drafts', 'spam', 'trash', 'archive', 'scheduled', 'starred']) {
      expect(parsePath(`/${folder}`)).toEqual({ kind: 'mail', folder });
    }
  });

  it('puts the message id in the route', () => {
    expect(parsePath('/inbox/abc123')).toEqual({ kind: 'mail', folder: 'inbox', messageId: 'abc123' });
  });

  it('parses custom folders and their messages', () => {
    expect(parsePath('/folder/My%20Folder')).toEqual({
      kind: 'mail',
      folder: 'inbox',
      customFolder: 'My Folder',
    });
    expect(parsePath('/folder/My%20Folder/msg-1')).toEqual({
      kind: 'mail',
      folder: 'inbox',
      customFolder: 'My Folder',
      messageId: 'msg-1',
    });
  });

  it('parses calendar, contacts, settings sections and import', () => {
    expect(parsePath('/calendar')).toEqual({ kind: 'calendar' });
    expect(parsePath('/contacts')).toEqual({ kind: 'contacts' });
    expect(parsePath('/settings')).toEqual({ kind: 'settings', section: undefined });
    expect(parsePath('/settings/filters')).toEqual({ kind: 'settings', section: 'filters' });
    expect(parsePath('/import')).toEqual({ kind: 'import' });
  });

  it('treats unknown paths as notfound', () => {
    expect(parsePath('/')).toEqual({ kind: 'notfound' });
    expect(parsePath('/nonsense')).toEqual({ kind: 'notfound' });
  });

  it('round-trips routes through path generation', () => {
    const routes: AppRoute[] = [
      { kind: 'mail', folder: 'inbox' },
      { kind: 'mail', folder: 'sent', messageId: 'abc' },
      { kind: 'mail', folder: 'inbox', customFolder: 'Invoices', messageId: 'm1' },
      { kind: 'calendar' },
      { kind: 'contacts' },
      { kind: 'settings' },
      { kind: 'settings', section: 'spam' },
      { kind: 'import' },
    ];
    for (const route of routes) {
      expect(parsePath(routeToPath(route))).toEqual(route);
    }
  });
});
