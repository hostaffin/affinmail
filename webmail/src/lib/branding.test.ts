import { describe, expect, it } from 'vitest';
import { parseBranding, DEFAULT_BRANDING } from './branding';

describe('parseBranding', () => {
  it('keeps custom branding', () => {
    const b = parseBranding({
      domain: 'acme.example',
      brand_name: 'Acme Mail',
      logo: 'data:image/png;base64,AA==',
      favicon: null,
      footer_text: '© Acme',
      effective_name: 'Acme Mail',
      is_custom: true,
    });
    expect(b.effective_name).toBe('Acme Mail');
    expect(b.logo).toContain('data:image/png');
    expect(b.is_custom).toBe(true);
  });

  it('falls back to AffinMail defaults on junk', () => {
    expect(parseBranding(null)).toEqual(DEFAULT_BRANDING);
    expect(parseBranding('nope').effective_name).toBe('AffinMail');
    expect(parseBranding({ brand_name: '  ' }).brand_name).toBeNull();
  });
});
