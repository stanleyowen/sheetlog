import { loadConfig } from './config.ts';
import { createRelay } from './server.ts';

const config = loadConfig();
const relay = createRelay(config);
// No request, address or room logging: the server keeps no record of who used it.
relay.server.listen(config.port, config.host, () => console.log(`sheetlog relay on ${config.host}:${config.port} for ${config.publicUrl}`));

let stopping = false;
for (const signal of ['SIGTERM', 'SIGINT'] as const) {
  process.on(signal, () => {
    if (stopping) return;
    stopping = true;
    void relay.close().then(() => process.exit(0));
  });
}
