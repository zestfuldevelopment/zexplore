// Minimal stdio MCP client. argv: <codegraph binary> <project dir> <JSON steps>
// A step is {"call": {arguments}}, {"write": [file, text]}, {"sleep": ms} or {"list": true}.
import { spawn } from 'node:child_process';
import { appendFileSync } from 'node:fs';
const [bin, cwd, stepsJson] = process.argv.slice(2);
const child = spawn(bin, ['serve', '--mcp'], { cwd, stdio: ['pipe', 'pipe', 'pipe'] });
let errors = '';
child.stderr.on('data', (d) => { errors += d; });
let done = false;
child.on('exit', (code) => {
  if (done) return;
  console.log(`SERVER EXITED EARLY code=${code}\n${errors}`);
  process.exit(1);
});
const pending = new Map();
let buf = '', next = 0;
child.stdout.on('data', (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf('\n')) >= 0) {
    const msg = JSON.parse(buf.slice(0, i));
    buf = buf.slice(i + 1);
    pending.get(msg.id)?.(msg);
  }
});
const send = (m) => child.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
const request = (method, params) => new Promise((resolve) => {
  const id = ++next;
  pending.set(id, resolve);
  send({ id, method, params });
});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
await request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'probe', version: '0' } });
send({ method: 'notifications/initialized' });
for (const step of JSON.parse(stepsJson)) {
  if (step.sleep) await sleep(step.sleep);
  if (step.write) appendFileSync(step.write[0], step.write[1]);
  if (step.list) {
    const r = await request('tools/list', {});
    console.log(r.result.tools.map((t) => `${t.name}(${Object.keys(t.inputSchema.properties).join(', ')})`).join('\n'));
  }
  if (step.call) {
    const r = await request('tools/call', { name: 'codegraph_explore', arguments: step.call });
    console.log(r.result?.content?.map((c) => c.text).join('\n') ?? JSON.stringify(r.error));
  }
}
done = true;
child.kill();
process.exit(0);
