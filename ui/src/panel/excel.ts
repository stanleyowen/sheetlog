// The little this panel needs from Excel: which file is open, and selecting a cell in it.

interface OfficeDocument { url: string | null; getFilePropertiesAsync(done: (r: { status: string; value?: { url?: string } }) => void): void }
interface ExcelRange { select(): void }
interface ExcelSheet { isNullObject: boolean; activate(): void; getRange(address: string): ExcelRange }
interface ExcelContext { workbook: { worksheets: { getItemOrNullObject(name: string): ExcelSheet } }; sync(): Promise<void> }
declare const Office: { onReady(): Promise<{ host: string | null }>; context: { document?: OfficeDocument } } | undefined;
declare const Excel: { run(job: (c: ExcelContext) => Promise<void>): Promise<void> } | undefined;

/** Whether this is running in Excel, in an ordinary browser, or without Microsoft's script, which didn't load. */
export async function ready(): Promise<'excel' | 'browser' | 'failed'> {
  if (typeof Office === 'undefined') return 'failed';
  return (await Office.onReady()).host ? 'excel' : 'browser';
}

/** Where the open workbook is saved, or null if it hasn't been. Asked each time, as Save As changes it. */
export function workbookPath(): Promise<string | null> {
  const doc = typeof Office === 'undefined' ? undefined : Office.context.document;
  if (!doc) return Promise.resolve(null);
  return new Promise((done) => {
    const known = () => done(doc.url || null);
    const timer = setTimeout(known, 3000);
    try {
      doc.getFilePropertiesAsync((r) => { clearTimeout(timer); if (r.status === 'succeeded' && r.value?.url) done(r.value.url); else known(); });
    } catch { clearTimeout(timer); known(); }
  });
}

/** Shows a cell in the workbook. Does nothing if its sheet is gone. */
export async function selectCell(sheet: string, cell: string): Promise<void> {
  if (typeof Excel === 'undefined') return;
  await Excel.run(async (c) => {
    const s = c.workbook.worksheets.getItemOrNullObject(sheet);
    await c.sync();
    if (s.isNullObject) return;
    s.activate();
    s.getRange(cell).select();
    await c.sync();
  }).catch(() => {}); // For example while a cell is being edited.
}
