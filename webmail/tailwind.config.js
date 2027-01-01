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
        },
      },
    ],
    darkTheme: "dark",
    base: true,
    styled: true,
    utils: true,
  },
};


