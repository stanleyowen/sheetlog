// The panel's half of the encrypted connection. See crates/link/src/crypto.rs, which must match.

const HELLO = 1, WELCOME = 2, SEALED = 3, REFUSED = 4;
const PIECE = 128 * 1024;
const LETTERS = '0123456789abcdefghjkmnpqrstvwxyz';
const REPLY_WAIT = 60_000;

/** `connecting`: reaching the server. `away`: Sheetlog isn't running. `refused`: the code is wrong. */
export type LinkState = 'connecting' | 'away' | 'ready' | 'refused';

/** The 20 bytes behind a code, or null if it was mistyped. */
export function parseCode(text: string): Uint8Array<ArrayBuffer> | null {
  const s = text.toLowerCase().replace(/[^a-z0-9]/g, '').replace(/o/g, '0').replace(/[il]/g, '1');
  if (s.length !== 32) return null;
  const out = new Uint8Array(20);
  let n = 0, bits = 0, at = 0;
  for (const c of s) {
    const v = LETTERS.indexOf(c);
    if (v < 0) return null;
    n = (n << 5) | v;
    bits += 5;
    if (bits >= 8) { bits -= 8; out[at++] = n >> bits; n &= (1 << bits) - 1; }
  }
  return out;
}

const utf8 = (s: string) => new TextEncoder().encode(s);
const derive = (secret: CryptoKey, salt: Uint8Array<ArrayBuffer>, info: string) =>
  crypto.subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt, info: utf8(info) }, secret, 256);

class Direction {
  private count = 0;
  readonly key: CryptoKey;
  constructor(key: CryptoKey) { this.key = key; }
  nonce(): Uint8Array<ArrayBuffer> {
    const n = new Uint8Array(12);
    new DataView(n.buffer).setBigUint64(4, BigInt(this.count++));
    return n;
  }
}

type Waiting = { ok: (v: unknown) => void; fail: (e: Error) => void; timer: ReturnType<typeof setTimeout> };

export class PanelLink {
  onState: (s: LinkState) => void = () => {};
  onEvent: (name: string) => void = () => {};
  private readonly url: string;
  private readonly code: Uint8Array<ArrayBuffer>;
  private socket: WebSocket | null = null;
  private keys: { send: Direction; receive: Direction } | null = null;
  private ours = new Uint8Array(16);
  /** Greetings sent and not answered yet. */
  private greeted = 0;
  private secret: CryptoKey | null = null;
  private partial: Uint8Array[] = [];
  // Sealing and opening are asynchronous, but the order of messages matters.
  private outgoing: Promise<unknown> = Promise.resolve();
  private incoming: Promise<unknown> = Promise.resolve();
  private readonly waiting = new Map<number, Waiting>();
  private nextId = 1;
  private delay = 1000;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private readonly patience: number;
  private stuck: ReturnType<typeof setTimeout> | undefined;
  private closed = false;
  state: LinkState = 'connecting';

  /** `patience` is how long a greeting may go unanswered before starting over. */
  constructor(url: string, code: Uint8Array<ArrayBuffer>, patience = 15_000) {
    this.url = url;
    this.patience = patience;
    this.code = code;
    void this.open();
  }

  private set(s: LinkState): void {
    if (s !== 'connecting') clearTimeout(this.stuck);
    if (this.state === s) return;
    this.state = s;
    if (s !== 'ready') this.drop('Sheetlog was disconnected. Try again in a moment.');
    this.onState(s);
  }

  private drop(why: string): void {
    this.keys = null;
    this.partial = [];
    for (const w of this.waiting.values()) { clearTimeout(w.timer); w.fail(new Error(why)); }
    this.waiting.clear();
  }

  private async open(): Promise<void> {
    this.secret ??= await crypto.subtle.importKey('raw', this.code, 'HKDF', false, ['deriveBits']);
    const room = btoa(String.fromCharCode(...new Uint8Array(await derive(this.secret, new Uint8Array(), 'sheetlog/room/1'))))
      .replace(/\+/g, '-').replace(/\//g, '_').replace(/=/g, '');
    if (this.closed) return;
    const ws = new WebSocket(this.url);
    this.socket = ws;
    this.greeted = 0;
    ws.binaryType = 'arraybuffer';
    ws.onopen = () => ws.send(JSON.stringify({ t: 'join', role: 'panel', room }));
    ws.onmessage = (e: MessageEvent<string | ArrayBuffer>) => {
      this.incoming = this.incoming.then(() => (this.socket === ws ? this.receive(e.data, ws) : undefined)).catch(() => this.end(ws));
    };
    ws.onclose = () => this.end(ws);
  }

  /** Ends a connection at once and starts another. After a message that was tampered with, nothing
   * more may be accepted, and closing alone still lets through what has already arrived. */
  private end(ws: WebSocket): void {
    if (this.socket !== ws) return;
    this.socket = null;
    clearTimeout(this.stuck);
    this.drop('Sheetlog was disconnected. Try again in a moment.');
    ws.close();
    if (this.closed || this.state === 'refused') return;
    this.set('connecting');
    this.retry = setTimeout(() => void this.open(), this.delay * (1 + Math.random() / 2));
    this.delay = Math.min(this.delay * 2, 30_000);
  }

  private hello(): void {
    // Sheetlog starts every connection with nothing open, so the panel has to ask for its file again.
    this.set('connecting');
    this.drop('Sheetlog was disconnected. Try again in a moment.');
    crypto.getRandomValues(this.ours);
    this.greeted++;
    const ws = this.socket;
    if (!ws) return;
    ws.send(new Uint8Array([HELLO, ...this.ours]));
    // The greeting or its answer may get lost, for example when the computer wakes up.
    clearTimeout(this.stuck);
    this.stuck = setTimeout(() => this.end(ws), this.patience);
  }

  private async receive(data: string | ArrayBuffer, ws: WebSocket): Promise<void> {
    if (typeof data === 'string') {
      const m = JSON.parse(data) as { t?: string; online?: boolean };
      if (m.t !== 'desktop') return;
      this.delay = 1000;
      if (m.online) this.hello(); else this.set('away');
      return;
    }
    const f = new Uint8Array(data);
    if (f[0] === WELCOME && f.length === 17) {
      // Each greeting is answered once. A second answer would start the same keys over from the
      // first message, so that old messages are accepted again and new ones could be read.
      if (this.greeted === 0) throw new Error('unexpected greeting');
      // An answer to an earlier greeting, which this one has replaced.
      if (--this.greeted > 0) return;
      const salt = new Uint8Array(32);
      salt.set(this.ours); salt.set(f.subarray(1), 16);
      const key = async (info: string, use: KeyUsage) =>
        new Direction(await crypto.subtle.importKey('raw', await derive(this.secret!, salt, info), 'AES-GCM', false, [use]));
      const keys = { send: await key('sheetlog/panel-to-desktop/1', 'encrypt'), receive: await key('sheetlog/desktop-to-panel/1', 'decrypt') };
      if (this.socket !== ws) return;
      this.keys = keys;
      // Proves the code right away instead of on the first real request.
      this.request('hello', {}).then(() => this.set('ready'), () => {});
    } else if (f[0] === SEALED && this.keys) {
      const { receive } = this.keys;
      const piece = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: receive.nonce(), additionalData: f.slice(0, 2) }, receive.key, f.slice(2));
      if (this.socket !== ws) return;
      this.partial.push(new Uint8Array(piece));
      if (f[1] !== 0) return;
      const text = await new Blob(this.partial as BlobPart[]).text();
      if (this.socket !== ws) return;
      this.partial = [];
      const m = JSON.parse(text) as { id?: number; ok?: unknown; error?: string; event?: string };
      if (m.event) return this.onEvent(m.event);
      const w = this.waiting.get(m.id ?? 0);
      if (!w) return;
      this.waiting.delete(m.id!);
      clearTimeout(w.timer);
      if (m.error !== undefined) w.fail(new Error(m.error)); else w.ok(m.ok);
    } else if (f[0] === REFUSED) {
      this.set('refused');
      this.close();
    }
  }

  request<T>(method: string, params: object): Promise<T> {
    const { keys, socket } = this;
    if (!keys || !socket) return Promise.reject(new Error('Sheetlog isn’t connected.'));
    const id = this.nextId++;
    const message = utf8(JSON.stringify({ id, method, params, at: Date.now() }));
    this.outgoing = this.outgoing.then(async () => {
      for (let at = 0; at === 0 || at < message.length; at += PIECE) {
        const head = new Uint8Array([SEALED, at + PIECE < message.length ? 1 : 0]);
        const body = await crypto.subtle.encrypt({ name: 'AES-GCM', iv: keys.send.nonce(), additionalData: head }, keys.send.key, message.slice(at, at + PIECE));
        const frame = new Uint8Array(2 + body.byteLength);
        frame.set(head); frame.set(new Uint8Array(body), 2);
        if (this.keys === keys && socket.readyState === WebSocket.OPEN) socket.send(frame);
      }
    }).catch(() => {});
    return new Promise<T>((ok, fail) => {
      const timer = setTimeout(() => { this.waiting.delete(id); fail(new Error('Sheetlog took too long to answer.')); }, REPLY_WAIT);
      this.waiting.set(id, { ok: ok as (v: unknown) => void, fail, timer });
    });
  }

  close(): void {
    this.closed = true;
    clearTimeout(this.retry);
    clearTimeout(this.stuck);
    this.drop('Sheetlog was disconnected.');
    this.socket?.close();
  }
}
