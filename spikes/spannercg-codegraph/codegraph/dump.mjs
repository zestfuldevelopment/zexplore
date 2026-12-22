// Normalised dump of a CodeGraph index: no row ids, no timestamps.
import { DatabaseSync } from 'node:sqlite';
const db = new DatabaseSync(process.argv[2], { readOnly: true });
const out = (title, sql, fmt) => {
  console.log(`## ${title}`);
  console.log(db.prepare(sql).all().map(fmt).sort().join('\n'));
};
out('files', 'select path, language, node_count, errors from files',
  (r) => `${r.path} ${r.language} nodes=${r.node_count} errors=${r.errors ?? '-'}`);
out('nodes', 'select kind, qualified_name q, file_path f, start_line s, end_line e from nodes',
  (r) => `${r.f}:${r.s}-${r.e} ${r.kind} ${r.q}`);
out('edges', `select a.qualified_name aq, a.file_path af, b.qualified_name bq, b.file_path bf,
  e.kind k, e.line l, e.provenance p, e.metadata m from edges e
  join nodes a on a.id = e.source join nodes b on b.id = e.target`,
  (r) => {
    const m = r.m ? JSON.parse(r.m) : {};
    return `${r.af}:${r.l ?? '-'} ${r.aq} -${r.k}-> ${r.bf} ${r.bq} provenance=${r.p ?? '-'} by=${m.resolvedBy ?? '-'} confidence=${m.confidence ?? '-'}`;
  });
out('unresolved_refs', 'select file_path f, line l, reference_name n, reference_kind k, status s from unresolved_refs',
  (r) => `${r.f}:${r.l} ${r.n} ${r.k} ${r.s}`);
