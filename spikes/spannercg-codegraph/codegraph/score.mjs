// Runs inside the container. argv: <codegraph binary> <corpus/fixtures dir>
// Scores CodeGraph against the ZEXP-9 labels: call edges and depth-1 callers queries.
// Symbols are matched by position, never by ID string (docs/design/graph-semantics.md).
// A call edge matches a label on source symbol, target symbol, file and line. Columns are not compared.
import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync, cpSync, rmSync, statSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
const [bin, fixtures] = process.argv.slice(2);
const total = { certainEdges: 0, certainFound: 0, toolEdges: 0, wrong: 0, local: 0 };
const queried = { certain: [0, 0], possible: [0, 0], extra: 0, partialExpected: 0, queries: 0 };

for (const name of readdirSync(fixtures, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name).sort()) {
  const labels = JSON.parse(readFileSync(`${fixtures}/${name}/labels.json`, 'utf8'));
  const dir = `/tmp/fx/${name}`;
  rmSync(dir, { recursive: true, force: true });
  cpSync(`${fixtures}/${name}/files`, dir, { recursive: true });
  const started = performance.now();
  execFileSync(bin, ['init', '.'], { cwd: dir, stdio: 'ignore' });
  const initMs = performance.now() - started;
  const bytes = readdirSync(`${dir}/.codegraph`).filter((f) => f.startsWith('codegraph.db'))
    .reduce((sum, f) => sum + statSync(`${dir}/.codegraph/${f}`).size, 0);

  const symbols = new Map(labels.symbols.map((s) => [s.id, s]));
  // Tool definition -> label ID: same file and name, label name line inside the tool's declaration span.
  const toLabel = (n) => {
    if (n.kind === 'file') return `${n.file}#`;
    const hits = labels.symbols.filter((s) => s.file === n.file && s.name === n.name && s.kind !== 'module'
      && s.line >= n.start && s.line <= n.end);
    hits.sort((a, b) => Math.abs(a.line - n.start) - Math.abs(b.line - n.start));
    return hits[0]?.id ?? `${n.file}#?${n.name}@${n.start}`;
  };
  const db = new DatabaseSync(`${dir}/.codegraph/codegraph.db`, { readOnly: true });
  const nodes = new Map(db.prepare('select id, kind, name, file_path file, start_line start, end_line end from nodes').all()
    .map((n) => [n.id, n]));
  const toolEdges = db.prepare("select source, target, line, provenance, metadata from edges where kind in ('calls', 'instantiates')").all()
    .map((e) => ({
      from: toLabel(nodes.get(e.source)), to: toLabel(nodes.get(e.target)), line: e.line,
      file: nodes.get(e.source).file, inferred: e.provenance === 'heuristic',
      confidence: e.metadata ? JSON.parse(e.metadata).confidence : undefined,
    }));
  const decorates = db.prepare("select source, line from edges where kind = 'decorates'").all()
    .map((e) => ({ file: nodes.get(e.source).file, line: e.line }));
  db.close();
  // `callers` and `impact` omit end lines, so take each result's span from the stored node with its ID.
  const byId = (id) => {
    const n = nodes.get(id);
    if (!n) throw new Error(`${name}: answer names a node that is not in the index: ${id}`);
    return toLabel(n);
  };

  const calls = labels.edges.filter((e) => e.kind === 'calls');
  const certain = calls.filter((e) => e.resolution === 'exact' || e.resolution === 'dispatch')
    .filter((e) => symbols.has(e.to));
  const at = (l, t) => t.file === l.site.file && t.line === l.site.line;
  const same = (l, t) => at(l, t) && l.from === t.from;
  const missed = certain.filter((l) => !toolEdges.some((t) => !t.inferred && same(l, t) && t.to === l.to));
  // A tool edge is wrong when no label with its source and site allows its target.
  const sited = toolEdges.filter((t) => !t.inferred);
  const unallowed = sited.filter((t) => !calls.some((l) => same(l, t) && (l.to === t.to || (l.candidates ?? []).includes(t.to))));
  // The labels do not track locals, so an edge to one cannot be judged by them.
  const local = unallowed.filter((t) => !symbols.has(t.to));
  const wrong = unallowed.filter((t) => symbols.has(t.to));
  const textAt = (t) => labels.text_matches.find((m) => m.site.file === t.file && m.site.line === t.line
    && m.site.text === symbols.get(t.to)?.name);

  console.log(`\n## ${name}`);
  console.log(`cold index, one run: ${initMs.toFixed(0)} ms; index size: ${bytes} bytes`);
  console.log(`certain call edges found: ${certain.length - missed.length}/${certain.length}`);
  for (const l of missed) console.log(`  missed ${l.id} ${l.site.file}:${l.site.line} -> ${l.to} (${l.resolution}, requires ${l.requires})${decorates.some((d) => at(l, d)) ? ' [stored as a decorates edge]' : ''}`);
  console.log(`non-heuristic tool call edges: ${sited.length}; to a labelled symbol with no label allowing it: ${wrong.length}; to a definition the labels do not track: ${local.length}`);
  for (const t of local) console.log(`  unlabelled target ${t.file}:${t.line} -> ${t.to}`);
  for (const t of wrong) console.log(`  wrong  ${t.file}:${t.line} -> ${t.to} confidence=${t.confidence}${textAt(t) ? ` label text match: ${textAt(t).reason}` : ''}`);
  const heuristic = toolEdges.filter((t) => t.inferred);
  if (heuristic.length) console.log(`heuristic call edges: ${heuristic.length}\n` + heuristic.map((t) => `  heuristic ${t.from} -> ${t.to}`).join('\n'));
  total.certainEdges += certain.length;
  total.certainFound += certain.length - missed.length;
  total.toolEdges += sited.length;
  total.wrong += wrong.length;
  total.local += local.length;

  console.log('depth-1 callers queries, as answered by `codegraph callers`:');
  for (const q of labels.queries.filter((q) => q.operation === 'callers' && q.depth === 1)) {
    const s = symbols.get(q.subject);
    let got = [], note = '';
    const out = execFileSync(bin, ['callers', s.name, '-f', s.file, '-j', '-p', '.'], { cwd: dir }).toString();
    if (out.includes('{')) {
      const j = JSON.parse(out.slice(out.indexOf('{')));
      // Keep the definition whose name line matches the subject (several may share a file).
      const def = j.definitions.find((d) => s.line >= d.definition.startLine && s.line <= s.extent[1] && d.definition.startLine >= s.extent[0]);
      if (def) got = def.callers.filter((c) => c.relationships.includes('calls'))
        .map((c) => byId(c.id));
      else note = ' [subject definition not returned]';
    } else note = ' [symbol not found]';
    const expected = new Map(q.expected.results.map((r) => [r.symbol, r.certainty]));
    const gotSet = new Set(got);
    const list = (xs) => (xs.length ? xs.join(', ') : '-');
    queried.queries += 1;
    if (q.expected.completeness === 'partial') queried.partialExpected += 1;
    for (const [k, c] of expected) { queried[c][1] += 1; if (gotSet.has(k)) queried[c][0] += 1; }
    queried.extra += [...gotSet].filter((k) => !expected.has(k)).length;
    console.log(`  ${q.id} (expected completeness: ${q.expected.completeness})${note}`);
    console.log(`    certain missed:  ${list([...expected].filter(([k, c]) => c === 'certain' && !gotSet.has(k)).map(([k]) => k))}`);
    console.log(`    possible missed: ${list([...expected].filter(([k, c]) => c === 'possible' && !gotSet.has(k)).map(([k]) => k))}`);
    console.log(`    not expected:    ${list([...gotSet].filter((k) => !expected.has(k)))}`);
    if (name === 'python-similar-names' && q.id === 'callers-current') {
      console.log(`    sample: codegraph callers ${s.name} -f ${s.file} -j -p .\n${out.trimEnd()}`);
    }
  }

  // `callers` has no depth option. `impact --depth` is the command that does.
  for (const q of labels.queries.filter((q) => q.operation === 'callers' && q.depth > 1)) {
    const s = symbols.get(q.subject);
    const out = execFileSync(bin, ['impact', s.name, '-f', s.file, '-d', String(q.depth), '-j', '-p', '.'], { cwd: dir }).toString();
    const j = JSON.parse(out.slice(out.indexOf('{')));
    const got = new Set(j.definitions.flatMap((d) => d.affected.map((n) => byId(n.id))));
    const expected = q.expected.results.map((r) => r.symbol);
    const list = (xs) => (xs.length ? xs.join(', ') : '-');
    console.log(`  ${q.id} depth ${q.depth}, as answered by \`codegraph impact\`:`);
    console.log(`    expected returned: ${expected.filter((k) => got.has(k)).length}/${expected.length}; missed: ${list(expected.filter((k) => !got.has(k)))}`);
    console.log(`    also returned:     ${list([...got].filter((k) => !expected.includes(k)).sort())}`);
    console.log(`    per-result depth in the answer: ${j.affected.some((n) => 'depth' in n) ? 'yes' : 'no'}`);
  }
}
console.log(`\n## total\ncertain call edges found: ${total.certainFound}/${total.certainEdges}`);
console.log(`non-heuristic tool call edges to a labelled symbol with no label allowing it: ${total.wrong}/${total.toolEdges} (${total.local} more point at untracked locals)`);
console.log(`depth-1 callers queries: ${queried.queries}; certain callers returned ${queried.certain[0]}/${queried.certain[1]}; possible callers returned ${queried.possible[0]}/${queried.possible[1]}; callers not expected ${queried.extra}; queries expected to say partial: ${queried.partialExpected} (the answer has no completeness field)`);
