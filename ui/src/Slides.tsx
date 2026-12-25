import type { Line, Slide } from './backend';
import { Lines } from './Blocks';
import { t } from './strings';

const number = (s: Slide) => (s.moved ? t.slideMoved(s.old!, s.new!) : t.slide(s.new ?? s.old!));

/** The title is already shown above, unless something about it changed. */
const rest = (s: Slide): Line[] => s.rows.filter((r) => !(r.t === 'same' && r.look === 'text' && r.level === 1 && !r.moved && r.parts.map((p) => p[1]).join('').replace(/\s+/g, ' ').trim() === s.title));

/** A presentation as a list of slides. Unchanged slides are only named. */
export function SlidesView({ slides, viewing, truncated, onSlide }: { slides: Slide[]; viewing: boolean; truncated: boolean; onSlide?: (id: number) => void }) {
  return (
    <div className="reading" tabIndex={0} role="region" aria-label={t.slides}>
      <ol className="slides">
        {slides.map((s, i) => {
          const quiet = s.t === 'same' && !s.rows.length && !s.notes.length;
          const title = s.title || t.untitled;
          const rows = rest(s);
          return (
            <li key={i} className={`${s.t} ${quiet ? 'quiet' : ''}`}>
              <h2>
                <span>{number(s)}</span>
                {onSlide && s.new !== null ? <button type="button" className="link" title={t.goToSlide} onClick={() => onSlide(s.id)}>{title}</button> : <b>{title}</b>}
                {!viewing && s.t !== 'same' && <em className={s.t}>{t.slideKind[s.t]}</em>}
                {s.hidden && <em>{t.slideHidden}</em>}
              </h2>
              {rows.length > 0 && <Lines rows={rows} />}
              {s.notes.length > 0 && <section><h3>{t.speakerNotes}</h3><Lines rows={s.notes} /></section>}
            </li>
          );
        })}
      </ol>
      {truncated && <p className="note">{t.truncated}</p>}
    </div>
  );
}
