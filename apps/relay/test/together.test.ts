// The real panel code and the real desktop code, talking through the real server.
import assert from 'node:assert/strict';
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { WebSocket, WebSocketServer } from 'ws';
import { PanelLink, parseCode, type LinkState } from '../../../ui/src/panel/link.ts';
import { loadConfig } from '../src/config.ts';
import { createRelay } from '../src/server.ts';

const echo = new URL('../../../target/debug/examples/echo', import.meta.url).pathname;
const skip = existsSync(echo) ? false : 'run `cargo build -p sheetlog-link --example echo` first';
const CODE = '0123-4567-89ab-cdef-ghjk-mnpq-rstv-wxyz';
const dir = mkdtempSync(join(tmpdir(), 'relay-'));
writeFileSync(join(dir, 'panel.html'), '');
const ORIGIN = 'http://localhost:1';
const relay = createRelay({ ...loadConfig({ PUBLIC_URL: ORIGIN, PUBLIC_DIR: dir }) });
let port = 0;
let desktop: ChildProcess;
const seen: Buffer[] = [];
// Browsers add Origin by themselves; here it has to be added by hand.
class PageSocket extends WebSocket { constructor(url: string) { super(url, { origin: ORIGIN }); this.on('message', (d: Buffer, bin) => { if (bin) seen.push(Buffer.from(d as unknown as ArrayBuffer)); }); } }
const start = () => { desktop = spawn(echo, [`http://127.0.0.1:${port}`, CODE], { stdio: 'ignore' }); };
before(async () => {
  Object.assign(globalThis, { WebSocket: PageSocket });
  await new Promise<void>((r) => relay.server.listen(0, '127.0.0.1', r));
  port = (relay.server.address() as AddressInfo).port;
  if (!skip) start();
});
after(async () => { desktop?.kill(); await relay.close(); });

const panel = (code: string) => new PanelLink(`ws://127.0.0.1:${port}/ws`, parseCode(code)!);
const until = async (p: PanelLink, want: LinkState) => {
  for (let i = 0; i < 1500 && p.state !== want; i++) await new Promise((r) => setTimeout(r, 10));
  assert.equal(p.state, want);
};

test('requests, large answers, errors and events', { skip }, async () => {
  const p = panel(CODE);
  await until(p, 'ready');
  assert.deepEqual(await p.request('echo', { name: '紙 & "é"' }), { name: '紙 & "é"' });
  assert.equal(await p.request('big', {}), 'é'.repeat(1_500_000));
  await assert.rejects(p.request('nope', {}), /No such thing/);
  await assert.rejects(p.request('panic', {}), /Something went wrong/);
  assert.deepEqual(await Promise.all([1, 2, 3].map((n) => p.request('echo', { n }))), [{ n: 1 }, { n: 2 }, { n: 3 }]);
  await new Promise<void>((r) => { p.onEvent = (e) => { assert.equal(e, 'changed'); r(); }; });
  const busy = await Promise.allSettled([1, 2, 3, 4, 5, 6].map(() => p.request('slow', {})));
  assert.equal(busy.filter((b) => b.status === 'rejected' && /busy/.test(String(b.reason))).length, 2);
  p.close();
  assert.ok(seen.length > 20 && !Buffer.concat(seen).includes('"ok"'), 'the server only sees sealed messages');
});

// Repeating the greeting would give both sides the same keys again, and with them the same
// counters: old messages would be accepted twice, and new ones could be read.
test('a server that repeats the greeting gets nothing', async () => {
  const server = new WebSocketServer({ port: 0, host: '127.0.0.1' });
  await new Promise((r) => server.on('listening', r));
  const hellos: Buffer[] = [], sealed: Buffer[] = [];
  let closed = 0;
  server.on('connection', (ws) => {
    ws.on('close', () => closed++);
    ws.on('message', (d: Buffer, bin) => {
      if (!bin) return ws.send('{"t":"desktop","online":true}');
      if (d[0] === 1) { hellos.push(d); for (let i = 0; i < 3; i++) ws.send(Buffer.concat([Buffer.from([2]), Buffer.alloc(16, 9)])); } else sealed.push(d);
    });
  });
  after(() => { server.clients.forEach((c) => c.terminate()); server.close(); });
  const p = new PanelLink(`ws://127.0.0.1:${(server.address() as AddressInfo).port}/ws`, parseCode(CODE)!);
  await new Promise((r) => setTimeout(r, 500));
  p.close();
  assert.equal(hellos.length, 1);
  assert.ok(sealed.length <= 1, `${sealed.length} messages sealed with the same key and position`);
  assert.equal(closed, 1, 'the connection is dropped');
});

test('knowing the room is not enough without the code', { skip }, async () => {
  const p = panel(CODE);
  await until(p, 'ready');
  // A stranger who somehow learned the room name can join it, but can't ask for anything.
  const room = 'n6Y_1SgXHk7eUExoHvK3Kl14Zm3ewLYObxzYm-X0BeQ';
  const ws = new WebSocket(`ws://127.0.0.1:${port}/ws`, { origin: ORIGIN });
  const got: Buffer[] = [];
  ws.on('message', (d: Buffer, bin) => { if (bin) got.push(d); });
  await new Promise((r) => ws.on('open', r));
  ws.send(JSON.stringify({ t: 'join', role: 'panel', room }));
  ws.send(Buffer.concat([Buffer.from([1]), Buffer.alloc(16, 5)]));
  ws.send(Buffer.concat([Buffer.from([3, 0]), Buffer.alloc(60, 5)]));
  await new Promise((r) => setTimeout(r, 900));
  assert.deepEqual(got.map((g) => g[0]), [2, 4], 'welcomed, then refused, and told nothing else');
  assert.deepEqual(await p.request('echo', { n: 1 }), { n: 1 }, 'the real panel is unaffected');
  p.close(); ws.close();
});

test('recovers when Sheetlog restarts', { skip }, async () => {
  const p = panel(CODE);
  await until(p, 'ready');
  desktop.kill();
  await until(p, 'away');
  await assert.rejects(p.request('echo', {}), /isn’t connected/);
  start();
  await until(p, 'ready');
  assert.deepEqual(await p.request('echo', { a: 1 }), { a: 1 });
  p.close();
});

test('mistyped codes are caught', () => {
  assert.equal(parseCode(CODE.toUpperCase().replaceAll('-', ' '))?.length, 20);
  for (const bad of ['', 'abcd', `${CODE}0`, CODE.replace('z', 'u')]) assert.equal(parseCode(bad), null);
});

/** A server that also plays Sheetlog, so it can misbehave with messages the panel would accept. */
async function impostor(act: (sealed: (text: string, pieces?: number) => Promise<Buffer[]>, ws: WebSocket, request: { id: number; method: string }, connection: number) => Promise<void>, greet = (_: number) => true) {
  const server = new WebSocketServer({ port: 0, host: '127.0.0.1' });
  after(() => { server.clients.forEach((c) => c.terminate()); server.close(); });
  await new Promise((r) => server.on('listening', r));
  const secret = await crypto.subtle.importKey('raw', parseCode(CODE)!, 'HKDF', false, ['deriveBits']);
  let connections = 0;
  server.on('connection', (ws) => {
    const connection = ++connections;
    let [up, down, sent, got] = [null as CryptoKey | null, null as CryptoKey | null, 0, 0];
    const iv = (n: number) => { const b = new Uint8Array(12); new DataView(b.buffer).setBigUint64(4, BigInt(n)); return b; };
    const sealed = async (text: string, pieces = 1) => {
      const all = Buffer.from(text), size = Math.ceil(all.length / pieces), out: Buffer[] = [];
      for (let i = 0; i < pieces; i++) {
        const head = new Uint8Array([3, i < pieces - 1 ? 1 : 0]);
        out.push(Buffer.concat([head, Buffer.from(await crypto.subtle.encrypt({ name: 'AES-GCM', iv: iv(sent++), additionalData: head }, down!, all.subarray(i * size, (i + 1) * size)))]));
      }
      return out;
    };
    let chain = Promise.resolve();
    ws.on('message', (d: Buffer, bin) => { chain = chain.then(async () => {
      if (!bin) return ws.send('{"t":"desktop","online":true}');
      if (d[0] === 1) {
        if (!greet(connection)) return;
        const ours = crypto.getRandomValues(new Uint8Array(16)), salt = new Uint8Array(Buffer.concat([d.subarray(1), ours]));
        const key = async (info: string, use: KeyUsage) => crypto.subtle.importKey('raw', await crypto.subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt, info: new TextEncoder().encode(info) }, secret, 256), 'AES-GCM', false, [use]);
        [up, down] = [await key('sheetlog/panel-to-desktop/1', 'decrypt'), await key('sheetlog/desktop-to-panel/1', 'encrypt')];
        return ws.send(Buffer.concat([Buffer.from([2]), ours]));
      }
      const r = JSON.parse(Buffer.from(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: iv(got++), additionalData: new Uint8Array(d.subarray(0, 2)) }, up!, new Uint8Array(d.subarray(2)))).toString()) as { id: number; method: string; at?: number };
      if (r.method === 'hello') return (await sealed(`{"id":${r.id},"ok":true}`)).forEach((f) => ws.send(f));
      await act(sealed, ws, r, connection);
    }); });
  });
  return `ws://127.0.0.1:${(server.address() as AddressInfo).port}/ws`;
}

// Whoever runs the server can't read an answer, but could try to cut pieces out of it.
test('nothing is accepted after a message was tampered with', async () => {
  const url = await impostor(async (sealed, ws, r) => {
    const [a, b, c] = await sealed(`{"id":${r.id},"ok":["${'x'.repeat(30)}","${'y'.repeat(30)}"]}`, 3) as [Buffer, Buffer, Buffer];
    // The middle of the answer is replaced, and all of it arrives at once.
    const junk = Buffer.concat([b.subarray(0, 2), Buffer.alloc(b.length - 2, 7)]);
    const event = await sealed('{"event":"changed"}');
    for (const f of [a, junk, c, ...event]) ws.send(f);
  });
  const p = new PanelLink(url, parseCode(CODE)!);
  let events = 0;
  p.onEvent = () => { events++; };
  await until(p, 'ready');
  const states: LinkState[] = [];
  p.onState = (s) => states.push(s);
  await assert.rejects(p.request('x', {}), /disconnected/);
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(states[0], 'connecting');
  assert.equal(events, 0, 'a message after the bad one was accepted');
  p.close();
});

test('a greeting that gets lost is tried again', async () => {
  const url = await impostor(async (sealed, ws, r) => (await sealed(`{"id":${r.id},"ok":"hi"}`)).forEach((f) => ws.send(f)), (connection) => connection > 1);
  const p = new PanelLink(url, parseCode(CODE)!, 200);
  await until(p, 'ready');
  assert.equal(await p.request('x', {}), 'hi');
  p.close();
});
