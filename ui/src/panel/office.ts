// The little this panel needs from Office: which file is open, and showing a place in it.
// Only calls that work with permission to read are used, so the panel can't change the file.
import type { Kind } from '../backend';

interface Result<T> { status: string; value?: T }
interface OfficeDocument {
  url: string | null;
  getFilePropertiesAsync(done: (r: Result<{ url?: string }>) => void): void;
  goToByIdAsync(id: string | number, type: string, done: (r: Result<unknown>) => void): void;
}
declare const Office: { onReady(): Promise<{ host: string | null }>; context: { document?: OfficeDocument } } | undefined;

const HOSTS: Record<string, Kind> = { Excel: 'excel', Word: 'word', PowerPoint: 'powerpoint' };

/** Whether this is running in Office, in an ordinary browser, or without Microsoft's script, which didn't load. */
export async function ready(): Promise<'office' | 'browser' | 'failed'> {
  if (typeof Office === 'undefined') return 'failed';
  return ((await Office.onReady()).host ?? '') in HOSTS ? 'office' : 'browser';
}

const open = () => (typeof Office === 'undefined' ? undefined : Office.context.document);

/** Where the open file is saved, or null if it hasn't been. Asked each time, as Save As changes it. */
export function filePath(): Promise<string | null> {
  const doc = open();
  if (!doc) return Promise.resolve(null);
  return new Promise((done) => {
    const known = () => done(doc.url || null);
    const timer = setTimeout(known, 3000);
    try {
      doc.getFilePropertiesAsync((r) => { clearTimeout(timer); if (r.status === 'succeeded' && r.value?.url) done(r.value.url); else known(); });
    } catch { clearTimeout(timer); known(); }
  });
}

/** Does nothing if the place is gone, or if Office is busy, for example while a cell is being edited. */
function show(id: string | number, type: string): void {
  try { open()?.goToByIdAsync(id, type, () => {}); } catch { /* Not in this version of Office. */ }
}

export const selectCell = (sheet: string, cell: string) => show(`'${sheet.replace(/'/g, "''")}'!${cell}`, 'namedItem');
export const selectSlide = (id: number) => show(id, 'slide');
