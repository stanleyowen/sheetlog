import { randomBytes } from 'node:crypto';
import { readdirSync, readFileSync, realpathSync } from 'node:fs';
import http from 'node:http';
import { isIPv6 } from 'node:net';
import { extname, join, relative, sep } from 'node:path';
import type { Duplex } from 'node:stream';
import { WebSocketServer, type WebSocket } from 'ws';
import type { Config } from './config.ts';
import { manifest } from './manifest.ts';
import { CLOSE, Rooms, type Peer } from './rooms.ts';
import { TokenBucket } from './tokenBucket.ts';

/** Senders split anything longer into pieces of 128 KB plus a little overhead. */
const MAX_FRAME = 132 * 1024;
/** A message may come in a few pieces, but each unfinished piece is held in memory. */
const MAX_PIECES = 64;
/** Someone who stops reading is dropped, so they can't fill the server's memory. Every message
 * waiting to be sent also costs some memory of its own, so tiny ones are counted too. */
const MAX_WAITING = 24 * 1024 * 1024;
const MAX_WAITING_TOTAL = 64 * 1024 * 1024;
const MAX_WAITING_MESSAGES = 4096;
const OVERHEAD = 256;
const JOIN_TIMEOUT = 10_000;
const HEARTBEAT = 30_000;
/** Shared by everything from one address. A large comparison is a few megabytes. */
const BYTES_AT_ONCE = 48 * 1024 * 1024;
const BYTES_PER_SECOND = 1024 * 1024;
const FRAMES_AT_ONCE = 1500;
const FRAMES_PER_SECOND = 50;

const TYPES: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8',
  '.png': 'image/png', '.webp': 'image/webp', '.woff2': 'font/woff2', '.mp4': 'video/mp4', '.svg': 'image/svg+xml', '.xml': 'application/xml; charset=utf-8',
};

/** Pages must arrive as they were sent. Otherwise Cloudflare adds its analytics and bot scripts to
 * them, on a website that promises no tracking and in a panel that shows people's files. */
const PAGE_CACHE = 'no-cache, no-transform';

/** Everything that can be served, read once at the start, so requests never touch the disk. */
function loadFiles(config: Config): Map<string, { body: Buffer; type: string; cache: string }> {
  const files = new Map<string, { body: Buffer; type: string; cache: string }>();
  const root = realpathSync(config.publicDir);
  for (const e of readdirSync(root, { recursive: true, withFileTypes: true })) {
    const type = TYPES[extname(e.name)];
    if (!e.isFile() || !type) continue;
    const full = join(e.parentPath, e.name);
    const parts = relative(root, full).split(sep);
    // Hidden files, and anything reached through a link to another folder, are never served.
    if (parts.some((p) => p.startsWith('.')) || !realpathSync(full).startsWith(root + sep)) continue;
    const path = `/${parts.join('/')}`;
    files.set(path, { body: readFileSync(full), type, cache: path.startsWith('/assets/') ? 'public, max-age=31536000, immutable' : type === TYPES['.html'] ? PAGE_CACHE : 'no-cache' });
  }
  // The website is served at the bare address only.
  const site = files.get('/site/index.html');
  if (site) { files.set('/', site); files.delete('/site/index.html'); }
  files.set('/manifest.xml', { body: Buffer.from(manifest(config.publicUrl)), type: TYPES['.xml']!, cache: 'no-cache' });
  return files;
}

function headers(config: Config): Record<string, string> {
  const socket = config.publicUrl.replace(/^http/, 'ws');
  return {
    'Content-Security-Policy': [
      "default-src 'none'", "script-src 'self' https://appsforoffice.microsoft.com", "style-src 'self'", "img-src 'self' data:",
      `connect-src 'self' ${socket}`, "base-uri 'none'", "form-action 'none'",
      // Office on the web shows add-ins inside a frame. The desktop versions don't.
      'frame-ancestors https://*.officeapps.live.com https://*.office.com https://*.cloud.microsoft',
    ].join('; '),
    'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
    'Referrer-Policy': 'no-referrer',
    'Strict-Transport-Security': 'max-age=31536000',
    'X-Content-Type-Options': 'nosniff',
  };
}

/** The website only shows text and pictures, so its page may not run or contact anything. */
const SITE_POLICY = {
  'Content-Security-Policy': "default-src 'none'; style-src 'self'; img-src 'self' data:; font-src 'self'; media-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  'Cross-Origin-Opener-Policy': 'same-origin',
};

export function createRelay(config: Config) {
  const rooms = new Rooms();
  const files = loadFiles(config);
  const common = headers(config);
  const site = { ...common, ...SITE_POLICY };
  const perAddress = new Map<string, { open: number; bytes: TokenBucket }>();
  /** Each connection's answer to the last ping, which must echo a random value. */
  const alive = new Map<WebSocket, { ok: boolean; token: Buffer | null }>();
  let waitingTotal = 0;
  const wss = new WebSocketServer({ noServer: true, maxPayload: MAX_FRAME, maxFragments: MAX_PIECES, perMessageDeflate: false });

  const server = http.createServer((req, res) => {
    const path = (req.url ?? '/').split('?')[0]!;
    const reply = (status: number, type: string, body: Buffer | string, cache = 'no-store') => {
      res.writeHead(status, { ...(path === '/' ? site : common), 'Content-Type': type, 'Content-Length': Buffer.byteLength(body), 'Cache-Control': cache });
      res.end(req.method === 'HEAD' ? undefined : body);
    };
    if (req.method !== 'GET' && req.method !== 'HEAD') return reply(405, TYPES['.html']!, 'Not allowed');
    if (path === '/healthz') return reply(200, 'text/plain', 'ok');
    const file = files.get(path);
    if (!file) return reply(404, 'text/plain', 'Not found');
    if (file.type !== TYPES['.mp4']) return reply(200, file.type, file.body, file.cache);
    // Safari only plays a video that can be asked for in parts.
    res.setHeader('Accept-Ranges', 'bytes');
    const part = parsePart(req.headers.range, file.body.length);
    if (part === 'outside') { res.setHeader('Content-Range', `bytes */${file.body.length}`); return reply(416, 'text/plain', 'No such part'); }
    if (!part) return reply(200, file.type, file.body, file.cache);
    res.setHeader('Content-Range', `bytes ${part[0]}-${part[1]}/${file.body.length}`);
    return reply(206, file.type, file.body.subarray(part[0], part[1] + 1), file.cache);
  });
  server.headersTimeout = 10_000;
  server.requestTimeout = 15_000;
  server.maxHeadersCount = 60;

  server.on('upgrade', (req, socket, head) => {
    socket.on('error', () => socket.destroy());
    if ((req.url ?? '').split('?')[0] !== '/ws') return refuse(socket, 404, 'Not Found');
    // Browsers always send Origin, so other websites are turned away. The desktop app sends none.
    const { origin } = req.headers;
    if (origin !== undefined && origin !== config.publicUrl) return refuse(socket, 403, 'Forbidden');
    const keys = limitKeys(clientIp(req, config));
    const limits = [config.maxConnectionsPerIp, config.maxConnectionsPerNetwork];
    const uses = keys.map((k) => perAddress.get(k) ?? { open: 0, bytes: new TokenBucket(BYTES_AT_ONCE, BYTES_PER_SECOND) });
    if (alive.size >= config.maxConnections) return refuse(socket, 503, 'Service Unavailable');
    if (uses.some((u, i) => u.open >= limits[i]!)) return refuse(socket, 429, 'Too Many Requests');
    wss.handleUpgrade(req, socket, head, (ws) => {
      keys.forEach((k, i) => { perAddress.set(k, uses[i]!); uses[i]!.open++; });
      ws.once('close', () => keys.forEach((k, i) => { if (--uses[i]!.open === 0) perAddress.delete(k); }));
      connected(ws, uses[0]!.bytes, origin === undefined);
    });
  });

  function connected(ws: WebSocket, bytes: TokenBucket, mayBeDesktop: boolean): void {
    const health = { ok: true, token: null as Buffer | null };
    alive.set(ws, health);
    const frames = new TokenBucket(FRAMES_AT_ONCE, FRAMES_PER_SECOND);
    let member: ReturnType<Rooms['join']> = null;
    let [messages, waiting, gone] = [0, 0, false];
    const send = (data: Buffer | string) => {
      if (ws.readyState !== ws.OPEN) return;
      const cost = Buffer.byteLength(data) + OVERHEAD;
      // When everyone together is over the limit, only those who are behind are dropped.
      if (messages >= MAX_WAITING_MESSAGES || waiting + cost > MAX_WAITING || (waiting > MAX_FRAME && waitingTotal + cost > MAX_WAITING_TOTAL)) {
        return ws.terminate();
      }
      [messages, waiting, waitingTotal] = [messages + 1, waiting + cost, waitingTotal + cost];
      ws.send(data, () => { if (!gone) [messages, waiting, waitingTotal] = [messages - 1, waiting - cost, waitingTotal - cost]; });
    };
    const peer: Peer = { sendText: (m) => send(JSON.stringify(m)), sendBinary: send, close: (code) => ws.close(code) };
    const timer = setTimeout(() => ws.close(CLOSE.joinTimeout), JOIN_TIMEOUT);
    // A pong only counts if it answers the latest ping, so unasked-for pongs can't keep a dead connection open.
    ws.on('pong', (data: Buffer) => { if (health.token?.equals(data)) health.ok = true; });
    ws.on('error', () => ws.terminate());
    ws.on('message', (data: Buffer, binary) => {
      if (!frames.take(1) || !bytes.take(data.length)) return ws.close(CLOSE.tooBusy);
      if (member) return binary ? member.receive(data) : ws.close(CLOSE.badRequest);
      const hello = binary ? null : parseJoin(data);
      if (!hello || (hello.role === 'desktop') !== mayBeDesktop) return ws.close(CLOSE.badRequest);
      clearTimeout(timer);
      member = rooms.join(hello.room, hello.role, peer);
      if (!member) ws.close(CLOSE.roomFull);
    });
    ws.once('close', () => {
      clearTimeout(timer);
      alive.delete(ws);
      member?.leave();
      gone = true;
      waitingTotal -= waiting;
    });
  }

  const heartbeat = setInterval(() => {
    for (const [ws, health] of alive) {
      if (!health.ok) { ws.terminate(); continue; }
      health.ok = false;
      health.token = randomBytes(8);
      ws.ping(health.token);
    }
  }, HEARTBEAT);
  heartbeat.unref();

  async function close(): Promise<void> {
    clearInterval(heartbeat);
    for (const ws of alive.keys()) ws.close(CLOSE.goingAway);
    setTimeout(() => { for (const ws of alive.keys()) ws.terminate(); server.closeAllConnections(); }, 2000).unref();
    await new Promise<void>((done) => server.close(() => done()));
  }
  return { server, rooms, close };
}

function parseJoin(data: Buffer): { room: string; role: 'desktop' | 'panel' } | null {
  if (data.length > 200) return null;
  try {
    const v = JSON.parse(data.toString()) as { t?: unknown; room?: unknown; role?: unknown } | null;
    if (v?.t !== 'join' || typeof v.room !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(v.room)) return null;
    return v.role === 'desktop' || v.role === 'panel' ? { room: v.room, role: v.role } : null;
  } catch {
    return null;
  }
}

/** The first and last byte asked for. Anything unusual, such as several parts, gets the whole file, as the standard allows. */
export function parsePart(range: string | undefined, size: number): [number, number] | 'outside' | null {
  const m = /^bytes=(\d{0,15})-(\d{0,15})$/.exec(range ?? '');
  if (!m || (!m[1] && !m[2])) return null;
  const [first, last] = m[1] ? [Number(m[1]), m[2] ? Math.min(Number(m[2]), size - 1) : size - 1] : [Math.max(0, size - Number(m[2])), size - 1];
  if (m[1] && m[2] && Number(m[2]) < first) return null;
  return first >= size ? 'outside' : [first, last];
}

function refuse(socket: Duplex, status: number, text: string): void {
  socket.end(`HTTP/1.1 ${status} ${text}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n`);
}

function clientIp(req: http.IncomingMessage, config: Config): string {
  const given = config.clientIpHeader ? req.headers[config.clientIpHeader] : undefined;
  return typeof given === 'string' && given.length <= 64 ? given.trim() : req.socket.remoteAddress ?? 'unknown';
}

/** What a connection counts against. One person can use a whole IPv6 /64, and often a /48. */
export function limitKeys(address: string): string[] {
  const a = address.toLowerCase().replace(/^::ffff:(?=[\d.]+$)/, '').split('%')[0]!;
  if (!isIPv6(a)) return [a];
  const [head = '', tail] = a.split('::');
  const h = head ? head.split(':') : [], t = tail ? tail.split(':') : [];
  const missing = tail === undefined ? 0 : Math.max(0, 8 - h.length - t.length);
  const groups = [...h, ...Array<string>(missing).fill('0'), ...t].slice(0, 4).map((g) => parseInt(g, 16).toString(16));
  return [groups.join(':'), `${groups.slice(0, 3).join(':')}::/48`];
}
