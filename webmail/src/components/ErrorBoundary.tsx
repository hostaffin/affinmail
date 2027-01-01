import React from 'react';

interface Props {
  children: React.ReactNode;
}

interface State {
  error: Error | null;
}

/**
 * Last-resort guard: a render error in any tab must show a readable message
 * with a way back, never a blank white page.
 */
export class ErrorBoundary extends React.Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error) {
    console.error('AffinMail UI error', error);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div style={{ padding: 32, fontFamily: 'system-ui, sans-serif' }}>
        <h1 style={{ fontSize: 18, fontWeight: 600 }}>Something went wrong</h1>
        <p style={{ marginTop: 8, color: 'var(--text-muted)' }}>
          This page failed to load. Reloading usually fixes it; if it keeps
          happening, report the message below.
        </p>
        <pre
          style={{
            marginTop: 16,
            padding: 12,
            background: 'var(--canvas)',
            border: '1px solid #E4E7EC',
            borderRadius: 8,
            whiteSpace: 'pre-wrap',
            wordBreak: 'break-word',
            fontSize: 12,
          }}
        >
          {this.state.error.message}
        </pre>
        <button
          type="button"
          onClick={() => window.location.reload()}
          style={{
            marginTop: 16,
            padding: '8px 16px',
            borderRadius: 8,
            border: '1px solid #D0D5DD',
            background: 'var(--surface)',
            cursor: 'pointer',
          }}
        >
          Reload page
        </button>
      </div>
    );
  }
}
