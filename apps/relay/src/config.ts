export interface Config {
  host: string;
  port: number;
  /** Where people reach this server, e.g. https://sheetlog.example.com. No trailing slash. */
  publicUrl: string;
  /** Folder with the built panel. */
  publicDir: string;
  /** Header with the real client address. Only set it behind a proxy that always overwrites it. */
  clientIpHeader: string | null;
  maxConnections: number;
  maxConnectionsPerIp: number;
  /** For IPv6, also per /48, which one person may well have. */
  maxConnectionsPerNetwork: number;
}

function int(env: NodeJS.ProcessEnv, name: string, fallback: number): number {
  const n = Number(env[name] || fallback);
  if (!Number.isInteger(n) || n <= 0) throw new Error(`${name} must be a positive whole number`);
  return n;
}

export function loadConfig(env: NodeJS.ProcessEnv = process.env): Config {
  const url = new URL(env.PUBLIC_URL || 'http://localhost:8788');
  const local = url.hostname === 'localhost' || url.hostname === '127.0.0.1';
  if (url.protocol !== 'https:' && !local) throw new Error('PUBLIC_URL must start with https:// (Office requires it)');
  if (env.NODE_ENV === 'production' && !env.PUBLIC_URL) throw new Error('PUBLIC_URL is required, e.g. https://sheetlog.example.com');
  if (url.pathname !== '/' || url.search || url.hash) throw new Error('PUBLIC_URL must not contain a path');
  return {
    host: env.HOST || '127.0.0.1',
    port: int(env, 'PORT', 8788),
    publicUrl: url.origin,
    publicDir: env.PUBLIC_DIR || new URL('../public', import.meta.url).pathname,
    clientIpHeader: env.CLIENT_IP_HEADER?.trim().toLowerCase() || null,
    // Each connection may hold up to a few hundred KB, which must fit in the container's memory.
    maxConnections: int(env, 'MAX_CONNECTIONS', 300),
    maxConnectionsPerIp: int(env, 'MAX_CONNECTIONS_PER_IP', 20),
    maxConnectionsPerNetwork: int(env, 'MAX_CONNECTIONS_PER_NETWORK', 40),
  };
}
