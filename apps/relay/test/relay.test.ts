import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, symlinkSync, writeFileSync } from 'node:fs';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { WebSocket } from 'ws';
import { loadConfig } from '../src/config.ts';
import { createRelay, limitKeys, parsePart } from '../src/server.ts';

const dir = mkdtempSync(join(tmpdir(), 'relay-'));
writeFileSync(join(dir, 'panel.html'), '<!doctype html>panel');
mkdirSync(join(dir, 'site'));
writeFileSync(join(dir, 'site', 'index.html'), '<!doctype html>site');
writeFileSync(join(dir, 'secret.env'), 'no');
writeFileSync(join(dir, '.hidden.js'), 'no');
const elsewhere = mkdtempSync(join(tmpdir(), 'elsewhere-'));
writeFileSync(join(elsewhere, 'other.js'), 'no');
symlinkSync(elsewhere, join(dir, 'linked'));
mkdirSync(join(dir, 'assets'));
writeFileSync(join(dir, 'assets', 'panel.js'), 'yes');
writeFileSync(join(dir, 'assets', 'intro.mp4'), '0123456789');
const ORIGIN = 'https://sheetlog.example.com';
const relay = createRelay({ ...loadConfig({ PUBLIC_URL: ORIGIN, PUBLIC_DIR: dir }), maxConnectionsPerIp: 6 });
let base = '';
before(async () => { await new Promise<void>((r) => relay.server.listen(0, '127.0.0.1', r)); base = `127.0.0.1:${(relay.server.address() as AddressInfo).port}`; });
after(() => relay.close());

const ROOM = 'r'.repeat(43);
class Client {
  readonly ws: WebSocket;
  readonly got: (string | Buffer)[] = [];
  readonly closed: Promise<number>;
  constructor(role: 'desktop' | 'panel' | null, room = ROOM) {
    this.ws = new WebSocket(`ws://${base}/ws`, role === 'panel' ? { origin: ORIGIN } : {});
    this.ws.on('message', (d: Buffer, bin) => this.got.push(bin ? d : d.toString()));
    this.ws.on('error', () => {});
    this.closed = new Promise((r) => this.ws.on('close', r));
    if (role) this.ws.on('open', () => this.ws.send(JSON.stringify({ t: 'join', role, room })));
  }
  async next(): Promise<string | Buffer> {
    for (let i = 0; i < 200; i++) { if (this.got.length) return this.got.shift()!; await new Promise((r) => setTimeout(r, 5)); }
    throw new Error('nothing arrived');
  }
}
const settle = () => new Promise((r) => setTimeout(r, 60));

test('passes messages both ways, only to the right panel', async () => {
  const d = new Client('desktop'); await settle();
  const a = new Client('panel'); assert.equal(await a.next(), '{"t":"desktop","online":true}');
  const b = new Client('panel'); await b.next();
  a.ws.send(Buffer.from('hi'));
  const m = await d.next() as Buffer;
  assert.equal(m.subarray(4).toString(), 'hi');
  d.ws.send(Buffer.concat([m.subarray(0, 4), Buffer.from('yo')]));
  assert.equal((await a.next()).toString(), 'yo');
  await settle(); assert.equal(b.got.length, 0);
  a.ws.close(); assert.deepEqual(JSON.parse(String(await d.next())), { t: 'left', panel: m.readUInt32BE(0) });
  d.ws.close(); assert.equal(await b.next(), '{"t":"desktop","online":false}');
  b.ws.close(); await settle(); assert.equal(relay.rooms.size, 0);
});

test('rooms are separate', async () => {
  const d = new Client('desktop'), p = new Client('panel', 'x'.repeat(43));
  assert.equal(await p.next(), '{"t":"desktop","online":false}');
  p.ws.send(Buffer.from('hi')); await settle(); assert.equal(d.got.length, 0);
  d.ws.close(); p.ws.close(); await settle();
});

test('a reconnecting desktop replaces the old connection', async () => {
  const one = new Client('desktop'); await settle();
  const two = new Client('desktop'); assert.equal(await one.closed, 4003);
  const p = new Client('panel'); assert.equal(await p.next(), '{"t":"desktop","online":true}');
  two.ws.close(); p.ws.close(); await settle();
});

test('refuses other websites, bad joins and oversized messages', async () => {
  const other = new WebSocket(`ws://${base}/ws`, { origin: 'https://evil.example' });
  assert.match(await new Promise<string>((r) => other.on('error', (e) => r(e.message))), /403/);
  const bad = new Client(null); bad.ws.on('open', () => bad.ws.send('{"t":"join","room":"short","role":"desktop"}')); assert.equal(await bad.closed, 4000);
  // A web page can't pose as the desktop app.
  const page = new WebSocket(`ws://${base}/ws`, { origin: ORIGIN });
  page.on('open', () => page.send(JSON.stringify({ t: 'join', room: ROOM, role: 'desktop' })));
  assert.equal(await new Promise((r) => page.on('close', r)), 4000);
  const big = new Client('desktop'); await settle(); big.ws.send(Buffer.alloc(200 * 1024)); assert.equal(await big.closed, 1009);
});

test('limits connections from one address', async () => {
  const many = Array.from({ length: 6 }, () => new Client('desktop', 'm'.repeat(43)));
  await settle();
  const live = Array.from({ length: 7 }, () => new Client('panel'));
  await settle();
  assert.ok(live.some((c) => c.ws.readyState === WebSocket.CLOSED));
  for (const c of [...many, ...live]) c.ws.terminate();
  await settle();
});

test('serves only the panel and the website, with strict headers', async () => {
  const get = (p: string) => fetch(`http://${base}${p}`);
  const page = await get('/panel.html');
  assert.equal(page.status, 200);
  assert.match(page.headers.get('content-security-policy') ?? '', /default-src 'none'.*connect-src 'self' wss:\/\/sheetlog\.example\.com/);
  for (const p of ['/secret.env', '/../package.json', '/%2e%2e/package.json', '/.hidden.js', '/linked/other.js', '/site/index.html']) assert.equal((await get(p)).status, 404, p);
  const site = await get('/');
  assert.equal(await site.text(), '<!doctype html>site');
  assert.doesNotMatch(site.headers.get('content-security-policy') ?? 'script-src', /script-src|connect-src|https:/);
  assert.match(site.headers.get('content-security-policy') ?? '', /default-src 'none'.*frame-ancestors 'none'/);
  assert.match((await get('/assets/panel.js')).headers.get('cache-control') ?? '', /immutable/);
  assert.match(await (await get('/manifest.xml')).text(), /<SourceLocation DefaultValue="https:\/\/sheetlog\.example\.com\/panel\.html"/);
  assert.equal((await fetch(`http://${base}/panel.html`, { method: 'POST' })).status, 405);
});

test('sends a video in parts', async () => {
  const get = (range?: string) => fetch(`http://${base}/assets/intro.mp4`, { headers: range ? { range } : {} });
  const whole = await get();
  // Without the length, Cloudflare can't send parts of a file it has stored.
  assert.deepEqual([whole.status, whole.headers.get('accept-ranges'), whole.headers.get('content-length'), await whole.text()], [200, 'bytes', '10', '0123456789']);
  for (const [range, text, where] of [['bytes=0-1', '01', '0-1'], ['bytes=4-', '456789', '4-9'], ['bytes=-3', '789', '7-9'], ['bytes=8-99', '89', '8-9'], ['bytes=-99', '0123456789', '0-9']] as const) {
    const r = await get(range);
    assert.deepEqual([r.status, r.headers.get('content-length'), await r.text(), r.headers.get('content-range')], [206, String(text.length), text, `bytes ${where}/10`], range);
  }
  assert.equal((await get('bytes=10-')).status, 416);
  for (const odd of ['bytes=5-2', 'bytes=0-1,3-4', 'bytes=-', 'items=0-1', 'bytes=a-b']) assert.equal((await get(odd)).status, 200, odd);
  assert.equal(parsePart('bytes=-0', 10), 'outside');
  assert.equal((await fetch(`http://${base}/assets/panel.js`, { headers: { range: 'bytes=0-1' } })).status, 200);
});

test('settings are checked', () => {
  assert.throws(() => loadConfig({ PUBLIC_URL: 'http://sheetlog.example.com' }));
  assert.throws(() => loadConfig({ PUBLIC_URL: 'https://example.com/path' }));
  assert.throws(() => loadConfig({ NODE_ENV: 'production' }));
  assert.deepEqual(limitKeys('2001:db8:1:2:3:4:5:6'), limitKeys('2001:DB8:1:2::9'));
  assert.deepEqual(limitKeys('2001:db8:1:2::9'), ['2001:db8:1:2', '2001:db8:1::/48']);
  assert.deepEqual(limitKeys('::ffff:10.0.0.1'), ['10.0.0.1']);
});

test('drops connections that try to fill the server’s memory', async () => {
  // A message left unfinished in many small pieces.
  const c = new Client('desktop', 'f'.repeat(43));
  await settle();
  for (let i = 0; i < 100 && c.ws.readyState === WebSocket.OPEN; i++) c.ws.send(Buffer.alloc(8), { fin: false });
  assert.equal(await c.closed, 1008);
});

test('the add-in covers Excel, Word and PowerPoint and may only read', async () => {
  const xml = await (await fetch(`http://${base}/manifest.xml`)).text();
  for (const h of ['Workbook', 'Document', 'Presentation']) {
    assert.equal(xml.split(`<Host Name="${h}"/>`).length, 2);
    assert.equal(xml.split(`<Host xsi:type="${h}">`).length, 2);
  }
  assert.match(xml, /<Permissions>ReadDocument<\/Permissions>/);
  // Every id that is used is also defined.
  for (const [, id] of xml.matchAll(/resid="(\w+)"/g)) assert.ok(xml.includes(`id="${id}"`), id);
});

test('pages ask not to be altered on the way', async () => {
  for (const path of ['/', '/panel.html']) {
    const r = await fetch(`http://${base}${path}`);
    if (r.status === 200) assert.match(r.headers.get('cache-control') ?? '', /\bno-transform\b/, path);
  }
  assert.equal((await fetch(`http://${base}/panel.html`)).status, 200);
});
