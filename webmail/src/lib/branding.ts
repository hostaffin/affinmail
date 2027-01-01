/** Per-organization branding (set in Workspace Admin), applied after login. */
import { authHeaderValue } from './jmap';

export interface Branding {
  domain: string;
  brand_name: string | null;
  logo: string | null;
  favicon: string | null;
  footer_text: string | null;
  effective_name: string;
  is_custom: boolean;
}

export const DEFAULT_BRANDING: Branding = {
  domain: '',
  brand_name: null,
  logo: null,
  favicon: null,
  footer_text: null,
  effective_name: 'AffinMail',
  is_custom: false,
};

/** Normalise an API payload; anything unexpected falls back to defaults. */
export function parseBranding(payload: unknown): Branding {
  if (!payload || typeof payload !== 'object') return DEFAULT_BRANDING;
  const p = payload as Record<string, unknown>;
  const str = (v: unknown): string | null =>
    typeof v === 'string' && v.trim() ? v : null;
  const brandName = str(p.brand_name);
  return {
    domain: typeof p.domain === 'string' ? p.domain : '',
    brand_name: brandName,
    logo: str(p.logo),
    favicon: str(p.favicon),
    footer_text: str(p.footer_text),
    effective_name:
      str(p.effective_name) ?? brandName ?? DEFAULT_BRANDING.effective_name,
    is_custom: p.is_custom === true,
  };
}

export async function fetchBranding(): Promise<Branding> {
  const res = await fetch('/jmap/branding', {
    headers: { Authorization: authHeaderValue() },
  });
  if (!res.ok) throw new Error(`branding ${res.status}`);
  return parseBranding(await res.json().catch(() => null));
}

/** Apply title + favicon for the signed-in organization; defaults restore. */
export function applyBrandingToDocument(b: Branding): void {
  document.title = b.is_custom ? `${b.effective_name} \u00b7 Webmail` : 'Webmail \u00b7 AffinMail';
  const href = b.favicon ?? '/favicon.svg?v=3';
  let link = document.querySelector<HTMLLinkElement>('link[rel="icon"][data-branding]');
  if (!link) {
    link = document.createElement('link');
    link.rel = 'icon';
    link.dataset.branding = '1';
    document.head.appendChild(link);
  }
  link.href = href;
}
