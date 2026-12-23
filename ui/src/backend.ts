// What the interface needs from the outside world. The desktop app is one way to provide it.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

export interface Folder { id: number; path: string; watching: boolean }
export interface FileInfo { id: number; folderId: number; path: string; name: string; missing: boolean; versions: number; lastSaved: number; latestId: number | null }
export interface Version { id: number; fileId: number; fileName: string; size: number; savedAt: number; author: string | null; encrypted: boolean; label: string | null }
export interface Status { paused: boolean; ready: boolean; offline: number[]; problems: { path: string; why: string }[]; lowDisk: boolean; stopped: string | null }
export interface State { folders: Folder[]; files: FileInfo[]; status: Status; usage: { versions: number; bytes: number; free: number }; autostart: boolean; panel: PanelInfo | null }
export interface PanelInfo { address: string; code: string; link: { state: 'connecting' } | { state: 'online'; panels: number } }

export type CellKind = 'edit' | 'formula' | 'hardcoded' | 'recalc' | 'renumber' | 'new' | 'gone';
export interface Cell { k?: CellKind; d: string; f?: string; o?: string; of?: string }
export interface SheetRow { t: 'same' | 'changed' | 'added' | 'removed'; moved?: boolean; old: number | null; new: number | null; cells: (Cell | null)[] }
export interface GapRow { t: 'gap'; n: number }
export type Row = SheetRow | GapRow;
export interface Counts {
  edited: number; formulas: number; hardcoded: number; recalculated: number; renumbered: number; rowsAdded: number;
  rowsRemoved: number; rowsMoved: number; colsAdded: number; colsRemoved: number; newErrors: number;
}
export interface Highlight { type: 'hardcoded' | 'error'; cell: string; formula?: string; value: string }
export interface Sheet {
  name: string; status: 'same' | 'changed' | 'added' | 'removed'; renamedFrom?: string;
  columns: { old: number | null; new: number | null; label: string }[]; rows: Row[]; truncated: boolean;
  totalRows?: number; changedRows?: number; counts?: Counts; highlights?: Highlight[];
}
export interface Comparison { sheets: Sheet[] }

export interface Backend {
  state(): Promise<State>;
  onChange(fn: () => void): () => void;
  /** The Excel panel asked to show a file here. */
  onOpen(fn: (file: number) => void): () => void;
  connectPanel(address: string): Promise<void>;
  disconnectPanel(): Promise<void>;
  chooseFolder(): Promise<boolean>;
  removeFolder(id: number, forget: boolean): Promise<void>;
  timeline(file: number): Promise<Version[]>;
  compare(old: number, now: number): Promise<Comparison>;
  view(version: number): Promise<Comparison>;
  restoreCopy(file: number, version: number): Promise<string>;
  restoreReplace(file: number, version: number): Promise<void>;
  openVersion(version: number): Promise<void>;
  reveal(file: number): Promise<void>;
  nameVersion(version: number, name: string): Promise<void>;
  suggestions(file: number): Promise<FileInfo[]>;
  link(file: number, source: number): Promise<void>;
  unlink(file: number, source: number): Promise<void>;
  forgetFile(file: number): Promise<void>;
  forgetEverything(): Promise<void>;
  setAutostart(on: boolean): Promise<void>;
  setPaused(paused: boolean): Promise<void>;
}

export const desktop: Backend = {
  state: () => invoke('state'),
  onChange(fn) {
    const off = listen('changed', fn);
    return () => void off.then((f) => f());
  },
  onOpen(fn) {
    const off = listen<number>('open', (e) => fn(e.payload));
    return () => void off.then((f) => f());
  },
  connectPanel: (address) => invoke('connect_panel', { address }),
  disconnectPanel: () => invoke('disconnect_panel'),
  chooseFolder: () => invoke('choose_folder'),
  removeFolder: (id, forget) => invoke('remove_folder', { id, forget }),
  timeline: (file) => invoke('timeline', { file }),
  compare: (old, now) => invoke('compare', { old, new: now }),
  view: (version) => invoke('view', { version }),
  restoreCopy: (file, version) => invoke('restore_copy', { file, version }),
  restoreReplace: (file, version) => invoke('restore_replace', { file, version }),
  openVersion: (version) => invoke('open_version', { version }),
  reveal: (file) => invoke('reveal', { file }),
  nameVersion: (version, name) => invoke('name_version', { version, name }),
  suggestions: (file) => invoke('suggestions', { file }),
  link: (file, source) => invoke('link', { file, source }),
  unlink: (file, source) => invoke('unlink', { file, source }),
  forgetFile: (file) => invoke('forget_file', { file }),
  forgetEverything: () => invoke('forget_everything'),
  setAutostart: (on) => invoke('set_autostart', { on }),
  setPaused: (paused) => invoke('set_paused', { paused }),
};
