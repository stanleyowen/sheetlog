import { useEffect, useRef, useState, type KeyboardEvent } from 'react';

export interface MenuItem { label: string; run: () => void; danger?: boolean }

/** A button that opens a short list of less common actions. */
export function Menu({ label, items }: { label: string; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const entries = () => [...(box.current?.querySelectorAll<HTMLButtonElement>('[role=menuitem]') ?? [])];
  const close = () => { setOpen(false); button.current?.focus(); };

  useEffect(() => {
    if (!open) return;
    entries()[0]?.focus();
    const away = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [open]);

  const onKey = (e: KeyboardEvent) => {
    if (!open) return;
    const all = entries(), at = all.indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: (at + 1) % all.length, ArrowUp: (at - 1 + all.length) % all.length, Home: 0, End: all.length - 1 }[e.key];
    if (e.key === 'Escape') close();
    else if (e.key === 'Tab') return setOpen(false);
    else if (to === undefined) return;
    else all[to]?.focus();
    e.preventDefault();
  };

  return (
    <div className="menu" ref={box} onKeyDown={onKey}>
      <button type="button" ref={button} className="quiet" aria-haspopup="menu" aria-expanded={open} aria-label={label} title={label} onClick={() => setOpen(!open)}>
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><circle cx="3" cy="8" r="1.4" /><circle cx="8" cy="8" r="1.4" /><circle cx="13" cy="8" r="1.4" /></svg>
      </button>
      {open && (
        <div role="menu" aria-label={label}>
          {items.map((i) => <button type="button" role="menuitem" tabIndex={-1} key={i.label} className={i.danger ? 'danger' : ''} onClick={() => { close(); i.run(); }}>{i.label}</button>)}
        </div>
      )}
    </div>
  );
}
