// Runs inside the container. argv: <codegraph binary> <indexed project copy>
import { spawn, execFileSync } from 'node:child_process';
import { statSync, readdirSync } from 'node:fs';
const [bin, dir] = process.argv.slice(2);
const run = (args, check) => {
  const t = process.hrtime.bigint();
  const out = execFileSync(bin, args, { cwd: dir, stdio: ['ignore', 'pipe', 'ignore'], maxBuffer: 1 << 26 }).toString();
  const ms = Number(process.hrtime.bigint() - t) / 1e6;
  check?.(out);
  return ms;
};
// A fast wrong answer must not count as a fast query. CodeGraph exits 0 on "not found".
// Naming the symbol is not enough: a "Not in the index" reply does that too. Require its numbered source line.
const hasEvidence = (what, text) => {
  if (text.includes('Not in the index') || !/^\d+\s+fn search_parallel\(/m.test(text)) {
    throw new Error(`${what}: reply lacks the source of search_parallel:\n${text.slice(0, 400)}`);
  }
};
const hasCallers = (out) => {
  const j = JSON.parse(out.slice(out.indexOf('{')));
  if (!j.definitions.some((d) => d.total > 0)) throw new Error(`CLI callers: no caller of search_parallel:\n${out.slice(0, 400)}`);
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
stats('CLI callers, new process each time', times(30, () => run(['callers', 'search_parallel', '-j', '-p', '.'], hasCallers)));
stats('CLI explore, new process each time', times(30, () => run(['explore', 'how does search_parallel walk files', '-p', '.'],
  (out) => hasEvidence('CLI explore', out))));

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
let finished = false;
server.on('exit', (code) => { if (!finished) { console.log(`MCP server exited early, code ${code}`); process.exit(1); } });
// Rejects on a JSON-RPC error. Tool errors are checked by the caller.
const request = (method, params) => new Promise((ok, fail) => {
  const id = ++next;
  const timer = setTimeout(() => fail(new Error(`${method}: no reply in 30 s`)), 30000);
  pending.set(id, (m) => {
    clearTimeout(timer);
    if (m.error || !m.result) fail(new Error(`${method}: ${JSON.stringify(m.error ?? m)}`));
    else ok(m.result);
  });
  send({ id, method, params });
});
await request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'measure', version: '0' } });
send({ method: 'notifications/initialized' });
let checked = 0;
const call = async () => {
  const t = process.hrtime.bigint();
  const reply = await request('tools/call', { name: 'codegraph_explore', arguments: { query: 'how does search_parallel walk files' } });
  const ms = Number(process.hrtime.bigint() - t) / 1e6;
  if (reply.isError) throw new Error(`MCP tool error: ${JSON.stringify(reply.content)}`);
  hasEvidence('MCP explore', (reply.content ?? []).map((c) => c.text ?? '').join('\n'));
  checked += 1;
  return ms;
};
for (let i = 0; i < 3; i++) await call();
const warm = [];
for (let i = 0; i < 50; i++) warm.push(await call());
stats('MCP explore on a warm server, after 3 warm-up calls', warm);
console.log(`MCP replies checked (no RPC or tool error, includes the source line of search_parallel): ${checked} of ${3 + warm.length}`);
finished = true;
const stopped = new Promise((ok) => server.on('exit', ok));
server.stdin.end();
server.kill();
await stopped;
await new Promise((ok) => setTimeout(ok, 2000));

