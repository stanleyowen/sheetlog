// Every word the interface shows, in one place so it can be translated.
import type { Counts, SlideCounts, TextCounts, Warning } from './backend';

const n = (count: number, one: string, many = `${one}s`) => `${count.toLocaleString()} ${count === 1 ? one : many}`;

export const t = {
  appName: 'Sheetlog',
  welcomeTitle: 'Every save is kept. Go back any time.',
  welcomeBody: 'Choose a folder with your Office files. Sheetlog keeps a copy each time you save one, so you can see what changed and restore an older version. Keep working as usual.',
  welcomeNote: 'History starts now: earlier saves can’t be recovered. Everything stays on this computer.',
  kind: { excel: 'Excel', word: 'Word', powerpoint: 'PowerPoint' },
  kinds: 'Keep versions of',
  kindsHint: 'Versions you already have stay, even if you turn a type off.',
  allKinds: 'All',
  filter: 'Show',
  newKindsTitle: 'Sheetlog now works with Word and PowerPoint too',
  newKindsBody: 'Keep versions of the documents and presentations in your folders as well? They stay on this computer, and you can change this in Settings.',
  newKindsYes: 'Keep all three',
  newKindsNo: 'Only Excel',
  chooseFolder: 'Choose a folder',
  startAtLogin: 'Start Sheetlog when I log in',
  addFolder: 'Add folder',
  search: 'Search files',
  noMatches: 'No files match.',
  noFiles: 'No files here yet.',
  loading: 'Loading…',
  settings: 'Settings',
  close: 'Close',
  cancel: 'Cancel',
  back: 'Back',
  folderOffline: 'Not connected',
  folderStopped: 'Not watched',
  fileMissing: 'Deleted or moved',
  protected: (files: number) => `Watching ${n(files, 'file')}`,
  looking: 'Looking for files…',
  paused: 'Paused: new saves aren’t being kept',
  stopped: 'New saves aren’t being kept',
  lowDisk: 'The disk is almost full',
  someProblems: (c: number) => `${n(c, 'file')} can’t be kept`,
  pause: 'Pause',
  resume: 'Resume',
  pickFile: 'Choose a file to see its versions.',
  noVersions: 'No versions yet. The next save will appear here.',
  versions: (c: number) => n(c, 'version'),
  savedBy: 'Saved by (from Office)',
  unknownAuthor: 'Name not recorded',
  current: 'Latest',
  locked: 'Password-protected',
  nameVersion: 'Name this version',
  rename: 'Rename',
  namePlaceholder: 'For example: Sent to tax office',
  save: 'Save',
  namedKept: 'Named versions are never cleaned up.',
  compareWith: 'Compared with',
  nothing: 'Nothing (just show it)',
  thisFile: 'This file',
  otherFiles: 'Other files, latest version',
  firstVersion: 'This is the first version kept, so there is nothing before it to compare.',
  comparing: 'Comparing…',
  noChanges: 'No changes to the cells. Formatting, charts or settings may differ.',
  noTextChanges: 'No changes to the text or pictures. Formatting may differ.',
  noSlideChanges: 'No changes to the text, pictures or notes. Design and layout may differ.',
  document: 'Document',
  slides: 'Slides',
  place: { body: 'Text', header: 'Header', footer: 'Footer', footnotes: 'Footnotes', endnotes: 'Endnotes', comments: 'Comments' },
  look: { text: 'Text', row: 'Table row', picture: 'Picture', chart: 'Chart', media: 'Video or sound', object: 'Embedded file' },
  replaced: 'replaced',
  lineKind: { changed: 'Changed', added: 'Added', removed: 'Deleted', moved: 'Moved here', same: '' },
  unchangedParts: (c: number) => `${c.toLocaleString()} unchanged`,
  slide: (at: number) => `Slide ${at}`,
  slideMoved: (from: number, to: number) => `Slide ${from} → ${to}`,
  slideKind: { changed: 'Changed', added: 'New', removed: 'Deleted' },
  slideHidden: 'Hidden',
  untitled: 'No title',
  goToSlide: 'Show this slide',
  speakerNotes: 'Speaker notes',
  open: 'Open',
  openHint: 'Opens a read-only copy',
  restore: 'Restore…',
  restoreTitle: 'Restore this version',
  restoreCopy: 'Save as a copy',
  restoreCopyHint: 'Puts this version next to the current file. Nothing is replaced.',
  restoreReplace: 'Replace the current file',
  restoreReplaceHint: 'Your current file is kept as a version first, so you can undo this.',
  restoredCopy: (name: string) => `Saved as “${name}”.`,
  restored: 'Restored. The file you had before is kept as a version.',
  showInFolder: 'Show in folder',
  moreActions: 'File options',
  forgetFile: 'Delete this file’s history…',
  forgetFileTitle: (name: string) => `Delete the history of “${name}”?`,
  forgetFileBody: 'All its saved versions will be deleted for good. The file itself is not touched.',
  deleteHistory: 'Delete history',
  olderCopies: 'These look like older copies of this file:',
  addToTimeline: 'Add to timeline',
  removeFromTimeline: 'Remove from timeline',
  fromFile: (name: string) => `From “${name}”`,
  showRecalculated: (c: number) => `Show ${n(c, 'recalculated cell')}`,
  sheets: 'Sheets',
  grid: 'Changes',
  unchangedRows: (c: number) => n(c, 'unchanged row'),
  truncated: 'Only the first part is shown. Open the version to see everything.',
  sheetAdded: 'New sheet',
  sheetRemoved: 'Deleted sheet',
  sheetRenamed: (from: string) => `Renamed from “${from}”`,
  hardcoded: (cell: string, value: string) => `${cell}: a formula was replaced by a typed value, ${value}`,
  newError: (cell: string, value: string) => `${cell}: now shows ${value}`,
  was: 'Before',
  now: 'Now',
  empty: '(empty)',
  cellHint: 'Select a cell to see its formula and earlier value.',
  rowKind: { changed: 'Changed row', added: 'New row', removed: 'Deleted row', moved: 'Moved row', same: '' },
  storage: 'Storage',
  storageUse: (versions: number, size: string, free: string) => `${n(versions, 'version')} using ${size}. ${free} free on this disk.`,
  cleanUp: 'Every version is kept for 30 days, then one a day for a year, then one a month. Named versions and the latest one always stay.',
  notBackup: 'This is not a backup. Versions are stored on this computer, so they are lost if its disk fails.',
  privacy: 'Versions are stored on this computer without extra encryption, protected by your computer account. Nothing is uploaded unless you connect the Office panel.',
  panel: 'Office panel (experimental)',
  panelAbout: 'Shows versions inside Excel, Word and PowerPoint. It connects through Sheetlog’s server, which passes on encrypted messages and stores nothing. Off unless you connect it.',
  panelAdvanced: 'Advanced: use your own server',
  panelOwnServer: 'Only change this if you run your own Sheetlog server. Whoever runs the server controls the panel, and the add-in in Office must come from the same server.',
  panelConnectOwn: 'Connect to this server',
  panelAddress: 'Server address',
  panelPlaceholder: 'sheetlog.example.com',
  panelConnect: 'Connect',
  panelDisconnect: 'Disconnect',
  panelCode: 'Paste this code into the panel, once in each Office app you use:',
  panelSecret: 'Anyone with this code can see the versions of any file whose location they know, while Sheetlog is running. Disconnecting makes it stop working.',
  panelConnecting: 'Can’t reach the server yet. Trying again…',
  panelOnline: (c: number) => (c ? `Connected, ${n(c, 'panel')} open` : 'Connected, waiting for a panel to open'),
  copy: 'Copy',
  copied: 'Copied.',
  folders: 'Folders',
  stopWatching: 'Stop watching',
  watchAgain: 'To watch it again, add the folder again.',
  forgetFolder: 'Delete history…',
  forgetFolderTitle: (name: string) => `Delete all history for “${name}”?`,
  problems: 'Files that can’t be kept',
  forgetAll: 'Delete everything…',
  forgetAllTitle: 'Delete everything Sheetlog has kept?',
  forgetAllBody: 'All versions of all files will be deleted for good, and Sheetlog will stop watching your folders. Your own files are not touched.',
  deleteAll: 'Delete everything',
};

/** Text for the panel inside Excel, Word and PowerPoint. */
export const p = {
  title: 'Versions',
  outsideTitle: 'This is Sheetlog’s panel for Office',
  outside: 'It only works inside Excel, Word and PowerPoint. Open a file there, then choose Home > Add-ins > Sheetlog.',
  noOffice: 'The panel couldn’t load the part that connects it to Office. Check your internet connection, then close the panel and open it again.',
  codeTitle: 'Connect to Sheetlog',
  codeBody: 'In the Sheetlog app, open Settings, then Office panel. Copy the code shown there and paste it here.',
  code: 'Code',
  badCode: 'That code isn’t complete. It has 8 groups of 4 letters and numbers.',
  connect: 'Connect',
  connecting: 'Connecting…',
  away: 'Sheetlog isn’t running, or its Office panel was disconnected. Open Sheetlog on this computer.',
  refused: 'This code no longer works. Copy the current one from Sheetlog’s settings.',
  newCode: 'Use another code',
  unsaved: 'Save this file to see its versions.',
  cloud: 'This file is stored online, so Office keeps its versions. Look under File > Info > Version History.',
  notWatched: 'Sheetlog isn’t keeping this file. In Sheetlog, add its folder and check that this type of file is switched on in Settings.',
  openApp: 'Open Sheetlog',
  again: 'Check again',
  paused: 'Sheetlog is paused, so new saves aren’t being kept.',
  copySaved: (name: string) => `Saved next to this file as “${name}”.`,
  saveCopy: 'Save as a copy',
  replaceHint: 'To replace this file with an older version, close it and use Sheetlog.',
};

/** "3 cells edited", "1 row added": the most important first. */
export function summarize(c: Counts): string[] {
  const out: string[] = [];
  const add = (count: number, s: string) => count > 0 && out.push(s);
  add(c.hardcoded, `${n(c.hardcoded, 'formula')} replaced by ${c.hardcoded === 1 ? 'a typed value' : 'typed values'}`);
  add(c.newErrors, `${n(c.newErrors, 'new error')}`);
  add(c.edited, `${n(c.edited, 'cell')} edited`);
  add(c.formulas, `${n(c.formulas, 'formula')} changed`);
  add(c.rowsAdded, `${n(c.rowsAdded, 'row')} added`);
  add(c.rowsRemoved, `${n(c.rowsRemoved, 'row')} deleted`);
  add(c.colsAdded, `${n(c.colsAdded, 'column')} added`);
  add(c.colsRemoved, `${n(c.colsRemoved, 'column')} deleted`);
  add(c.rowsMoved, `${n(c.rowsMoved, 'row')} moved`);
  return out;
}

export function summarizeText(c: TextCounts): string[] {
  const out: string[] = [];
  const add = (count: number, s: string) => count > 0 && out.push(s);
  add(c.edited, `${n(c.edited, 'paragraph')} edited`);
  add(c.added, `${n(c.added, 'paragraph')} added`);
  add(c.removed, `${n(c.removed, 'paragraph')} deleted`);
  add(c.moved, `${n(c.moved, 'paragraph')} moved`);
  add(c.rows, `${n(c.rows, 'table row')} changed`);
  add(c.pictures, `${n(c.pictures, 'picture')} changed`);
  add(c.comments, 'Comments changed');
  return out;
}

export function summarizeSlides(c: SlideCounts): string[] {
  const out: string[] = [];
  const add = (count: number, s: string) => count > 0 && out.push(s);
  add(c.edited, `${n(c.edited, 'slide')} edited`);
  add(c.added, `${n(c.added, 'slide')} added`);
  add(c.removed, `${n(c.removed, 'slide')} deleted`);
  add(c.moved, `${n(c.moved, 'slide')} moved`);
  add(c.hidden, `${n(c.hidden, 'slide')} hidden`);
  add(c.shown, `${n(c.shown, 'slide')} no longer hidden`);
  add(c.pictures, `${n(c.pictures, 'picture')} changed`);
  add(c.notes, `Notes changed on ${n(c.notes, 'slide')}`);
  return out;
}

export function warning(w: Warning): string {
  switch (w.type) {
    case 'macrosAdded': return 'This version contains macros, and the one before didn’t. Only open it if you expected that.';
    case 'macrosChanged': return 'The macros in this file changed.';
    case 'outside': return `This version now loads something from elsewhere: ${w.value}`;
    case 'tracked': return `${n(w.n, 'tracked change')} not accepted or rejected yet. People you send this to can see what was there before.`;
    case 'comments': return `${n(w.n, 'comment')} still in the document.`;
  }
}

const time = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' });
const timeExact = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
const dayShort = new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' });
const dayLong = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'long', year: 'numeric' });
const relative = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' });

export const clock = (ms: number, exact = false) => (exact ? timeExact : time).format(ms);
const minute = (ms: number) => Math.floor(ms / 60_000);
/** Whether seconds are needed to tell this time from the others. */
export const crowded = (ms: number, all: { savedAt: number }[]) => all.filter((v) => minute(v.savedAt) === minute(ms)).length > 1;
export function day(ms: number): string {
  const d = new Date(ms), today = new Date();
  const days = Math.round((new Date(d).setHours(0, 0, 0, 0) - new Date(today).setHours(0, 0, 0, 0)) / 864e5);
  if (days === 0 || days === -1) {
    const s = relative.format(days, 'day');
    return s.charAt(0).toLocaleUpperCase() + s.slice(1);
  }
  return d.getFullYear() === today.getFullYear() ? dayShort.format(d) : dayLong.format(d);
}
export const moment = (ms: number, exact = false) => `${day(ms)}, ${clock(ms, exact)}`;
export function bytes(b: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  for (; b >= 1000 && i < 4; i++) b /= 1000;
  return `${b.toLocaleString(undefined, { maximumFractionDigits: b < 10 && i > 1 ? 1 : 0 })} ${units[i]}`;
}
/** Last part of a path from either system. */
export const baseName = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;
