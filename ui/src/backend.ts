// What the interface needs from the outside world. The desktop app is one way to provide it.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

export type Kind = 'excel' | 'word' | 'powerpoint';
export const KINDS: Kind[] = ['excel', 'word', 'powerpoint'];
export interface Folder { id: number; path: string; watching: boolean }
export interface FileInfo { id: number; folderId: number; path: string; name: string; kind: Kind; missing: boolean; versions: number; lastSaved: number; latestId: number | null }
export interface Version { id: number; fileId: number; fileName: string; size: number; savedAt: number; author: string | null; encrypted: boolean; label: string | null }
export interface Status { paused: boolean; ready: boolean; offline: number[]; problems: { path: string; why: string }[]; lowDisk: boolean; stopped: string | null }
export interface State { folders: Folder[]; files: FileInfo[]; status: Status; usage: { versions: number; bytes: number; free: number }; autostart: boolean; kinds: Kind[]; kindsChosen: boolean; panel: PanelInfo | null }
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

/** 0: unchanged, 1: added, -1: deleted. */
export type Part = [-1 | 0 | 1, string];
export type Look = 'text' | 'row' | 'picture' | 'chart' | 'media' | 'object';
export interface Block { t: 'same' | 'changed' | 'added' | 'removed'; look: Look; moved?: boolean; level?: number; list?: boolean; by?: string; parts: Part[] }
export type Line = Block | GapRow;
export interface Place { place: 'body' | 'header' | 'footer' | 'footnotes' | 'endnotes' | 'comments'; rows: Line[] }
export interface TextCounts { edited: number; added: number; removed: number; moved: number; rows: number; pictures: number; comments: number }
export interface Slide { t: 'same' | 'changed' | 'added' | 'removed'; old: number | null; new: number | null; id: number; title: string; moved?: boolean; hidden?: boolean; rows: Line[]; notes: Line[] }
export interface SlideCounts { edited: number; added: number; removed: number; moved: number; pictures: number; notes: number; hidden: number; shown: number }
export type Warning = { type: 'macrosAdded' | 'macrosChanged' } | { type: 'outside'; value: string } | { type: 'tracked' | 'comments'; n: number };

export interface Workbook { sheets: Sheet[] }
export type Comparison = { warnings?: Warning[] } & (Workbook | { blocks: Place[]; counts: TextCounts; truncated: boolean } | { slides: Slide[]; counts: SlideCounts; truncated: boolean });

export interface Backend {
  state(): Promise<State>;
  onChange(fn: () => void): () => void;
  /** The Office panel asked to show a file here. */
  onOpen(fn: (file: number) => void): () => void;
  connectPanel(address: string): Promise<void>;
  disconnectPanel(): Promise<void>;
  chooseFolder(): Promise<boolean>;
  setKinds(kinds: Kind[]): Promise<void>;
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
  setKinds: (kinds) => invoke('set_kinds', { kinds }),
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
