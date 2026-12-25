import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import type { Cell, Comparison, Counts, Sheet, SheetRow, Workbook } from './backend';
import { DocumentView } from './Blocks';
import { SlidesView } from './Slides';
import { summarize, summarizeSlides, summarizeText, t, warning } from './strings';

const ROW = 30;
const MARK = { changed: '●', added: '+', removed: '−', moved: '↕', same: '' } as const;
const QUIET = new Set(['recalc', 'renumber']);

function totals(c: Comparison): string[] {
  if ('blocks' in c) return summarizeText(c.counts);
  if ('slides' in c) return summarizeSlides(c.counts);
  const sum = {} as Counts;
  for (const s of c.sheets) for (const [k, v] of Object.entries(s.counts ?? {})) sum[k as keyof Counts] = (sum[k as keyof Counts] ?? 0) + v;
  const out = summarize(sum);
  for (const s of c.sheets) {
    if (s.status === 'added') out.push(`${t.sheetAdded}: ${s.name}`);
    if (s.status === 'removed') out.push(`${t.sheetRemoved}: ${s.name}`);
    if (s.renamedFrom) out.push(`${s.name}: ${t.sheetRenamed(s.renamedFrom)}`);
  }
  return out;
}

/** Shows a place in the open file. Only the panel inside Office can. */
export interface Go { cell?: (sheet: string, cell: string) => void; slide?: (id: number) => void }

/** The answer in words, then what deserves a second look, then the changes themselves. */
export function Compare({ data, viewing, go }: { data: Comparison; viewing: boolean; go?: Go }) {
  const summary = useMemo(() => (viewing ? [] : totals(data)), [data, viewing]);
  const none = 'blocks' in data ? t.noTextChanges : 'slides' in data ? t.noSlideChanges : t.noChanges;
  return (
    <div className="compare">
      {!viewing && (
        <div className="summary" role="status">
          {summary.length ? <ul>{summary.map((s) => <li key={s}>{s}</li>)}</ul> : <p>{none}</p>}
        </div>
      )}
      {!!data.warnings?.length && (
        <ul className="alerts">
          {data.warnings.map((w, i) => <li key={i} className={w.type === 'tracked' || w.type === 'comments' ? 'mild' : ''}><span aria-hidden="true">{w.type === 'tracked' || w.type === 'comments' ? 'i' : '⚠'}</span>{warning(w)}</li>)}
        </ul>
      )}
      {'blocks' in data ? (data.blocks.length > 0 && <DocumentView places={data.blocks} truncated={data.truncated} />)
        : 'slides' in data ? <SlidesView slides={data.slides} viewing={viewing} truncated={data.truncated} onSlide={go?.slide} />
          : <Sheets data={data} viewing={viewing} onCell={go?.cell} />}
    </div>
  );
}

function Sheets({ data, viewing, onCell }: { data: Workbook; viewing: boolean; onCell?: Go['cell'] }) {
  const first = Math.max(0, data.sheets.findIndex((s) => s.status !== 'same'));
  const [index, setIndex] = useState(first);
  const [target, setTarget] = useState<string | null>(null);
  const [quiet, setQuiet] = useState(false);
  useEffect(() => { setIndex(first); setTarget(null); }, [data, first]);
  const sheet = data.sheets[index] ?? data.sheets[0];
  const alerts = data.sheets.flatMap((s, i) => (s.highlights ?? []).map((h) => ({ ...h, i, sheet: s.name })));
  if (!sheet) return null;
  const recalculated = sheet.counts?.recalculated ?? 0;
  const many = data.sheets.length > 1;

  return (
    <>
      {alerts.length > 0 && (
        <ul className="alerts">
          {alerts.map((a) => (
            <li key={`${a.i}${a.type}${a.cell}`}>
              <button type="button" onClick={() => { setIndex(a.i); setTarget(a.cell); }}>
                <span aria-hidden="true">⚠</span>
                {many && `${a.sheet}, `}{a.type === 'hardcoded' ? t.hardcoded(a.cell, a.value) : t.newError(a.cell, a.value)}
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="gridbar">
        <div className="tabs" role="group" aria-label={t.sheets}>
          {data.sheets.map((s, i) => (
            <button type="button" key={i} aria-pressed={i === index} onClick={() => { setIndex(i); setTarget(null); }}>
              {s.name}
              {s.status !== 'same' && !viewing && <span className="dot" title={t.rowKind.changed}>{s.status === 'added' ? '+' : s.status === 'removed' ? '−' : '●'}</span>}
            </button>
          ))}
        </div>
        {recalculated > 0 && (
          <label><input type="checkbox" checked={quiet} onChange={(e) => setQuiet(e.target.checked)} />{t.showRecalculated(recalculated)}</label>
        )}
      </div>
      <Grid key={index} sheet={sheet} target={target} quiet={quiet} viewing={viewing} onCell={onCell && ((cell) => onCell(sheet.name, cell))} />
    </>
  );
}

/** Some programs save formulas without their results; show the formula then. */
const after = (c: Cell) => c.d || (c.f ? `=${c.f}` : '');
const before = (c: Cell) => c.o || (c.of ? `=${c.of}` : '');
const news = (c: Cell | null | undefined, quiet: boolean) => c?.k !== undefined && c.o !== undefined && (quiet || !QUIET.has(c.k));

function Grid({ sheet, target, quiet, viewing, onCell }: { sheet: Sheet; target: string | null; quiet: boolean; viewing: boolean; onCell?: (cell: string) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ top: 0, height: 600 });
  const [at, setAt] = useState<[number, number] | null>(null);
  const told = useRef(onCell);
  told.current = onCell;
  useEffect(() => {
    const row = at && sheet.rows[at[0]], col = at && sheet.columns[at[1]];
    if (row && col && row.t !== 'gap' && row.new !== null && col.new !== null) told.current?.(`${col.label}${row.new}`);
  }, [at, sheet]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => setView({ top: el.scrollTop, height: el.clientHeight });
    const seen = new ResizeObserver(measure);
    seen.observe(el);
    measure();
    return () => seen.disconnect();
  }, []);

  const widths = useMemo(() => sheet.columns.map((c, i) => {
    let w = c.label.length;
    for (const r of sheet.rows) {
      if (r.t === 'gap') continue;
      const x = r.cells[i];
      if (x) w = Math.max(w, news(x, true) ? (before(x) || t.empty).length + (after(x) || t.empty).length + 6 : after(x).length);
      if (w > 34) break;
    }
    return Math.min(34, Math.max(5, w)) * 7.8 + 22;
  }), [sheet]);
  const lefts = useMemo(() => widths.reduce<number[]>((a, w) => [...a, a[a.length - 1]! + w], [64]), [widths]);
  const total = lefts[lefts.length - 1]!;

  const reveal = (r: number, c: number) => {
    const el = box.current;
    if (!el) return;
    const top = r * ROW, left = lefts[c]!, right = left + widths[c]!;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + 2 * ROW > el.scrollTop + el.clientHeight) el.scrollTop = top + 2 * ROW - el.clientHeight;
    if (left - 64 < el.scrollLeft) el.scrollLeft = left - 64;
    else if (right > el.scrollLeft + el.clientWidth) el.scrollLeft = right - el.clientWidth;
  };
  useEffect(() => {
    const m = /^([A-Z]+)(\d+)$/.exec(target ?? '');
    if (!m) return;
    const c = sheet.columns.findIndex((x) => x.new !== null && x.label === m[1]);
    const r = sheet.rows.findIndex((x) => x.t !== 'gap' && x.new === Number(m[2]));
    if (c >= 0 && r >= 0) { setAt([r, c]); reveal(r, c); box.current?.focus({ preventScroll: true }); }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [target, sheet]);

  const onKey = (e: KeyboardEvent) => {
    const step = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1], PageUp: [-15, 0], PageDown: [15, 0] }[e.key];
    if (!step || !sheet.rows.length || !sheet.columns.length) return;
    e.preventDefault();
    const clamp = (x: number, max: number) => Math.min(max, Math.max(0, x));
    let r = at ? clamp(at[0] + step[0]!, sheet.rows.length - 1) : 0;
    const c = at ? clamp(at[1] + step[1]!, sheet.columns.length - 1) : 0;
    if (sheet.rows[r]?.t === 'gap') r = clamp(r + Math.sign(step[0]! || 1), sheet.rows.length - 1);
    if (sheet.rows[r]?.t === 'gap') return;
    setAt([r, c]);
    reveal(r, c);
  };

  const from = Math.max(0, Math.floor(view.top / ROW) - 8);
  const to = Math.min(sheet.rows.length, Math.ceil((view.top + view.height) / ROW) + 8);
  const activeRow = at ? sheet.rows[at[0]] : undefined;
  const active = at && activeRow && activeRow.t !== 'gap' ? { row: activeRow, cell: activeRow.cells[at[1]], col: sheet.columns[at[1]]! } : null;

  return (
    <>
      <div
        className="grid" ref={box} role="grid" aria-label={`${t.grid}: ${sheet.name}`} tabIndex={0} aria-rowcount={sheet.rows.length + 1}
        aria-activedescendant={at ? `c${at[0]}-${at[1]}` : undefined} onKeyDown={onKey}
        onScroll={(e) => setView({ top: e.currentTarget.scrollTop, height: e.currentTarget.clientHeight })}
      >
        <div className="head" role="row" style={{ width: total }}>
          <span className="num" role="columnheader" />
          {sheet.columns.map((c, i) => (
            <span key={i} role="columnheader" style={{ width: widths[i] }} className={viewing ? '' : c.old === null ? 'added' : c.new === null ? 'removed' : ''}>
              {!viewing && c.old === null && '+ '}{!viewing && c.new === null && '− '}{c.label}
            </span>
          ))}
        </div>
        <div className="body" style={{ height: sheet.rows.length * ROW, width: total }}>
          {sheet.rows.slice(from, to).map((r, k) => {
            const i = from + k;
            const place = { top: i * ROW, width: total };
            if (r.t === 'gap') return <div key={i} className="row gap" role="row" aria-rowindex={i + 2} style={place}><span role="gridcell">{t.unchangedRows(r.n)}</span></div>;
            const kind = r.t === 'same' && r.moved ? 'moved' : r.t;
            return (
              <div key={i} className={`row ${kind}`} role="row" aria-rowindex={i + 2} style={place}>
                <span className="num" role="rowheader" title={t.rowKind[kind]}><i aria-hidden="true">{MARK[kind]}</i>{t.rowKind[kind] && <span className="sr">{t.rowKind[kind]} </span>}{r.new ?? r.old}</span>
                {r.cells.map((c, j) => (
                  <CellView key={j} id={`c${i}-${j}`} cell={c} width={widths[j]!} quiet={quiet} active={at?.[0] === i && at[1] === j} onPick={() => setAt([i, j])} />
                ))}
              </div>
            );
          })}
        </div>
      </div>
      <Detail active={active} />
      {sheet.truncated && <p className="note">{t.truncated}</p>}
    </>
  );
}

const numeric = (s: string) => /^-?[\d.,]+(e[+-]\d+)?%?$/.test(s);

function CellView({ id, cell, width, quiet, active, onPick }: { id: string; cell: Cell | null; width: number; quiet: boolean; active: boolean; onPick: () => void }) {
  const show = news(cell, quiet);
  const kind = cell?.k === 'new' ? 'added' : cell?.k === 'gone' ? 'removed' : show ? `is-${cell!.k}` : '';
  return (
    <span id={id} role="gridcell" aria-selected={active} className={`cell ${kind} ${cell && numeric(cell.d || cell.o || '') ? 'n' : ''}`} style={{ width }} onMouseDown={onPick}>
      {show && cell ? (
        <>{before(cell) !== after(cell) && <><del>{before(cell) || t.empty}</del><span aria-hidden="true" className="arrow">→</span></>}<ins>{after(cell) || t.empty}</ins></>
      ) : cell && after(cell)}
    </span>
  );
}

function Detail({ active }: { active: { row: SheetRow; cell: Cell | null | undefined; col: Sheet['columns'][number] } | null }) {
  if (!active) return <div className="detail muted">{t.cellHint}</div>;
  const { row, cell, col } = active;
  const say = (value?: string, formula?: string) => (formula ? `=${formula}${value ? `  (${value})` : ''}` : value || t.empty);
  return (
    <div className="detail" aria-live="polite">
      <strong>{col.label}{row.new ?? row.old}</strong>
      {cell?.o !== undefined && <span><b>{t.was}</b> {say(cell.o, cell.of)}</span>}
      <span>{cell?.o !== undefined && <b>{t.now}</b>} {say(cell?.d, cell?.f)}</span>
    </div>
  );
}
