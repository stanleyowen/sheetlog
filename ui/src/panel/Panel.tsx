import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import type { Comparison, FileInfo, Version } from '../backend';
import { Compare } from '../Compare';
import { clock, crowded, day, moment, p, t } from '../strings';
import { FileIcon } from '../FileIcon';
import { filePath, selectCell, selectSlide } from './office';
import { PanelLink, parseCode, type LinkState } from './link';

const KEY = 'sheetlog-code';
interface Answer { file: FileInfo | null; versions: Version[]; paused: boolean }
type Now = { kind: 'loading' | 'unsaved' | 'cloud' } | ({ kind: 'file' } & Answer);

export function Panel() {
  const [code, setCode] = useState(() => localStorage.getItem(KEY) ?? '');
  const [link, setLink] = useState<PanelLink | null>(null);
  const [state, setState] = useState<LinkState>('connecting');

  useEffect(() => {
    const secret = parseCode(code);
    if (!secret) { setLink(null); return; }
    const l = new PanelLink(`${location.origin.replace(/^http/, 'ws')}/ws`, secret);
    setState(l.state);
    l.onState = setState;
    setLink(l);
    return () => l.close();
  }, [code]);

  const forget = () => { localStorage.removeItem(KEY); setCode(''); };
  if (!link) return <Pair onCode={(c) => { localStorage.setItem(KEY, c); setCode(c); }} />;
  if (state !== 'ready') return <Notice text={p[state]}><button type="button" className="link" onClick={forget}>{p.newCode}</button></Notice>;
  return <Versions link={link} />;
}

/** Shown when the page is opened in a browser. It never connects there, and forgets a code pasted there earlier. */
export function Outside() {
  useEffect(() => localStorage.removeItem(KEY), []);
  return <main className="notice"><h1>{p.outsideTitle}</h1><p>{p.outside}</p></main>;
}

export function Notice({ text, children }: { text: string; children?: ReactNode }) {
  return <main className="notice" role="status"><p>{text}</p>{children}</main>;
}

function Pair({ onCode }: { onCode: (code: string) => void }) {
  const [error, setError] = useState('');
  return (
    <main className="notice">
      <h1>{p.codeTitle}</h1>
      <p>{p.codeBody}</p>
      <form onSubmit={(e) => { e.preventDefault(); const c = String(new FormData(e.currentTarget).get('code') ?? '').trim(); if (parseCode(c)) onCode(c); else setError(p.badCode); }}>
        <input name="code" className="code" aria-label={p.code} autoComplete="off" spellCheck={false} autoFocus aria-invalid={!!error} aria-describedby="code-error" />
        <p id="code-error" className="problem" role="alert" hidden={!error}>{error}</p>
        <button type="submit" className="primary">{p.connect}</button>
      </form>
    </main>
  );
}

const message = (e: unknown) => String(e instanceof Error ? e.message : e);

function Versions({ link }: { link: PanelLink }) {
  const [now, setNow] = useState<Now>({ kind: 'loading' });
  const [picked, setPicked] = useState<number | null>(null);
  const [error, setError] = useState('');
  const turn = useRef(0);

  const look = useCallback(async () => {
    const mine = ++turn.current;
    try {
      const path = await filePath();
      const next: Now = !path ? { kind: 'unsaved' } : /^https?:/i.test(path) ? { kind: 'cloud' }
        : { kind: 'file', ...await link.request<Answer>('file', { path }) };
      if (mine === turn.current) { setNow(next); setError(''); }
    } catch (e) { if (mine === turn.current) setError(message(e)); }
  }, [link]);

  useEffect(() => {
    const again = () => void look();
    again();
    link.onEvent = again;
    window.addEventListener('focus', again);
    return () => { turn.current++; link.onEvent = () => {}; window.removeEventListener('focus', again); };
  }, [link, look]);

  const openApp = (file?: number) => link.request('show', { file: file ?? null }).catch((e: unknown) => setError(message(e)));
  if (error && now.kind !== 'file') return <Notice text={error}><button type="button" onClick={() => void look()}>{p.again}</button></Notice>;
  if (now.kind !== 'file') {
    if (now.kind === 'loading') return <Notice text={t.loading} />;
    return <Notice text={p[now.kind]}><button type="button" onClick={() => void look()}>{p.again}</button></Notice>;
  }
  if (!now.file) {
    return <Notice text={p.notWatched}><div className="buttons"><button type="button" className="primary" onClick={() => void openApp()}>{p.openApp}</button><button type="button" onClick={() => void look()}>{p.again}</button></div></Notice>;
  }
  const { file, versions } = now;
  const index = Math.max(0, versions.findIndex((v) => v.id === picked));
  const version = versions[index];
  return (
    <main className="panel">
      <header>
        <h1 title={file.path}><FileIcon kind={file.kind} named />{file.name}</h1>
        {now.paused && <p className="status warn">{p.paused}</p>}
        {error && <p className="problem" role="alert">{error}</p>}
      </header>
      <ul className="timeline list" aria-label={p.title}>
        {!versions.length && <li className="muted pad">{t.noVersions}</li>}
        {versions.map((v, i) => {
          const name = day(v.savedAt);
          return (
            <li key={v.id}>
              {(i === 0 || day(versions[i - 1]!.savedAt) !== name) && <h2>{name}</h2>}
              <button type="button" aria-current={v.id === version?.id} onClick={() => setPicked(i === 0 ? null : v.id)}>
                <span>{clock(v.savedAt, crowded(v.savedAt, versions))}{i === 0 && <em>{t.current}</em>} <small title={t.savedBy}>{v.author ?? t.unknownAuthor}</small></span>
                {v.label && <strong>{v.label}</strong>}
              </button>
            </li>
          );
        })}
      </ul>
      {version && <Changes key={version.id} link={link} file={file} version={version} previous={versions[index + 1]} all={versions} latest={index === 0} openApp={() => void openApp(file.id)} />}
    </main>
  );
}

function Changes({ link, file, version, previous, all, latest, openApp }: { link: PanelLink; file: FileInfo; version: Version; previous?: Version; all: Version[]; latest: boolean; openApp: () => void }) {
  const [data, setData] = useState<Comparison | null>(null);
  const [note, setNote] = useState<{ text: string; bad: boolean } | null>(null);
  const [naming, setNaming] = useState(false);
  const old = previous?.id ?? null;
  useEffect(() => {
    let current = true;
    link.request<Comparison>('compare', { old, new: version.id }).then((d) => current && setData(d), (e: unknown) => current && setNote({ text: message(e), bad: true }));
    return () => { current = false; };
  }, [link, old, version.id]);
  const run = (job: Promise<unknown>, done?: (r: unknown) => string) =>
    void job.then((r) => setNote(done ? { text: done(r), bad: false } : null), (e: unknown) => setNote({ text: message(e), bad: true }));

  return (
    <section className="changes">
      <div className="bar">
        <button type="button" title={p.replaceHint} onClick={() => run(link.request('copy', { file: file.id, version: version.id }), (name) => p.copySaved(String(name)))}>{p.saveCopy}</button>
        <button type="button" title={t.namedKept} onClick={() => setNaming(!naming)}>{version.label ? t.rename : t.nameVersion}</button>
        <button type="button" onClick={openApp}>{p.openApp}</button>
      </div>
      {naming && (
        <form className="inline" onSubmit={(e) => { e.preventDefault(); setNaming(false); run(link.request('name', { version: version.id, name: String(new FormData(e.currentTarget).get('name') ?? '') })); }}>
          <input name="name" autoFocus maxLength={100} defaultValue={version.label ?? ''} placeholder={t.namePlaceholder} aria-label={t.nameVersion} />
          <button type="submit">{t.save}</button>
        </form>
      )}
      {note && <p className={note.bad ? 'problem' : 'note'} role={note.bad ? 'alert' : 'status'}>{note.text}</p>}
      <p className="note">{previous ? `${t.compareWith} ${moment(previous.savedAt, crowded(previous.savedAt, all))}` : t.firstVersion}</p>
      {data ? <Compare data={data} viewing={old === null} go={latest ? { cell: selectCell, slide: selectSlide } : undefined} /> : !note?.bad && <p className="note" role="status">{t.comparing}</p>}
    </section>
  );
}
