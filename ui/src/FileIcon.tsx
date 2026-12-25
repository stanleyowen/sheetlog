import type { Kind } from './backend';
import { t } from './strings';

/** A sheet of paper with a grid, lines of text, or a chart. Told apart by shape as well as colour. */
const INSIDE: Record<Kind, string> = {
  excel: 'M5 8.5h6M5 11h6M5 13.5h6M8 8.5v5',
  word: 'M5 8.5h6M5 11h6M5 13.5h3.5',
  powerpoint: 'M5.75 13.5v-2.5M8 13.5V8.5M10.25 13.5v-3.75',
};

export function FileIcon({ kind, named }: { kind: Kind; named?: boolean }) {
  return (
    <svg className={`icon ${kind}`} viewBox="0 0 16 18" width="16" height="18" role={named ? 'img' : undefined} aria-label={named ? t.kind[kind] : undefined} aria-hidden={!named}>
      <path className="paper" d="M2.5.75h7L14.25 5.5v10.75a1 1 0 0 1-1 1H2.75a1 1 0 0 1-1-1V1.75a1 1 0 0 1 1-1z" />
      <path d="M9.5.75V5.5h4.75" />
      <path d={INSIDE[kind]} />
    </svg>
  );
}
