import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { KINDS, type Backend, type Comparison, type FileInfo, type Kind, type PanelInfo, type State, type Version } from './backend';
import { Compare } from './Compare';
import { Confirm, Dialog } from './Dialog';
import { FileIcon } from './FileIcon';
import { Menu } from './Menu';
import { baseName, bytes, clock, crowded, day, moment, t } from './strings';

type Pane = 'files' | 'versions' | 'compare';
type Ask = { title: string; body: string; action: string; run: () => Promise<unknown> };

export function App({ backend }: { backend: Backend }) {
  const [state, setState] = useState<State | null>(null);
  const [fileId, setFileId] = useState<number | null>(null);
  const [pane, setPane] = useState<Pane>('files');
  const [message, setMessage] = useState<{ text: string; bad: boolean } | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [settings, setSettings] = useState(false);

  const fail = useCallback((e: unknown) => setMessage({ text: String(e instanceof Error ? e.message : e), bad: true }), []);
  const refresh = useCallback(() => backend.state().then(setState).catch(fail), [backend, fail]);
  /** Runs an action, says how it went, and shows the result. */
  const act = useCallback(async (job: () => Promise<unknown>, done?: string | ((r: unknown) => string)) => {
    setMessage(null);
    try {
      const r = await job();
      if (done) setMessage({ text: typeof done === 'function' ? done(r) : done, bad: false });
    } catch (e) { fail(e); }
    await refresh();
  }, [fail, refresh]);

  useEffect(() => { void refresh(); return backend.onChange(() => void refresh()); }, [backend, refresh]);
  useEffect(() => backend.onOpen((id) => { setSettings(false); setMessage(null); setFileId(id); setPane('versions'); }), [backend]);
  useEffect(() => {
    if (!message || message.bad) return;
    const id = setTimeout(() => setMessage(null), 6000);
    return () => clearTimeout(id);
  }, [message]);

  const file = state?.files.find((f) => f.id === fileId) ?? null;
  let body: ReactNode = <p className="center muted">{t.loading}</p>;
  if (state && !state.folders.length) body = <Welcome backend={backend} act={act} />;
  else if (state) {
    body = (
      <div className="panes" data-pane={pane}>
        <Files state={state} selected={fileId} act={act} backend={backend} onSettings={() => setSettings(true)} onPick={(id) => { setMessage(null); setFileId(id); setPane('versions'); }} />
        {file ? <History key={file.id} backend={backend} state={state} file={file} act={act} ask={setAsk} fail={fail} setPane={setPane} /> : <main className="center muted">{t.pickFile}</main>}
      </div>
    );
  }
  return (
    <>
      {state && state.folders.length > 0 && !state.kindsChosen && <NewKinds backend={backend} act={act} />}
      {body}
      {settings && state && <Settings backend={backend} state={state} act={act} ask={(a) => { setSettings(false); setAsk(a); }} onClose={() => setSettings(false)} />}
      {ask && <Confirm {...ask} onYes={() => void act(ask.run)} onClose={() => setAsk(null)} />}
      <div className="toast" role={message?.bad ? 'alert' : 'status'}>
        {message && <div className={message.bad ? 'bad' : ''}><span>{message.text}</span><button type="button" onClick={() => setMessage(null)}>{t.close}</button></div>}
      </div>
    </>
  );
}

type Act = (job: () => Promise<unknown>, done?: string | ((r: unknown) => string)) => Promise<void>;

/** For people who started with Sheetlog when it only knew Excel. Nothing more is kept until they say so. */
function NewKinds({ backend, act }: { backend: Backend; act: Act }) {
  return (
    <aside className="banner" role="region" aria-label={t.newKindsTitle}>
      <div><strong>{t.newKindsTitle}</strong><p>{t.newKindsBody}</p></div>
      <div className="buttons">
        <button type="button" onClick={() => void act(() => backend.setKinds(['excel']))}>{t.newKindsNo}</button>
        <button type="button" className="primary" onClick={() => void act(() => backend.setKinds(KINDS))}>{t.newKindsYes}</button>
      </div>
    </aside>
  );
}

/** At least one always stays on. */
function KindChoice({ kinds, onChange }: { kinds: Kind[]; onChange: (kinds: Kind[]) => void }) {
  return (
    <fieldset className="kinds">
      <legend>{t.kinds}</legend>
      {KINDS.map((k) => {
        const on = kinds.includes(k);
        return (
          <label key={k}>
            <input type="checkbox" checked={on} disabled={on && kinds.length === 1} onChange={() => onChange(KINDS.filter((x) => (x === k ? !on : kinds.includes(x))))} />
            <FileIcon kind={k} />{t.kind[k]}
          </label>
        );
      })}
    </fieldset>
  );
}

function Welcome({ backend, act }: { backend: Backend; act: Act }) {
  const [login, setLogin] = useState(true);
  const [kinds, setKinds] = useState(KINDS);
  return (
    <main className="welcome">
      <h1>{t.welcomeTitle}</h1>
      <p>{t.welcomeBody}</p>
      <KindChoice kinds={kinds} onChange={setKinds} />
      <button type="button" className="primary big" onClick={() => void act(async () => { await backend.setKinds(kinds); if (await backend.chooseFolder()) await backend.setAutostart(login); })}>{t.chooseFolder}</button>
      <label><input type="checkbox" checked={login} onChange={(e) => setLogin(e.target.checked)} />{t.startAtLogin}</label>
      <p className="muted">{t.welcomeNote}</p>
    </main>
  );
}

function Files({ state, selected, backend, act, onPick, onSettings }: { state: State; selected: number | null; backend: Backend; act: Act; onPick: (id: number) => void; onSettings: () => void }) {
  const [query, setQuery] = useState('');
  const [only, setOnly] = useState<Kind | null>(null);
  const { status } = state;
  const q = query.trim().toLocaleLowerCase();
  const present = KINDS.filter((k) => state.files.some((f) => f.kind === k));
  const kind = only && present.includes(only) ? only : null;
  const shown = state.files.filter((f) => (!kind || f.kind === kind) && (!q || f.name.toLocaleLowerCase().includes(q)));
  const watched = new Set(state.folders.filter((f) => f.watching).map((f) => f.id));
  const count = state.files.filter((f) => watched.has(f.folderId) && state.kinds.includes(f.kind) && !f.missing).length;
  const [tone, text] = status.stopped ? ['bad', t.stopped] : status.paused ? ['warn', t.paused] : status.lowDisk ? ['warn', t.lowDisk]
    : status.problems.length ? ['warn', t.someProblems(status.problems.length)] : !status.ready ? ['', t.looking] : ['good', t.protected(count)];
  return (
    <nav className="files" aria-label={t.folders}>
      <input type="search" placeholder={t.search} aria-label={t.search} value={query} onChange={(e) => setQuery(e.target.value)} />
      {present.length > 1 && (
        <div className="filter" role="group" aria-label={t.filter}>
          <button type="button" aria-pressed={!kind} onClick={() => setOnly(null)}>{t.allKinds}</button>
          {present.map((k) => <button type="button" key={k} aria-pressed={kind === k} aria-label={t.kind[k]} title={t.kind[k]} onClick={() => setOnly(kind === k ? null : k)}><FileIcon kind={k} /></button>)}
        </div>
      )}
      <div className="list">
        {(q || kind) && !shown.length && <p className="muted pad">{t.noMatches}</p>}
        {state.folders.map((folder) => {
          const files = shown.filter((f) => f.folderId === folder.id);
          if ((q || kind) && !files.length) return null;
          const note = !folder.watching ? t.folderStopped : status.offline.includes(folder.id) ? t.folderOffline : '';
          return (
            <section key={folder.id}>
              <h2 title={folder.path}>{baseName(folder.path)}{note && <small>{note}</small>}</h2>
              {!files.length && <p className="muted pad">{status.ready || note ? t.noFiles : t.looking}</p>}
              <ul>
                {files.map((f) => (
                  <li key={f.id}>
                    <button type="button" aria-current={f.id === selected} title={f.path} onClick={() => onPick(f.id)}>
                      <FileIcon kind={f.kind} named />
                      <span>{f.name}</span>
                      <small>{f.missing ? t.fileMissing : !state.kinds.includes(f.kind) ? t.folderStopped : f.lastSaved ? moment(f.lastSaved) : ''}</small>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      </div>
      <footer>
        <p className={`status ${tone}`} role="status" title={status.stopped ?? undefined}><span aria-hidden="true">{tone === 'good' ? '✓' : tone ? '!' : '…'}</span>{text}</p>
        <div>
          <button type="button" onClick={() => void act(() => backend.chooseFolder())}>{t.addFolder}</button>
          {status.paused && <button type="button" onClick={() => void act(() => backend.setPaused(false))}>{t.resume}</button>}
          <button type="button" onClick={onSettings}>{t.settings}</button>
        </div>
      </footer>
    </nav>
  );
}

function History({ backend, state, file, act, ask, fail, setPane }: { backend: Backend; state: State; file: FileInfo; act: Act; ask: (a: Ask) => void; fail: (e: unknown) => void; setPane: (p: Pane) => void }) {
  const [versions, setVersions] = useState<Version[] | null>(null);
  const [older, setOlder] = useState<FileInfo[]>([]);
  const [picked, setPicked] = useState<number | null>(null);
  const load = useCallback(() => {
    backend.timeline(file.id).then(setVersions).catch(fail);
    backend.suggestions(file.id).then(setOlder).catch(fail);
  }, [backend, file.id, fail]);
  // The app state is fetched again after every change, so follow it.
  useEffect(load, [load, state]);

  const index = Math.max(0, versions?.findIndex((v) => v.id === picked) ?? 0);
  const version = versions?.[index];
  const days = useMemo(() => {
    const out: { name: string; items: Version[] }[] = [];
    for (const v of versions ?? []) {
      const name = day(v.savedAt);
      if (out.at(-1)?.name === name) out.at(-1)!.items.push(v); else out.push({ name, items: [v] });
    }
    return out;
  }, [versions]);

  return (
    <>
      <section className="versions" aria-label={file.name}>
        <header>
          <button type="button" className="back" onClick={() => setPane('files')}>{t.back}</button>
          <div className="name">
            <h1 title={file.path}><FileIcon kind={file.kind} named />{file.name}</h1>
            <Menu label={t.moreActions} items={[
              ...(file.missing ? [] : [{ label: t.showInFolder, run: () => void act(() => backend.reveal(file.id)) }]),
              { label: t.forgetFile, danger: true, run: () => ask({ title: t.forgetFileTitle(file.name), body: t.forgetFileBody, action: t.deleteHistory, run: () => backend.forgetFile(file.id) }) },
            ]} />
          </div>
          <p className="muted">{file.missing ? t.fileMissing : t.versions(versions?.length ?? file.versions)}</p>
        </header>
        <div className="list">
          {versions && !versions.length && <p className="muted pad">{t.noVersions}</p>}
          {days.map((d) => (
            <section key={d.name}>
              <h2>{d.name}</h2>
              <ul>
                {d.items.map((v) => (
                  <li key={v.id}>
                    <button type="button" aria-current={v.id === version?.id} onClick={() => { setPicked(v.id === versions?.[0]?.id ? null : v.id); setPane('compare'); }}>
                      <span>{clock(v.savedAt, crowded(v.savedAt, versions ?? []))}{v.id === versions?.[0]?.id && <em>{t.current}</em>}</span>
                      <small title={t.savedBy}>{v.author ?? t.unknownAuthor}</small>
                      {v.label && <strong>{v.label}</strong>}
                      {v.fileId !== file.id && <small>{t.fromFile(v.fileName)}</small>}
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
          {older.length > 0 && (
            <aside>
              <p>{t.olderCopies}</p>
              {older.slice(0, 5).map((f) => <div key={f.id}><span title={f.path}>{f.name}</span><button type="button" onClick={() => void act(() => backend.link(file.id, f.id))}>{t.addToTimeline}</button></div>)}
            </aside>
          )}
        </div>
      </section>
      {version && versions ? (
        <VersionView key={version.id} backend={backend} state={state} file={file} version={version} previous={versions[index + 1]} all={versions} act={act} setPane={setPane} />
      ) : <main />}
    </>
  );
}

function VersionView({ backend, state, file, version, previous, all, act, setPane }: { backend: Backend; state: State; file: FileInfo; version: Version; previous?: Version; all: Version[]; act: Act; setPane: (p: Pane) => void }) {
  const [base, setBase] = useState<number | 'none' | null>(null);
  const [data, setData] = useState<Comparison | null>(null);
  const [error, setError] = useState('');
  const [slow, setSlow] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [naming, setNaming] = useState(false);
  const against = base === 'none' ? null : base ?? previous?.id ?? null;
  const turn = useRef(0);

  useEffect(() => {
    const mine = ++turn.current;
    const current = () => mine === turn.current;
    setData(null); setError(''); setSlow(false);
    const wait = setTimeout(() => setSlow(true), 200);
    (against === null ? backend.view(version.id) : backend.compare(against, version.id))
      .then((d) => current() && setData(d))
      .catch((e: unknown) => current() && setError(String(e instanceof Error ? e.message : e)))
      .finally(() => clearTimeout(wait));
    return () => { clearTimeout(wait); turn.current++; };
  }, [backend, version.id, against]);

  const others = state.files.filter((f) => f.id !== file.id && f.kind === file.kind && f.latestId !== null);
  return (
    <main className="version">
      <header>
        <button type="button" className="back" onClick={() => setPane('versions')}>{t.back}</button>
        <div className="title">
          <h1>{moment(version.savedAt, crowded(version.savedAt, all))}</h1>
          {naming ? (
            <form onSubmit={(e) => { e.preventDefault(); const name = String(new FormData(e.currentTarget).get('name') ?? ''); setNaming(false); void act(() => backend.nameVersion(version.id, name)); }}>
              <input name="name" autoFocus maxLength={100} defaultValue={version.label ?? ''} placeholder={t.namePlaceholder} aria-label={t.nameVersion} onKeyDown={(e) => e.key === 'Escape' && setNaming(false)} />
              <button type="submit">{t.save}</button>
            </form>
          ) : (
            <p>{version.label && <strong>{version.label} </strong>}<button type="button" className="link" title={t.namedKept} onClick={() => setNaming(true)}>{version.label ? t.rename : t.nameVersion}</button>
              {version.fileId !== file.id && <button type="button" className="link" onClick={() => void act(() => backend.unlink(file.id, version.fileId))}>{t.removeFromTimeline}</button>}</p>
          )}
        </div>
        <div className="buttons">
          <button type="button" title={t.openHint} onClick={() => void act(() => backend.openVersion(version.id))}>{t.open}</button>
          <button type="button" className="primary" onClick={() => setRestoring(true)}>{t.restore}</button>
        </div>
      </header>
      <label className="against">{t.compareWith}
        <select value={against ?? 'none'} onChange={(e) => setBase(e.target.value === 'none' ? 'none' : Number(e.target.value))}>
          <option value="none">{t.nothing}</option>
          <optgroup label={t.thisFile}>{all.filter((v) => v.id !== version.id).map((v) => <option key={v.id} value={v.id}>{moment(v.savedAt, crowded(v.savedAt, all))}{v.label ? ` (${v.label})` : ''}</option>)}</optgroup>
          {others.length > 0 && <optgroup label={t.otherFiles}>{others.map((f) => <option key={f.id} value={f.latestId!}>{f.name}</option>)}</optgroup>}
        </select>
      </label>
      {!previous && base === null && !error && <p className="note">{t.firstVersion}</p>}
      {error && <p className="problem" role="alert">{error}</p>}
      {!data && !error && slow && <p className="center muted" role="status">{t.comparing}</p>}
      {data && <Compare data={data} viewing={against === null} />}
      {restoring && (
        <Dialog title={t.restoreTitle} onClose={() => setRestoring(false)}>
          <p className="muted">{moment(version.savedAt, crowded(version.savedAt, all))}</p>
          <button type="button" autoFocus className="choice" onClick={() => { setRestoring(false); void act(() => backend.restoreCopy(file.id, version.id), (name) => t.restoredCopy(String(name))); }}>
            <strong>{t.restoreCopy}</strong><span>{t.restoreCopyHint}</span>
          </button>
          <button type="button" className="choice" onClick={() => { setRestoring(false); void act(() => backend.restoreReplace(file.id, version.id), t.restored); }}>
            <strong>{t.restoreReplace}</strong><span>{t.restoreReplaceHint}</span>
          </button>
          <div className="actions"><button type="button" onClick={() => setRestoring(false)}>{t.cancel}</button></div>
        </Dialog>
      )}
    </main>
  );
}

function Settings({ backend, state, act, ask, onClose }: { backend: Backend; state: State; act: Act; ask: (a: Ask) => void; onClose: () => void }) {
  const { usage, status } = state;
  return (
    <Dialog title={t.settings} onClose={onClose} wide>
      <label><input type="checkbox" checked={state.autostart} onChange={(e) => void act(() => backend.setAutostart(e.target.checked))} />{t.startAtLogin}</label>
      <button type="button" onClick={() => void act(() => backend.setPaused(!status.paused))}>{status.paused ? t.resume : t.pause}</button>
      <KindChoice kinds={state.kinds} onChange={(kinds) => void act(() => backend.setKinds(kinds))} />
      <p className="muted">{t.kindsHint}</p>
      <h3>{t.folders}</h3>
      <ul className="rows">
        {state.folders.map((f) => (
          <li key={f.id}><span title={f.path}>{f.path}{!f.watching && <small>{t.folderStopped}. {t.watchAgain}</small>}</span>
            {f.watching && <button type="button" onClick={() => void act(() => backend.removeFolder(f.id, false))}>{t.stopWatching}</button>}
            <button type="button" onClick={() => ask({ title: t.forgetFolderTitle(baseName(f.path)), body: t.forgetFileBody, action: t.deleteHistory, run: () => backend.removeFolder(f.id, true) })}>{t.forgetFolder}</button></li>
        ))}
      </ul>
      {status.problems.length > 0 && <><h3>{t.problems}</h3><ul className="rows">{status.problems.map((p) => <li key={p.path}><span title={p.path}>{baseName(p.path)}<small>{p.why}</small></span></li>)}</ul></>}
      <PanelSettings backend={backend} panel={state.panel} act={act} />
      <h3>{t.storage}</h3>
      <p>{t.storageUse(usage.versions, bytes(usage.bytes), bytes(usage.free))}</p>
      <p className="muted">{t.cleanUp}</p>
      <p className="muted">{t.notBackup}</p>
      <p className="muted">{t.privacy}</p>
      <div className="actions">
        <button type="button" className="danger" onClick={() => ask({ title: t.forgetAllTitle, body: t.forgetAllBody, action: t.deleteAll, run: () => backend.forgetEverything() })}>{t.forgetAll}</button>
        <button type="button" autoFocus onClick={onClose}>{t.close}</button>
      </div>
    </Dialog>
  );
}

/** Where the Office panel connects, unless someone runs their own server. */
const PANEL_SERVER = 'sheetlog.stanleyowen.com';

function PanelSettings({ backend, panel, act }: { backend: Backend; panel: PanelInfo | null; act: Act }) {
  return (
    <>
      <h3>{t.panel}</h3>
      <p className="muted">{t.panelAbout}</p>
      {panel ? (
        <>
          <p role="status">{panel.address.replace('https://', '')}: {panel.link.state === 'online' ? t.panelOnline(panel.link.panels) : t.panelConnecting}</p>
          <label className="stack">{t.panelCode}<input readOnly className="code" value={panel.code} onFocus={(e) => e.target.select()} /></label>
          <p className="muted">{t.panelSecret}</p>
          <div className="buttons">
            <button type="button" onClick={() => void act(() => navigator.clipboard.writeText(panel.code), t.copied)}>{t.copy}</button>
            <button type="button" onClick={() => void act(() => backend.disconnectPanel())}>{t.panelDisconnect}</button>
          </div>
        </>
      ) : (
        <>
          <button type="button" onClick={() => void act(() => backend.connectPanel(PANEL_SERVER))}>{t.panelConnect}</button>
          <details className="advanced">
            <summary>{t.panelAdvanced}</summary>
            <p className="muted">{t.panelOwnServer}</p>
            <form className="inline" onSubmit={(e) => { e.preventDefault(); const address = String(new FormData(e.currentTarget).get('address') ?? ''); void act(() => backend.connectPanel(address)); }}>
              <input name="address" required spellCheck={false} autoCapitalize="off" placeholder={t.panelPlaceholder} aria-label={t.panelAddress} />
              <button type="submit">{t.panelConnectOwn}</button>
            </form>
          </details>
        </>
      )}
    </>
  );
}
