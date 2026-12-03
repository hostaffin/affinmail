/**
 * Sanitise untrusted email HTML before it is handed to the reading pane.
 *
 * This is defence in depth: the reading pane renders the result inside a
 * sandboxed iframe (no allow-scripts), so remaining markup cannot execute.
 * Here we still strip the obvious vectors — scripts, embedded documents,
 * form controls, event handlers and javascript: URLs — and make links open
 * in a new tab.
 */

const BLOCKED_TAGS = new Set([
  'script',
  'iframe',
  'frame',
  'frameset',
  'object',
  'embed',
  'applet',
  'base',
  'link',
  'meta',
  'form',
  'input',
  'button',
  'textarea',
  'select',
  'option',
]);

const DANGEROUS_URL = /^\s*(javascript|vbscript|data:text\/html)/i;

export function sanitizeEmailHtml(html: string): string {
  if (typeof DOMParser === 'undefined') return '';
  const doc = new DOMParser().parseFromString(html, 'text/html');

  for (const el of Array.from(doc.querySelectorAll('*'))) {
    if (BLOCKED_TAGS.has(el.tagName.toLowerCase())) {
      el.remove();
      continue;
    }
    for (const attr of Array.from(el.attributes)) {
      const name = attr.name.toLowerCase();
      const value = attr.value.trim();
      if (name.startsWith('on') || name === 'srcdoc' || name === 'formaction' || name === 'action') {
        el.removeAttribute(attr.name);
        continue;
      }
      if ((name === 'href' || name === 'src' || name === 'xlink:href' || name === 'srcset') && DANGEROUS_URL.test(value)) {
        el.removeAttribute(attr.name);
      }
    }
  }

  for (const link of Array.from(doc.querySelectorAll('a[href]'))) {
    link.setAttribute('target', '_blank');
    link.setAttribute('rel', 'noopener noreferrer nofollow');
  }

  return doc.body ? doc.body.innerHTML : '';
}
