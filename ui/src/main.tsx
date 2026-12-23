import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { desktop } from './backend';
import './styles.css';

async function start() {
  // `npm run dev` in a plain browser shows sample data. Left out of real builds.
  const backend = import.meta.env.DEV && !('__TAURI_INTERNALS__' in window) ? (await import('./sample')).sample : desktop;
  createRoot(document.getElementById('root')!).render(<StrictMode><App backend={backend} /></StrictMode>);
}
void start();
