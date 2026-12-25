import type { Block, Line, Part, Place } from './backend';
import { t } from './strings';

const MARK = { changed: '●', added: '+', removed: '−', moved: '↕', same: '' } as const;

function Words({ parts }: { parts: Part[] }) {
  return <>{parts.map(([op, s], i) => (op > 0 ? <ins key={i}>{s}</ins> : op < 0 ? <del key={i}>{s}</del> : <span key={i}>{s}</span>))}</>;
}

/** A table row arrives as one text with tabs between its cells. */
function cells(parts: Part[]): Part[][] {
  const out: Part[][] = [[]];
  for (const [op, s] of parts) s.split('\t').forEach((piece, i) => { if (i) out.push([]); if (piece) out.at(-1)!.push([op, piece]); });
  return out;
}

function Content({ b }: { b: Block }) {
  if (b.look === 'row') return <div className="cells">{cells(b.parts).map((c, i) => <span key={i}><Words parts={c} /></span>)}</div>;
  if (b.look !== 'text') {
    const name = b.parts.map((p) => p[1]).join('');
    return <p className="figure"><b>{t.look[b.look]}{b.t === 'changed' && `, ${t.replaced}`}</b>{name && <span>{name}</span>}</p>;
  }
  // Headings are only styled as such: this is a list of changes, not the page's own outline.
  return <p className={b.level ? `heading h${Math.min(b.level, 3)}` : b.list ? 'bullet' : ''}><Words parts={b.parts} /></p>;
}

/** Text, table rows and pictures, with what happened to each. */
export function Lines({ rows }: { rows: Line[] }) {
  return (
    <ol className="lines">
      {rows.map((b, i) => {
        if (b.t === 'gap') return <li key={i} className="gap">{t.unchangedParts(b.n)}</li>;
        const kind = b.t === 'same' && b.moved ? 'moved' : b.t;
        return (
          <li key={i} className={`${kind} ${b.look}`}>
            <span className="mark" title={t.lineKind[kind]}><i aria-hidden="true">{MARK[kind]}</i>{t.lineKind[kind] && <span className="sr">{t.lineKind[kind]}: </span>}</span>
            <div>
              {b.by && <small className="by">{b.by}</small>}
              <Content b={b} />
              {b.moved && <small>{t.lineKind.moved}</small>}
            </div>
          </li>
        );
      })}
    </ol>
  );
}

/** A Word document: only the parts around each change, or all of it when nothing is compared. */
export function DocumentView({ places, truncated }: { places: Place[]; truncated: boolean }) {
  return (
    <div className="reading" tabIndex={0} role="region" aria-label={t.document}>
      <div className="page">
        {places.map((p) => (
          <section key={p.place}>
            {(places.length > 1 || p.place !== 'body') && <h2>{t.place[p.place]}</h2>}
            <Lines rows={p.rows} />
          </section>
        ))}
        {truncated && <p className="note">{t.truncated}</p>}
      </div>
    </div>
  );
}
