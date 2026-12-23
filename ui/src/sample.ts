// Sample data for working on the interface in a browser.
import type { Backend, Comparison, State, Version } from './backend';

const cases = import.meta.glob<{ diff: Comparison; preview: Comparison }>('../../fixtures/*/expected.json', { import: 'default' });
const load = (name: string) => cases[`../../fixtures/${name}/expected.json`]!();
const now = Date.now(), H = 36e5;
const first = new URLSearchParams(location.search).has('welcome');
const file = (id: number, folderId: number, name: string, ago: number, missing = false) =>
  ({ id, folderId, name, path: `/Users/dewi/Finance/${name}`, missing, versions: 5, lastSaved: now - ago * H, latestId: id * 100 });
const state: State = {
  folders: first ? [] : [{ id: 1, path: '/Users/dewi/Documents/Finance', watching: true }, { id: 2, path: '/Volumes/USB/Stock', watching: true }],
  files: first ? [] : [file(1, 1, 'Budget 2026.xlsx', 0.2), file(2, 1, 'Payroll December.xlsx', 26), file(3, 1, 'Old plan.xlsx', 900, true), file(4, 2, 'Stock count.xlsm', 50)],
  status: { paused: false, ready: true, offline: [2], problems: [], lowDisk: false, stopped: null },
  usage: { versions: 214, bytes: 48_300_000, free: 85e9 }, autostart: true, panel: { address: 'https://sheetlog.example.com', code: '0123-4567-89ab-cdef-ghjk-mnpq-rstv-wxyz', link: { state: 'online', panels: 1 } },
};
const names = ['budget', 'renumbered', 'sheets', 'input-edited', 'sorted-and-edited'];
const timeline: Version[] = names.map((_, i) => ({
  id: i + 1, fileId: 1, fileName: 'Budget 2026.xlsx', size: 20480, savedAt: i > 2 ? Math.floor(now / 6e4) * 6e4 - 100 * H + [40, 10][i - 3]! * 1e3 : now - [0.2, 3, 26][i]! * H,
  author: i === 2 ? null : i % 2 ? 'Budi Santoso' : 'Dewi Lestari', encrypted: false, label: i === 3 ? 'Sent to tax office' : null,
}));
const none = async () => {};
const panel = state.panel;
let changed = () => {};
export const sample: Backend = {
  state: async () => ({ ...state }), onChange: (f) => { changed = f; return () => {}; }, onOpen: () => () => {},
  connectPanel: async (address) => { state.panel = { ...panel!, address: `https://${address}` }; changed(); }, disconnectPanel: async () => { state.panel = null; changed(); }, chooseFolder: async () => false, removeFolder: none,
  timeline: async (f) => (f === 1 ? timeline : timeline.slice(0, 1)),
  compare: async (_, v) => (await load(names[v - 1] ?? 'sorted')).diff, view: async () => (await load('sorted')).preview,
  restoreCopy: async () => 'Budget 2026 - version 2026-12-23 11.30.xlsx', restoreReplace: async () => { throw new Error('“Budget 2026.xlsx” is open in Excel. Close it and try again, or save this version as a copy.'); },
  openVersion: none, reveal: none, nameVersion: none, suggestions: async (f) => (f === 1 ? [file(9, 1, 'Budget 2026 final_v2.xlsx', 700)] : []),
  link: none, unlink: none, forgetFile: none, forgetEverything: none, setAutostart: none, setPaused: none,
};
