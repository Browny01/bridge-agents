import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { useBridge } from './lib/store';
import { restoreAccount } from './lib/account';
import { startUpdateChecks } from './lib/desktop-update';
import { applyPlatform } from './lib/platform';
applyPlatform();
void useBridge.getState().restoreConnection();
void restoreAccount();
startUpdateChecks();
window.addEventListener('online', () => {
  const s = useBridge.getState();
  if (s.status === 'error') {
    const c = s.connections.find((c) => c.id === s.connectionId);
    if (c) void s.connect(c, '', false, true);
  }
});
import './styles.css';
import './polish.css';
// Design system: tokens and primitives, then the redesign layer over the older stylesheets.
import '@bridge/ui/tokens.css';
import '@bridge/ui/styles.css';
import './redesign.css';
class ErrorBoundary extends React.Component<React.PropsWithChildren, { error: boolean }> {
  state = { error: false };
  static getDerivedStateFromError() {
    return { error: true };
  }
  render() {
    return this.state.error ? (
      <main className="fatal-error">
        <h1>Bridge needs a fresh start.</h1>
        <p>Your conversations are safe on Hermes.</p>
        <button onClick={() => location.reload()}>Reload Bridge</button>
      </main>
    ) : (
      this.props.children
    );
  }
}
ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
