// Runs inside the container. argv: <codegraph binary> <indexed project copy>
import { spawn, execFileSync } from 'node:child_process';
import { statSync, readdirSync } from 'node:fs';
const [bin, dir] = process.argv.slice(2);
const run = (args) => {
  const t = process.hrtime.bigint();
  execFileSync(bin, args, { cwd: dir, stdio: 'ignore' });
  return Number(process.hrtime.bigint() - t) / 1e6;
};
const stats = (name, xs) => {
  const s = [...xs].sort((a, b) => a - b);
  const median = s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
  const p95 = s[Math.min(s.length - 1, Math.ceil(0.95 * s.length) - 1)];
  console.log(`${name}: n=${s.length} min=${s[0].toFixed(1)}ms median=${median.toFixed(1)}ms p95=${p95.toFixed(1)}ms max=${s.at(-1).toFixed(1)}ms`);
};
const times = (n, f) => Array.from({ length: n }, f);

stats('cold index (codegraph init on a tree with no .codegraph)', times(5, () => {
  execFileSync('rm', ['-rf', `${dir}/.codegraph`]);
  return run(['init', '.']);
}));
const size = readdirSync(`${dir}/.codegraph`).filter((f) => f.startsWith('codegraph.db'))
  .reduce((n, f) => n + statSync(`${dir}/.codegraph/${f}`).size, 0);
console.log(`index size (codegraph.db and sidecars): ${size} bytes`);
stats('sync with no changes', times(10, () => run(['sync', '-q', '.'])));
stats('CLI callers, new process each time', times(30, () => run(['callers', 'search_parallel', '-j', '-p', '.'])));
stats('CLI explore, new process each time', times(30, () => run(['explore', 'how does search_parallel walk files', '-p', '.'])));

// Warm MCP server.
const server = spawn(bin, ['serve', '--mcp'], { cwd: dir, stdio: ['pipe', 'pipe', 'ignore'], env: { ...process.env, CODEGRAPH_NO_DAEMON: '1' } });
let buf = '', next = 0;
const pending = new Map();
server.stdout.on('data', (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf('\n')) >= 0) {
    const m = JSON.parse(buf.slice(0, i));
    buf = buf.slice(i + 1);
    pending.get(m.id)?.(m);
  }
});
const send = (m) => server.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
const request = (method, params) => new Promise((ok) => { const id = ++next; pending.set(id, ok); send({ id, method, params }); });
await request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'measure', version: '0' } });
send({ method: 'notifications/initialized' });
const call = async () => {
  const t = process.hrtime.bigint();
  await request('tools/call', { name: 'codegraph_explore', arguments: { query: 'how does search_parallel walk files' } });
  return Number(process.hrtime.bigint() - t) / 1e6;
};
for (let i = 0; i < 3; i++) await call();
const warm = [];
for (let i = 0; i < 50; i++) warm.push(await call());
stats('MCP explore on a warm server, after 3 warm-up calls', warm);
const stopped = new Promise((ok) => server.on('exit', ok));
server.stdin.end();
server.kill();
await stopped;
await new Promise((ok) => setTimeout(ok, 2000));

