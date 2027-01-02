import daisyui from 'daisyui';

/** @type {import('tailwindcss').Config} */
export default {
  darkMode: ["class", '[data-theme="dark"]'],
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        gmail: {
          blue: "var(--primary)",
          'blue-hover': "var(--primary-hover)",
          'blue-light': "var(--surface-muted)",
          canvas: "var(--canvas)",
          search: "var(--surface-muted)",
          'search-hover': "var(--border)",
          border: "var(--border)",
          dark: {
            canvas: "var(--canvas)",
            surface: "var(--surface)",
            search: "var(--surface-muted)",
            'search-hover': "var(--surface-muted)",
            border: "var(--border)",
            'blue-light': "var(--surface-muted)",
            'blue-text': "var(--text)",
          },
        },
      },
      // One type scale for all three panels (docs/DESIGN.md section 2):
      // 11/12/13/14/16/20/24 only. lg/xl/2xl/3xl are pinned to the scale
      // so a stray class cannot introduce 18px or 30px.
      fontSize: {
        xs: ['12px', { lineHeight: '1.45' }],
        sm: ['14px', { lineHeight: '1.55' }],
        base: ['16px', { lineHeight: '1.5' }],
        lg: ['16px', { lineHeight: '1.5' }],
        xl: ['20px', { lineHeight: '1.3' }],
        '2xl': ['24px', { lineHeight: '1.25' }],
        '3xl': ['24px', { lineHeight: '1.25' }],
      },
      // One radius scale (docs/DESIGN.md section 3): badge/chip 6,
      // input/button/nav 8, card/modal 12. `full` stays for avatars,
      // status dots, progress bars and the compose FAB only.
      borderRadius: {
        none: '0',
        sm: '4px',
        DEFAULT: '6px',
        md: '6px',
        lg: '8px',
        xl: '12px',
        '2xl': '12px',
        '3xl': '12px',
        full: '9999px',
      },
      fontFamily: {
        sans: [
          '-apple-system',
          'BlinkMacSystemFont',
          '"Segoe UI"',
          'Arial',
          'sans-serif',
        ],
        mono: [
          'ui-monospace',
          'SFMono-Regular',
          'monospace',
        ],
      },
      boxShadow: {
        'gmail-modal': '0 8px 24px rgba(9,9,11,0.08)',
      },
      transitionTimingFunction: {
        'gmail': 'cubic-bezier(0.22, 1, 0.36, 1)',
      },
    },
  },
  plugins: [daisyui],
  daisyui: {
    themes: [
      {
        light: {
          "primary": "#18181B",
          "primary-content": "#FFFFFF",
          "secondary": "#52525B",
          "accent": "#2563EB",
          "neutral": "#18181B",
          "base-100": "#FFFFFF",
          "base-200": "#FAFAFA",
          "base-300": "#E4E4E7",
          "base-content": "#09090B",
          "info": "#2563EB",
          "success": "#065F46",
          "warning": "#92400E",
          "error": "#DC2626",
          "--rounded-box": "12px",
          "--rounded-btn": "8px",
          "--rounded-badge": "6px",
          "--tab-radius": "8px",
        },
        dark: {
          "primary": "#FAFAFA",
          "primary-content": "#09090B",
          "secondary": "#C4C7C5",
          "accent": "#60A5FA",
          "neutral": "#E3E3E3",
          "base-100": "#101012",
          "base-200": "#09090B",
          "base-300": "#27272A",
          "base-content": "#E3E3E3",
          "info": "#A8C7FA",
          "success": "#81C995",
          "warning": "#FDD663",
          "error": "#F28B82",
          "--rounded-box": "12px",
          "--rounded-btn": "8px",
          "--rounded-badge": "6px",
          "--tab-radius": "8px",
        },
      },
    ],
    darkTheme: "dark",
    base: true,
    styled: true,
    utils: true,
  },
};


