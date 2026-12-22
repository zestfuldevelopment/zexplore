// Runs inside the container. argv: <codegraph binary> <throwaway project copy>
// What happens to a complete index while `codegraph index` rebuilds it.
import { spawn, execFileSync } from 'node:child_process';
import { DatabaseSync } from 'node:sqlite';
const [bin, dir] = process.argv.slice(2);
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const tally = (m, k) => m.set(k, (m.get(k) ?? 0) + 1);
const show = (m) => { for (const [k, v] of m) console.log(`  ${k} (x${v})`); };
const exec = (args) => new Promise((ok) => {
  const c = spawn(bin, args, { cwd: dir });
  let out = '', err = '';
  c.stdout.on('data', (d) => { out += d; });
  c.stderr.on('data', (d) => { err += d; });
  c.on('close', (code) => ok({ code, out, err }));
});
const fresh = () => {
  execFileSync('rm', ['-rf', `${dir}/.codegraph`]);
  execFileSync(bin, ['init', '.'], { cwd: dir, stdio: 'ignore' });
};
const state = async () => {
  const r = await exec(['status', '--json', '.']);
  const j = JSON.parse(r.out);
  return j.initialized ? `nodes=${j.nodeCount} edges=${j.edgeCount} status.index.state=${j.index?.state}` : 'initialized=false';
};
const summarise = (r) => {
  const where = (text) => (text.includes('index rebuild') ? 'yes' : 'no');
  const warning = `warning-on-stdout=${where(r.out)} warning-on-stderr=${where(r.err)}`;
  const open = r.out.indexOf('{');
  if (open >= 0) {
    const j = JSON.parse(r.out.slice(open));
    const extra = Object.keys(j).filter((k) => /rebuild|partial|stale|complete|changed/i.test(k));
    return `exit=${r.code} json total=${j.total} truncated=${j.truncated} completeness-fields=[${extra}] ${warning}`;
  }
  return `exit=${r.code} text "${(r.out + r.err).trim().split('\n').at(-1).slice(0, 90)}" ${warning}`;
};
const query = ['callers', 'search_parallel', '-j', '-p', '.'];

fresh();
console.log(`complete index: ${await state()}`);
console.log(`query on the complete index: ${summarise(await exec(query))}`);

const trial = async (name, rounds, during) => {
  const results = new Map(), answers = new Map();
  for (let i = 0; i < rounds; i++) {
    fresh();
    const rebuild = spawn(bin, ['index', '-q', '.'], { cwd: dir, stdio: ['ignore', 'pipe', 'pipe'] });
    let live = true, output = '';
    rebuild.stdout.on('data', (d) => { output += d; });
    rebuild.stderr.on('data', (d) => { output += d; });
    const closed = new Promise((ok) => rebuild.on('close', () => { live = false; ok(); }));
    await during(() => live, answers);
    await closed;
    tally(results, `rebuild exit=${rebuild.exitCode}${output.trim() ? ` "${output.trim().slice(0, 120)}"` : ''}; afterwards ${await state()}`);
  }
  console.log(`\n${name}, ${rounds} rounds`);
  show(results);
  if (answers.size) { console.log(' answers during the rebuilds'); show(answers); }
};

await trial('rebuild with no other process', 10, async () => {});
await trial('rebuild while `codegraph callers` runs repeatedly', 10, async (live, answers) => {
  while (live()) tally(answers, summarise(await exec(query)));
});
await trial('rebuild while a read-only SQLite connection polls every 2 ms (harsher than normal use)', 5, async (live, answers) => {
  while (live()) {
    try {
      const db = new DatabaseSync(`${dir}/.codegraph/codegraph.db`, { readOnly: true });
      const r = db.prepare('select (select count(*) from nodes) n, (select count(*) from edges) e').get();
      db.close();
      tally(answers, `nodes=${r.n} edges=${r.e}`);
    } catch (e) {
      tally(answers, `error: ${e.message}`);
    }
    await sleep(2);
  }
});

console.log('\nSIGKILL of a rebuild after a fixed delay, no other process');
for (const delay of [100, 200, 400, 600, 800, 1000]) {
  fresh();
  const victim = spawn(bin, ['index', '-q', '.'], { cwd: dir, stdio: 'ignore', detached: true });
  let live = true;
  const closed = new Promise((ok) => victim.on('close', () => { live = false; ok(); }));
  await sleep(delay);
  const killed = live;
  if (live) process.kill(-victim.pid, 'SIGKILL');
  await closed;
  const q = await exec(query);
  console.log(`  ${delay}ms ${killed ? 'killed' : 'already finished'}: ${await state()}; query ${summarise(q)}`);
  const strict = await exec(['status', '--strict', '.']);
  const sync = await exec(['sync', '-q', '.']);
  console.log(`     status --strict exit=${strict.code}; then sync exit=${sync.code}: ${await state()}; query ${summarise(await exec(query))}`);
}
