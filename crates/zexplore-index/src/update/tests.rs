use super::*;
use crate::store::{First, Problem, Reader};
use crate::worktree::Scope;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use zexplore_syntax::lang::Grammar;
use zexplore_syntax::written::{at_spots, written};

#[path = "../../build.rs"]
#[allow(dead_code)]
mod build_script;

/// Without a limit.
const ANY: Allowed = Allowed {
    files: None,
    check_until: None,
    require_git_facts: false,
};
fn up_to(files: usize) -> Allowed {
    let files = Some(files);
    Allowed { files, ..ANY }
}

/// A directory of files and room for indexes, removed again at the end.
struct Dir(PathBuf);
impl Dir {
    fn new(files: &[(&str, &str)]) -> Dir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let (process, n) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = Dir(crate::scratch::dir().join(format!("zx-update-{process}-{n}")));
        fs::create_dir_all(dir.0.join("files")).unwrap();
        for (path, text) in files {
            dir.write(path, text);
        }
        dir
    }
    fn write(&self, path: &str, text: &str) {
        let path = self.0.join("files").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn remove(&self, path: &str) {
        fs::remove_file(self.0.join("files").join(path)).unwrap();
    }
    fn updater(&self, grant: Scope) -> Updater {
        Updater {
            worktree: Worktree {
                root: self.0.join("files"),
                grant,
                outer_ignore_rules: String::new(),
            },
            index: self.0.join("index"),
        }
    }
    fn whole(&self) -> Updater {
        self.updater(Scope::whole())
    }
    /// The rows of a new index over the same files.
    fn clean(&self, grant: Scope) -> Vec<String> {
        let mut updater = self.updater(grant);
        updater.index = self.0.join("clean");
        updater.update(ANY).unwrap();
        let rows = rows(&updater.index);
        fs::remove_dir_all(&updater.index).unwrap();
        rows
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn databases(index: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(index).unwrap().map(|e| e.unwrap().path());
    files
        .filter(|p| p.extension().is_some_and(|e| e == "db"))
        .collect()
}

fn tables(db: &rusqlite::Connection) -> Vec<String> {
    let sql = "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'";
    let mut find = db.prepare(sql).unwrap();
    let names = find.query_map([], |r| r.get(0)).unwrap();
    names.collect::<Result<_, _>>().unwrap()
}

/// Everything that the one index here says, without row numbers, the generation's number and what
/// only the change check uses.
fn rows(index: &Path) -> Vec<String> {
    let [path] = &databases(index)[..] else {
        panic!("not one index");
    };
    let db = rusqlite::Connection::open(path).unwrap();
    let definition = |id: &str| {
        format!(
            "(SELECT f.path || '#' || d.qualified_name FROM definition d JOIN file f
              ON f.id = d.file WHERE d.id = {id})"
        )
    };
    let (own, from, target) = (
        definition("definition.id"),
        definition("from_definition"),
        definition("target"),
    );
    let mut queries = vec![
        "SELECT 'snapshot', snapshot FROM generation".to_owned(),
        "SELECT 'file', path, entry, content, state, parse_errors, depth_cutoffs,
             possible_macro_calls, problem, writes_constructor, open_sites, edges_digest, hex(facts) FROM file"
            .into(),
        format!(
            "SELECT 'definition', {own}, name, kind, line, column, first, last, declarations
             FROM definition"
        ),
        format!(
            "SELECT 'edge', path, line, column, kind, n, name, alias, {from}, outcome, complete,
                 open, class, whole, {target} FROM edge JOIN file ON file.id = edge.file"
        ),
        format!(
            "SELECT 'candidate', path, line, column, kind, n, {target}
             FROM candidate JOIN file ON file.id = candidate.file"
        ),
    ];
    // The others have rows of a file, and no number but the file's own, which is left out below. A
    // new table is one of them, so that none is forgotten here.
    let named = ["generation", "file", "definition", "edge", "candidate"];
    let others = tables(&db).into_iter();
    queries.extend(
        others
            .filter(|t| !named.contains(&t.as_str()))
            .map(|t| format!("SELECT '{t}', f.path, t.* FROM {t} t JOIN file f ON f.id = t.file")),
    );
    // So that no column of the five is forgotten either.
    let unread: Vec<String> = named
        .iter()
        .zip(&queries)
        .flat_map(|(table, sql)| unread_columns(&db, table, sql))
        .collect();
    assert_eq!(unread, NOT_COMPARED);
    let mut all = Vec::new();
    for sql in &queries {
        let mut find = db.prepare(sql).unwrap();
        let columns = find.column_names().enumerate();
        let columns = columns.filter(|(_, name)| *name != "file").map(|(n, _)| n);
        let columns: Vec<usize> = columns.collect();
        let row = |r: &rusqlite::Row| {
            let values = columns
                .iter()
                .map(|n| r.get::<_, rusqlite::types::Value>(*n));
            values.collect::<Result<Vec<_>, _>>()
        };
        for row in find.query_map([], row).unwrap() {
            all.push(format!("{:?}", row.unwrap()));
        }
    }
    all.sort();
    all
}

/// The columns that [`rows`] leaves out: numbers of rows and of the generation, and what only the
/// change check uses.
const NOT_COMPARED: &[&str] = &[
    "generation.only_row",
    "generation.number",
    "generation.check_context",
    "file.id",
    "file.check_record",
];

/// The columns of the table that the query doesn't name.
fn unread_columns(db: &rusqlite::Connection, table: &str, sql: &str) -> Vec<String> {
    let find = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let words: BTreeSet<&str> = sql.split(|c| !is_word(c)).collect();
    let columns = find.column_names();
    let unread = columns.filter(|column| !words.contains(column));
    unread.map(|column| format!("{table}.{column}")).collect()
}

fn assert_same(found: &[String], expected: &[String], what: &str) {
    let extra: Vec<_> = found.iter().filter(|r| !expected.contains(r)).collect();
    let missing: Vec<_> = expected.iter().filter(|r| !found.contains(r)).collect();
    assert!(
        found == expected,
        "{what}\nonly after the update: {extra:#?}\nonly in the clean build: {missing:#?}"
    );
}

/// The callers of the definition, as `path:line`.
fn callers(updater: &Updater, path: &str, name: &str) -> Vec<String> {
    let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
    let view = reader.view().unwrap();
    let definition = view.definition(path, name).unwrap().unwrap();
    let sites = view.references(definition.key).unwrap();
    let calls = sites.iter().filter(|s| s.from.is_some());
    calls
        .map(|s| format!("{}:{}", s.path, s.name.at.line))
        .collect()
}

fn problems(updater: &Updater) -> First<(String, Problem)> {
    let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
    let view = reader.view().unwrap();
    view.problem_files(99, |_| true).unwrap()
}

fn snapshot(updater: &Updater) -> (u64, Snapshot) {
    let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
    let view = reader.view().unwrap();
    (view.number, view.snapshot.clone())
}

/// Two functions of one name. `service.py` calls the one in `config.py` through the package, and
/// `migrate.py` the one in `legacy.py`. The call in `plugin.py` has a receiver without a type, so
/// no parser can say which one it means.
const SIMILAR: &[(&str, &str)] = &[
    ("app/__init__.py", "from .config import parse_config\n"),
    (
        "app/config.py",
        "def parse_config(text):\n    return text\n",
    ),
    (
        "app/legacy.py",
        "def parse_config(text):\n    return text\n",
    ),
    (
        "app/service.py",
        "from app import parse_config\n\ndef start():\n    return parse_config('a')\n",
    ),
    (
        "app/migrate.py",
        "from .legacy import parse_config\n\ndef migrate():\n    return parse_config('b')\n",
    ),
    (
        "app/plugin.py",
        "def load(source):\n    return source.parse_config('c')\n",
    ),
    ("notes.md", "Call `parse_config` first.\n"),
];

#[test]
fn exp_fresh_001_an_edit_changes_the_answers_in_files_that_did_not_change() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    let first = updater.update(ANY).unwrap();
    assert_eq!((first.generation, first.files_parsed), (1, 6));
    let (config, legacy) = ("app/config.py", "app/legacy.py");
    assert_eq!(
        callers(&updater, config, "parse_config"),
        ["app/service.py:4"]
    );
    assert_eq!(
        callers(&updater, legacy, "parse_config"),
        ["app/migrate.py:4"]
    );

    // The package passes on the other one now, and nobody touched the caller.
    dir.write("app/__init__.py", "from .legacy import parse_config\n");
    let second = updater.update(ANY).unwrap();
    assert_eq!((second.generation, second.files_parsed), (2, 1));
    assert_eq!(callers(&updater, config, "parse_config"), [""; 0]);
    let both = ["app/migrate.py:4", "app/service.py:4"];
    assert_eq!(callers(&updater, legacy, "parse_config"), both);
    assert_same(
        &rows(&updater.index),
        &dir.clean(Scope::whole()),
        "re-export",
    );

    // An exported function gets another name, and a caller goes away.
    dir.write(legacy, "def read_config(text):\n    return text\n");
    dir.remove("app/migrate.py");
    let third = updater.update(ANY).unwrap();
    assert_eq!((third.generation, third.files_parsed), (3, 1));
    assert_eq!(callers(&updater, legacy, "read_config"), [""; 0]);
    assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), "renamed");
}

/// ZEXP-182. A computed member key comes from a third file. Editing it can change
/// the certainty of the call to `load`, which still names the written method.
#[test]
fn zexp_182_exp_fresh_001_updates_to_an_imported_computed_key_equal_a_clean_build() {
    use zexplore_syntax::edges::EdgeKind;
    use zexplore_syntax::evidence::EvidenceClass;

    let matching = "export const key = 'load';\n";
    let different = "export const key = 'loads';\n";
    let dir = Dir::new(&[
        ("key.ts", matching),
        (
            "base.ts",
            "import { key } from './key';\n\
                     export class Base { load() {} loads() {} [key]() {} }",
        ),
        (
            "caller.ts",
            "import { Base } from './base';\n\
                       export class Caller extends Base { run() { this.load(); } }",
        ),
    ]);
    let updater = dir.whole();
    let check = |step, open, class, parsed| {
        let updated = updater.update(ANY).unwrap();
        assert_eq!(updated.files_parsed, parsed, "{step}");
        assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), step);

        let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
        let view = reader.view().unwrap();
        let load = view.definition("base.ts", "Base.load").unwrap().unwrap();
        let edges = view.edges("caller.ts").unwrap();
        let call: Vec<_> = edges
            .iter()
            .filter(|edge| edge.kind == EdgeKind::Calls)
            .collect();
        let [call] = call.as_slice() else {
            panic!("{step}: {call:?}");
        };
        assert_eq!(
            (call.to, call.open, call.class),
            (Some(load.key), open, class),
            "{step}"
        );
    };
    check("matching key", true, EvidenceClass::Inferred, 3);
    dir.write("key.ts", different);
    check("different key", false, EvidenceClass::Syntactic, 1);
    dir.remove("key.ts");
    check("key file deleted", true, EvidenceClass::Inferred, 0);
    dir.write("key.ts", different);
    check("key file restored", false, EvidenceClass::Syntactic, 1);
}

/// Numbers that look random and are the same in every run (xorshift).
struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn of<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.below(all.len())]
    }
}

const NAMES: &[&str] = &["parse_config", "load", "Source", "run"];
const MODULES: &[&str] = &["alpha", "beta", "gamma", "delta"];

/// A file that defines, imports, passes on and uses a few of the names.
fn source(random: &mut Random, path: &str) -> String {
    let mut text = String::new();
    for _ in 0..4 + random.below(8) {
        let (name, other, module) = (random.of(NAMES), random.of(NAMES), random.of(MODULES));
        text += &match (path.rsplit('.').next().unwrap(), random.below(7)) {
            ("py", 0) => format!("def {name}(x):\n    return {other}(x)\n"),
            ("py", 1) => format!("class {name}:\n    def {other}(self):\n        self.{name}()\n"),
            ("py", 2) => format!("from .{module} import {name}\n"),
            ("py", 3) => format!("from .{module} import {name} as {other}\n"),
            ("py", 4) => format!("class {name}({other}):\n    pass\n"),
            ("py", _) => format!("def use_{module}(s):\n    s.{name}()\n    {other}()\n"),
            ("ts", 0) => format!("export function {name}() {{ return {other}(); }}\n"),
            ("ts", 1) => format!("export class {name} {{ {other}() {{ this.{name}(); }} }}\n"),
            ("ts", 2) => format!("import {{ {name} }} from \"@lib/{module}\";\n"),
            ("ts", 3) => format!("export {{ {name} as {other} }} from \"./{module}\";\n"),
            ("ts", 4) => format!("export * from \"./{module}\";\n"),
            ("ts", 5) => {
                format!("function use(s: {name}) {{ s.{other}(); {other}({{ {name} }}); }}\n")
            }
            ("ts", _) => {
                let word = random.of(&["", "static "]);
                format!(
                    "export class {name} extends {other} {{ {word}load() {{ this.run(); \
                     super.load(); }} static run() {{ this.load(); }} run() {{}} }}\n\
                     {name}.load(); {other}.run();\n"
                )
            }
            ("rs", 0) => format!("pub fn {name}() {{ {other}() }}\n"),
            ("rs", 1) => format!("impl {name} {{ pub fn {other}(&self) {{ self.{name}() }} }}\n"),
            ("rs", 2) => format!("use crate::{module}::{name};\n"),
            ("rs", 3) => format!("pub use super::{module}::{name} as {other};\n"),
            ("rs", 4) => format!("pub struct {name};\n"),
            ("rs", _) => format!("pub trait {name} {{ fn {other}(&self); }}\nmod {module};\n"),
            _ => format!("{name} {other}\n"),
        };
    }
    text
}

/// After each of 30 steps, the index has to equal a clean build.
fn random_edits(seed: u64) {
    let mut paths = vec!["notes.md".to_owned()];
    for module in MODULES {
        let of = [
            format!("py/{module}.py"),
            format!("ts/{module}.ts"),
            format!("src/{module}.rs"),
        ];
        paths.extend(of);
    }
    paths.extend(["py/__init__.py", "ts/index.ts", "src/lib.rs"].map(String::from));
    let settings = [
        (
            "Cargo.toml",
            "[package]\nname = \"one\"\n",
            "[package]\nname = \"two\"\n",
        ),
        (
            "tsconfig.json",
            "{\"compilerOptions\": {\"paths\": {\"@lib/*\": [\"./ts/*\"]}}}",
            "{\"extends\": \"./base.json\"}",
        ),
        (
            "base.json",
            "{\"compilerOptions\": {\"paths\": {\"@lib/*\": [\"./ts/*\"]}}}",
            "{\"compilerOptions\": {\"paths\": {\"@lib/*\": [\"./other/*\"]}}}",
        ),
        (".gitignore", "alpha.*\n", "src/beta.rs\n"),
    ];
    let is_there = |dir: &Dir, path: &str| dir.0.join("files").join(path).exists();
    let mut reached = 0;
    let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ seed);
    let dir = Dir::new(&[]);
    for path in &paths {
        dir.write(path, &source(&mut random, path));
    }
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    for step in 0..30 {
        let mut what = format!("seed {seed}, step {step}:");
        for _ in 0..=random.below(3) {
            let path = &paths[random.below(paths.len())];
            match random.below(8) {
                0 if is_there(&dir, path) => {
                    what += &format!(" delete {path}");
                    dir.remove(path);
                }
                1 if is_there(&dir, path) => {
                    let ending = &path[path.rfind('.').unwrap()..];
                    let others = paths.iter().filter(|p| p.ends_with(ending));
                    let others: Vec<_> = others.collect();
                    let to = others[random.below(others.len())];
                    what += &format!(" rename {path} to {to}");
                    let files = dir.0.join("files");
                    fs::rename(files.join(path), files.join(to)).unwrap();
                }
                2 => {
                    let (path, one, two) = settings[random.below(settings.len())];
                    what += &format!(" set {path}");
                    match random.below(3) {
                        0 if is_there(&dir, path) => dir.remove(path),
                        1 => dir.write(path, one),
                        _ => dir.write(path, two),
                    }
                }
                _ => {
                    what += &format!(" write {path}");
                    dir.write(path, &source(&mut random, path));
                }
            }
        }
        let done = updater.update(ANY).unwrap();
        assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), &what);
        reached += usize::from(done.files_with_new_edges > done.files_parsed);
    }
    // Edits have to change edges in files that were not edited, or this shows little.
    println!("in {reached} steps");
    assert!(reached >= 5, "only in {reached} steps");
}

// One test for each seed, so that they run at the same time.
#[test]
fn exp_fresh_001_random_edits_equal_a_clean_build_1() {
    random_edits(1);
}
#[test]
fn exp_fresh_001_random_edits_equal_a_clean_build_2() {
    random_edits(2);
}
#[test]
fn exp_fresh_001_random_edits_equal_a_clean_build_3() {
    random_edits(3);
}
#[test]
fn exp_fresh_001_random_edits_equal_a_clean_build_4() {
    random_edits(4);
}

/// Edits the files at random, and compares the index with a clean build after each step. Gives the
/// number of steps that changed edges in a file that was not edited, and the tables with rows.
fn edits_of(
    case: &str,
    files: &[(String, String)],
    seed: u64,
    steps: usize,
    filled: &mut BTreeSet<String>,
) -> usize {
    let mut reached = 0;
    let dir = Dir::new(&[]);
    for (path, text) in files {
        dir.write(path, text);
    }
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ seed);
    for step in 0..steps {
        let (path, text) = &files[random.below(files.len())];
        let there = dir.0.join("files").join(path).exists();
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let edit = match random.below(4) {
            0 if there => {
                dir.remove(path);
                "delete"
            }
            1 => {
                dir.write(path, text);
                "restore"
            }
            2 => {
                let ending = &path[path.rfind('.').unwrap()..];
                let same = files.iter().filter(|(p, _)| p.ends_with(ending));
                let same: Vec<_> = same.collect();
                dir.write(path, &same[random.below(same.len())].1);
                "write another file's text to"
            }
            _ => {
                let out = random.below(lines.len().max(1));
                let kept = lines.iter().enumerate().filter(|(l, _)| *l != out);
                dir.write(path, &kept.map(|(_, line)| *line).collect::<String>());
                "take a line out of"
            }
        };
        let what = format!("{case}, step {step}: {edit} {path}");
        let done = check_edit(&dir, &updater, &what, filled);
        reached += usize::from(done.files_with_new_edges > done.files_parsed);
    }
    reached
}

fn check_edit(dir: &Dir, updater: &Updater, what: &str, filled: &mut BTreeSet<String>) -> Updated {
    let done = updater.update(ANY).unwrap();
    let now = rows(&updater.index);
    assert_same(&now, &dir.clean(Scope::whole()), what);
    filled.extend(
        now.iter()
            .filter_map(|row| Some(row.split('"').nth(1)?.to_owned())),
    );
    done
}

/// A bare staticmethod proves only `Shape.create` is wrapped. The similarly named `creates`
/// method is plain. Shadowing the decorator takes back the proof, even in an unedited file.
fn edit_builtin_method_wrappers(filled: &mut BTreeSet<String>) {
    let plain =
        "class Shape:\n    def create(self):\n        pass\n    def creates(self):\n        pass\n";
    let decorated = "class Shape:\n    @staticmethod\n    def create():\n        pass\n    def creates(self):\n        pass\n";
    let shadowed = format!("def staticmethod(method):\n    return method\n\n{decorated}");
    let wildcard = format!("from hooks import *\n\n{decorated}");
    let hook = "def keep(method):\n    return method\n";
    let export = "def staticmethod(method):\n    return method\n";
    let rebind =
        "import builtins\ndef keep(method):\n    return method\nbuiltins.staticmethod = keep\n";
    let dir = Dir::new(&[("shape.py", plain), ("hooks.py", hook)]);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    for (what, path, text, wrapper) in [
        ("add decorator", "shape.py", Some(decorated), Some(2)),
        ("remove decorator", "shape.py", Some(plain), None),
        ("restore decorator", "shape.py", Some(decorated), Some(2)),
        ("shadow the name", "shape.py", Some(shadowed.as_str()), None),
        ("remove local shadow", "shape.py", Some(decorated), Some(2)),
        (
            "import from hooks",
            "shape.py",
            Some(wildcard.as_str()),
            Some(4),
        ),
        ("export the name", "hooks.py", Some(export), None),
        ("remove the export", "hooks.py", Some(hook), Some(4)),
        ("replace the builtin", "hooks.py", Some(rebind), None),
        ("restore the builtin", "hooks.py", Some(hook), Some(4)),
        ("delete decorated file", "shape.py", None, None),
    ] {
        match text {
            Some(text) => dir.write(path, text),
            None => dir.remove(path),
        }
        check_edit(&dir, &updater, what, filled);
        let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
        let view = reader.view().unwrap();
        assert_eq!(
            view.builtin_method_wrappers("shape.py").unwrap(),
            wrapper.into_iter().collect(),
            "{what}"
        );
    }
}

/// Edits of the labelled cases, whose files show the forms that the resolver has a rule for. After
/// each, the index has to equal a clean build.
fn edits_of_labelled_cases(part: usize) {
    let all = Path::new(env!("CARGO_MANIFEST_DIR"));
    let all = all.join("../zexplore-syntax/tests/data/review-cases");
    let cases = fs::read_dir(all).unwrap().map(|c| c.unwrap().path());
    let mut cases: Vec<PathBuf> = cases.collect();
    cases.sort();
    assert!(cases.len() > 100);
    let mut reached = 0;
    for (n, case) in cases.iter().enumerate().filter(|(n, _)| n % 4 == part) {
        let root = case.join("files");
        let mut files: Vec<(String, String)> = Vec::new();
        let mut open = vec![root.clone()];
        while let Some(dir) = open.pop() {
            for path in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    open.push(path);
                } else {
                    let name = path.strip_prefix(&root).unwrap().to_str().unwrap();
                    files.push((name.to_owned(), fs::read_to_string(&path).unwrap()));
                }
            }
        }
        files.sort();
        let case = case.file_name().unwrap().display().to_string();
        reached += edits_of(&case, &files, n as u64 + 1, 8, &mut BTreeSet::new());
    }
    // As above: edits have to change edges in files that were not edited.
    println!("in {reached} steps");
    assert!(reached >= 10, "only in {reached} steps");
}

/// The labelled cases do not fill each table of the index. These files do.
#[test]
fn exp_fresh_001_edits_that_reach_each_table_equal_a_clean_build() {
    let files = [
        ("notes.json", "{\"run\": \"first\"}\n"),
        (
            "pkg/__init__.py",
            "from .first import run\nfrom .missing import gone\n",
        ),
        ("bare/first.py", "def run():\n    pass\n"),
        ("pkg/first.py", "def run():\n    pass\n"),
        ("pkg/second.py", "def run():\n    pass\n"),
        (
            "use.py",
            "from importlib import import_module as load\nimport pkg\n\ndef local():\n    from pkg import first\n    \
             first.run()\n\ndef held():\n    from pkg import second\n    return locals()\n\n\
             class Box:\n    from pkg import first\n\nregister(pkg)\n\
             import bare.first\nregister(bare)\n\
             load(name)\n",
        ),
        ("web/draw.ts", "function draw() {}\nfunction erase() {}\n"),
        (
            "web/part.ts",
            "export class Part { draw() {} }\nexport const KEY = \"draw\";\nexport default KEY;\n",
        ),
        (
            "web/low.ts",
            "import { Part } from \"./part\";\nexport class Low extends Part { draw() {} }\n",
        ),
        (
            "web/use.ts",
            "import { KEY, Part } from \"./part\";\nimport { gone } from \"./gone\";\n\
             import * as part from \"./part\";\nregister(gone, part);\nwindow.draw();\n\
             run(globalThis[key]);\nnew Part().draw();\nconst p: Part = make();\np.draw();\n\
             run(p[KEY]);\n",
        ),
        (
            "web/all.ts",
            "export * from \"./part\";\nexport { Low as Part } from \"./low\";\n\
             export type { Part as Shape } from \"./part\";\n",
        ),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text.to_owned()));
    let mut filled = BTreeSet::new();
    let reached = edits_of("each table", &files, 1, 40, &mut filled);
    assert!(reached >= 5, "only in {reached} steps");
    edit_builtin_method_wrappers(&mut filled);
    let dir = Dir::new(&[("a.py", "")]);
    dir.whole().update(ANY).unwrap();
    let [path] = &databases(&dir.0.join("index"))[..] else {
        panic!("not one index");
    };
    let all = tables(&rusqlite::Connection::open(path).unwrap());
    let empty = all.iter().filter(|t| !filled.contains(*t));
    // The one row of `generation` is there as `snapshot`.
    let empty: Vec<_> = empty.filter(|t| *t != "generation").collect();
    assert_eq!(empty, [""; 0], "{filled:?}");
}

#[test]
fn exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_1() {
    edits_of_labelled_cases(0);
}
#[test]
fn exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_2() {
    edits_of_labelled_cases(1);
}
#[test]
fn exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_3() {
    edits_of_labelled_cases(2);
}
#[test]
fn exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_4() {
    edits_of_labelled_cases(3);
}

/// The resolver leaves out an open read of a name that nothing in the snapshot has. The read is
/// there once a file has the name, although its own file did not change, and gone again after.
#[test]
fn exp_fresh_001_an_open_read_appears_once_the_project_has_its_name() {
    for (extension, reads, own) in [
        (
            "py",
            "from extlib import app\nprint(app.size)\nprint(app.sizes)\n",
            ["class A:\n    size = 1\n", "class A:\n    other = 1\n"],
        ),
        (
            "ts",
            "import { app } from \"ext\";\nrun(app.size);\nrun(app.sizes);\n",
            ["class A { size = 1; }\n", "class A { other = 1; }\n"],
        ),
    ] {
        let (main, a) = (format!("main.{extension}"), format!("a.{extension}"));
        let dir = Dir::new(&[(&main, reads), (&a, own[1])]);
        let updater = dir.whole();
        let read = || -> Vec<String> {
            let of_name = |row: &String| row.contains("Text(\"edge\")") && row.contains(&main);
            let all = rows(&updater.index).into_iter().filter(of_name);
            all.filter(|row| row.contains("Text(\"size")).collect()
        };
        for (text, places) in [(own[1], 0), (own[0], 1), (own[1], 0)] {
            dir.write(&a, text);
            updater.update(ANY).unwrap();
            let found = read();
            assert_eq!(found.len(), places, "{main} {text}: {found:#?}");
            assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), &main);
        }
    }
}

#[test]
fn exp_perf_002_no_edit_parses_nothing_and_one_edit_parses_one_file() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let again = updater.update(ANY).unwrap();
    let nothing = (
        again.files_parsed,
        again.files_resolved,
        again.files_with_new_edges,
    );
    assert_eq!(nothing, (0, 0, 0));

    dir.write(
        "app/config.py",
        "# moved down\ndef parse_config(text):\n    return text\n",
    );
    let edited = updater.update(ANY).unwrap();
    assert_eq!((edited.files_parsed, edited.files_resolved), (1, 6));
    assert_eq!(updater.update(ANY).unwrap().files_parsed, 0);

    // The same bytes under a new time are not an edit.
    dir.write("app/plugin.py", SIMILAR[5].1);
    assert_eq!(updater.update(ANY).unwrap().files_parsed, 0);
    assert_same(
        &rows(&updater.index),
        &dir.clean(Scope::whole()),
        "one edit",
    );
}

/// EXP-PERF-002: the references that are resolved again are counted apart from the files that are
/// parsed. An update says how many files it resolved again, and the index's edges say how many
/// references those files have.
#[test]
fn exp_perf_002_the_references_resolved_again_are_counted() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    // Each file with code and the number of references that are written in it.
    let references = || -> Vec<(String, u32)> {
        let [path] = &databases(&updater.index)[..] else {
            panic!("not one index");
        };
        let db = rusqlite::Connection::open(path).unwrap();
        let sql = "SELECT path, count(edge.file) FROM file LEFT JOIN edge ON edge.file = file.id
             WHERE path LIKE '%.py' GROUP BY path ORDER BY path";
        let mut find = db.prepare(sql).unwrap();
        let rows = find.query_map([], |r| Ok((r.get(0)?, r.get(1)?)));
        rows.unwrap().collect::<Result<_, _>>().unwrap()
    };
    // Counted from the source: an import is one, and so is a call.
    let each = [
        ("app/__init__.py", 1),
        ("app/config.py", 0),
        ("app/legacy.py", 0),
        ("app/migrate.py", 2),
        ("app/plugin.py", 1),
        ("app/service.py", 2),
    ]
    .map(|(path, count)| (path.to_owned(), count));
    let all: u32 = each.iter().map(|(_, count)| count).sum();

    let first = updater.update(ANY).unwrap();
    assert_eq!((first.files_parsed, first.files_resolved), (6, 6));
    assert_eq!(references(), each);

    // Without an edit no file is resolved again, and so no reference.
    let again = updater.update(ANY).unwrap();
    assert_eq!((again.files_parsed, again.files_resolved), (0, 0));

    // One file is edited. All six are resolved again, so all their references are, and all of them
    // stand in files that were not parsed.
    dir.write(
        "app/config.py",
        "# moved down\ndef parse_config(text):\n    return text\n",
    );
    let edited = updater.update(ANY).unwrap();
    assert_eq!((edited.files_parsed, edited.files_resolved), (1, 6));
    assert_eq!(references(), each);
    assert_eq!(all, 6);
}

/// The edges of the file say the same before and after: "the first function here calls that one".
#[test]
fn exp_fresh_001_a_renamed_caller_is_named_although_its_edges_are_the_same() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let caller = || {
        let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
        let view = reader.view().unwrap();
        let of = view.definition("app/legacy.py", "parse_config").unwrap();
        let sites = view.references(of.unwrap().key).unwrap();
        sites.into_iter().find_map(|site| site.from).unwrap()
    };
    assert_eq!(caller(), "migrate");
    dir.write(
        "app/migrate.py",
        &SIMILAR[4].1.replace("migrate", "convert"),
    );
    updater.update(ANY).unwrap();
    assert_eq!(caller(), "convert");
    assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), "renamed");
}

#[test]
fn exp_perf_002_an_index_that_is_up_to_date_is_not_written() {
    let dir = Dir::new(SIMILAR);
    // Until a file is some time old, equal times do not prove equal bytes.
    std::thread::sleep(std::time::Duration::from_millis(2200));
    let updater = dir.whole();
    let first = updater.update(ANY).unwrap().generation;
    let second = updater.update(ANY).unwrap().generation;
    let third = updater.update(ANY).unwrap().generation;
    // Where a time is never proof, the files are read each time and still nothing is written.
    assert_eq!((second, third), (first, first));
}

#[test]
fn exp_perf_002_a_new_parser_configuration_parses_the_files_again() {
    let dir = Dir::new(SIMILAR);
    let mut updater = dir.whole();
    updater.update(ANY).unwrap();
    // Stands for any launch setting or parser version: all of them are in the same digest.
    updater.worktree.outer_ignore_rules = "*.log\n".into();
    let done = updater.update(ANY).unwrap();
    assert_eq!((done.generation, done.files_parsed), (1, 6));
    assert_eq!(databases(&updater.index).len(), 2);
}

#[test]
fn exp_fresh_002_an_ignore_or_settings_file_is_an_ordinary_update() {
    let dir = Dir::new(&[
        ("tsconfig.json", "{}"),
        ("lib/a.ts", "export function parseConfig() {}\n"),
        (
            "use.ts",
            "import { parseConfig } from \"@lib/a\";\nfunction run() { parseConfig(); }\n",
        ),
        ("notes.txt", "none\n"),
    ]);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let (_, first) = snapshot(&updater);
    assert_eq!(callers(&updater, "lib/a.ts", "parseConfig"), [""; 0]);

    dir.write(
        "tsconfig.json",
        "{\"compilerOptions\": {\"paths\": {\"@lib/*\": [\"./lib/*\"]}}}",
    );
    let done = updater.update(ANY).unwrap();
    let (number, second) = snapshot(&updater);
    assert_eq!((done.files_parsed, number), (0, 2));
    assert_ne!(first.configuration_digest, second.configuration_digest);
    assert_eq!(callers(&updater, "lib/a.ts", "parseConfig"), ["use.ts:2"]);

    dir.write(".gitignore", "notes.txt\n");
    let done = updater.update(ANY).unwrap();
    let (number, third) = snapshot(&updater);
    assert_eq!((done.files_parsed, number), (0, 3));
    assert_ne!(second.configuration_digest, third.configuration_digest);
    assert_eq!(databases(&updater.index).len(), 1);
    assert_same(
        &rows(&updater.index),
        &dir.clean(Scope::whole()),
        "settings",
    );
}

#[test]
fn exp_fresh_004_too_many_changes_are_all_named_and_change_nothing() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let before = rows(&updater.index);
    dir.write("app/config.py", "");
    dir.write("app/new.py", "");
    dir.remove("notes.md");
    let Err(UpdateError::TooMany(changed)) = updater.update(up_to(2)) else {
        panic!("three files changed");
    };
    let expected = [
        ("app/config.py", Change::Changed),
        ("app/new.py", Change::Added),
        ("notes.md", Change::Deleted),
    ];
    assert_eq!(changed, expected.map(|(p, c)| (p.to_owned(), c)).into());
    assert_eq!(rows(&updater.index), before);
    assert_eq!(updater.update(up_to(3)).unwrap().files_parsed, 2);
}

#[test]
fn exp_fresh_004_a_check_that_runs_out_of_time_says_so_and_changes_nothing() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let before = rows(&updater.index);
    dir.write("app/config.py", "");
    let allowed = |check_until| Allowed {
        check_until: Some(check_until),
        ..ANY
    };
    let now = Instant::now();
    let stopped = updater.update(allowed(now));
    let is_stopped = matches!(
        stopped,
        Err(UpdateError::Stopped {
            reason: Stopped::Wall,
            ..
        })
    );
    assert!(is_stopped, "{stopped:?}");
    assert_eq!(rows(&updater.index), before);
    let later = now + std::time::Duration::from_secs(600);
    assert_eq!(updater.update(allowed(later)).unwrap().files_parsed, 1);
}

#[test]
fn exp_res_004_an_update_that_runs_out_of_time_after_comparison_preserves_the_index() {
    // SIMILAR labels the two definitions of parse_config and their distinct callers. The changed
    // callback below must not publish any version of either definition or caller.
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    let generation = updater.update(ANY).unwrap().generation;
    let before = rows(&updater.index);
    dir.write("app/config.py", "");
    let deadline = Instant::now() + std::time::Duration::from_secs(2);
    let allowed = Allowed {
        check_until: Some(deadline),
        ..ANY
    };
    let stopped = updater.update_after(allowed, || {
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
    });
    assert!(
        matches!(
            stopped,
            Err(UpdateError::Stopped {
                reason: Stopped::Wall,
                had_index: Some(true),
                waiting_for_lock: false,
            })
        ),
        "{stopped:?}"
    );
    assert_eq!(rows(&updater.index), before);
    assert_eq!(updater.update(ANY).unwrap().generation, generation + 1);
}

#[test]
fn exp_res_004_a_stop_before_commit_rolls_back_the_generation() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let before = rows(&updater.index);
    let mut writer = Writer::open(&updater.index, &updater.configuration()).unwrap();
    let view = writer.view().unwrap().unwrap();
    let snapshot = view.snapshot.clone();
    drop(view);

    let stopped = writer.publish_checked(
        &snapshot,
        None,
        |update| {
            update.remove_file("app/config.py")?;
            Ok(())
        },
        || {
            Err(UpdateError::Stopped {
                reason: Stopped::Wall,
                had_index: Some(true),
                waiting_for_lock: false,
            })
        },
    );
    assert!(
        matches!(
            stopped,
            Err(UpdateError::Stopped {
                reason: Stopped::Wall,
                ..
            })
        ),
        "{stopped:?}"
    );
    assert_eq!(rows(&updater.index), before);
}

#[test]
fn exp_res_004_a_first_update_counts_the_source_and_settings_bytes() {
    // run calls config.parse_config. legacy.parse_config has no caller. The extra use in
    // ignored.py is ignored by the root rules before either pass can read it.
    let config = "def parse_config(text):\n    return text\n";
    let legacy = "def parse_config(text):\n    return text.strip()\n";
    let caller = "from config import parse_config\n\ndef run():\n    return parse_config('x')\n";
    let rules = "ignored.py\n";
    let files = [
        ("config.py", config),
        ("legacy.py", legacy),
        ("run.py", caller),
        (".gitignore", rules),
        ("ignored.py", caller),
    ];
    // The rules are read for the walk, the digest and the data-name scan. Each source is
    // read once for its digest and once for parsing. The index and skipped file add nothing.
    let first_update = (2 * (config.len() + legacy.len() + caller.len()) + 3 * rules.len()) as u64;
    for byte_limit in [first_update, first_update - 1] {
        let dir = Dir::new(&files);
        let updater = dir.whole();
        let budget = Budget::new(None, Some(byte_limit), None);
        let updated = updater.update_with_budget(ANY, &budget);
        assert_eq!(budget.bytes_read(), byte_limit);
        if byte_limit == first_update {
            assert_eq!(budget.stop(), None);
            assert_eq!(updated.unwrap().generation, 1);
        } else {
            assert!(
                matches!(
                    updated,
                    Err(UpdateError::Stopped {
                        reason: Stopped::Bytes,
                        had_index: Some(false),
                        waiting_for_lock: false,
                    })
                ),
                "{updated:?}"
            );
            let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
            assert!(matches!(reader.view(), Err(OpenError::NoIndex)));
        }
    }
}

#[test]
fn exp_cov_002_a_broken_file_is_listed_with_its_parse_errors() {
    let dir = Dir::new(&[("broken.ts", "x({ () {} });\n"), ("whole.ts", "x();\n")]);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let found = problems(&updater);
    let [(path, Problem::Gaps(gaps))] = &found.rows[..] else {
        panic!("{found:?}");
    };
    assert_eq!(path, "broken.ts");
    assert!(gaps.parse_errors > 0);
}

#[test]
fn exp_iso_001_a_file_outside_the_grant_leaves_no_trace() {
    let visible = [
        (
            "src/use.py",
            "from .hidden import secret\n\ndef run():\n    secret()\n",
        ),
        ("src/__init__.py", ""),
    ];
    let grant = || Scope::paths(&["src/use.py", "src/__init__.py"]).unwrap();
    let dir = Dir::new(&visible);
    let updater = dir.updater(grant());
    updater.update(ANY).unwrap();
    let without = rows(&updater.index);
    dir.write("src/hidden.py", "def secret():\n    pass\n");
    assert_eq!(updater.update(ANY).unwrap().files_parsed, 0);
    assert_same(&rows(&updater.index), &without, "a hidden file appeared");
    assert_same(&dir.clean(grant()), &without, "built beside a hidden file");
}

#[test]
fn exp_iso_001_one_grant_written_in_two_ways_has_one_index() {
    let dir = Dir::new(SIMILAR);
    let named = |paths: &[&str]| dir.updater(Scope::paths(paths).unwrap()).configuration();
    let app = named(&["app"]);
    assert_eq!(named(&["app/config.py", "app", "app"]), app);
    assert_ne!(named(&["app/config.py"]), app);
    assert_ne!(dir.whole().configuration(), app);

    // The first digits are the grant and the launcher's ignore rules, and nothing else.
    let access = |digest: &Sha256| digest.as_str()[..ACCESS_DIGITS].to_owned();
    let mut whole = dir.whole();
    let before = whole.configuration();
    assert_ne!(access(&before), access(&app));
    assert_eq!(
        before.as_str()[ACCESS_DIGITS..],
        app.as_str()[ACCESS_DIGITS..]
    );
    whole.worktree.outer_ignore_rules = "*.log\n".into();
    assert_ne!(access(&whole.configuration()), access(&before));
}

#[test]
fn exp_res_001_an_update_starts_again_if_another_one_published_first() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    dir.write("app/config.py", "def one():\n    pass\n");
    let mut times = 0;
    let done = updater.update_after(ANY, || {
        times += 1;
        if times == 1 {
            dir.write("app/plugin.py", "from .config import one\n\none()\n");
            assert_eq!(dir.whole().update(ANY).unwrap().generation, 2);
        }
    });
    // The other one had already read both files.
    assert_eq!((times, done.unwrap().files_parsed), (2, 0));
    assert_same(
        &rows(&updater.index),
        &dir.clean(Scope::whole()),
        "two updates",
    );
}

#[test]
fn exp_fresh_001_a_file_that_changes_during_the_update_is_compared_again() {
    let dir = Dir::new(SIMILAR);
    let updater = dir.whole();
    let mut times = 0;
    updater
        .update_after(ANY, || {
            times += 1;
            if times == 1 {
                dir.write("app/legacy.py", "def read_config():\n    pass\n");
            }
        })
        .unwrap();
    assert_eq!(times, 2);
    assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), "changed");

    // One that never rests is an error, and the last generation stays.
    let before = rows(&updater.index);
    dir.write("app/config.py", "def parse_0(text):\n    return text\n");
    let mut n = 0;
    let moving = updater.update_after(ANY, || {
        n += 1;
        // The check sees one text and the reading another.
        dir.write(
            "app/config.py",
            &format!("def parse_{n}(text):\n    return text\n"),
        );
    });
    assert!(matches!(moving, Err(UpdateError::Moving)), "{moving:?}");
    assert_eq!(rows(&updater.index), before);
}

/// The digest is in the index's name and in the version of every claim.
#[test]
fn exp_acc_006_the_digest_of_the_rules_changes_with_any_source() {
    let of_this_build = build_script::digest(&build_script::SOURCES);
    assert_eq!(crate::RULES, of_this_build);

    let dir = Dir::new(&[
        ("a/one.rs", "fn one() {}\n"),
        ("a/b/two.rs", "fn two() {}\n"),
    ]);
    let digest = || build_script::digest(&[dir.0.join("files")]);
    let before = digest();
    assert_eq!(before.len(), 64);
    assert_eq!(digest(), before);
    dir.write("a/b/two.rs", "fn two() { }\n");
    assert_ne!(digest(), before);
    dir.write("a/b/two.rs", "fn two() {}\n");
    assert_eq!(digest(), before);
    // The same bytes, cut into files at another place.
    dir.write("a/b/two.rs", "fn two() {}\nfn");
    dir.write("a/one.rs", " one() {}\n");
    assert_ne!(digest(), before);
}

/// EXP-ACC-003, EXP-DET-002. The same bytes at the same column can name a
/// type before an edit and a value afterwards. Read both from the generation
/// that supplies the incoming calls.
#[test]
fn exp_det_002_indexed_type_uses_and_calls_follow_an_edit() {
    let initial = "class Parser {}\nlet item: Parser;\nfunction make() { return new Parser(); }\n";
    let dir = Dir::new(&[("app.ts", initial)]);
    let updater = dir.whole();
    let check = |is_type: bool, count| {
        updater.update(ANY).unwrap();
        let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
        let view = reader.view().unwrap();
        let parser = view.definition("app.ts", "Parser").unwrap().unwrap();
        let sites = view.references(parser.key).unwrap();
        let types = view.type_only_sites("app.ts").unwrap();
        assert_eq!(
            sites[0].name.at,
            zexplore_syntax::facts::Position {
                line: 2,
                column: 11
            }
        );
        assert_eq!(types.contains(&sites[0].name.at), is_type);
        assert_eq!(types.len(), usize::from(is_type));
        assert!(view.type_only_sites("missing.ts").unwrap().is_empty());
        let calls = view.incoming_calls(parser.key, |_| true).unwrap();
        assert_eq!(calls.len(), count);
        for call in calls {
            assert!(call.declared && !call.open);
            assert_eq!(call.site.from.as_deref(), Some("make"));
        }
    };
    check(true, 1);
    dir.write(
        "app.ts",
        "class Parser {}\nlet item= Parser;\nfunction make() { return item; }\n",
    );
    check(false, 0);
    assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), "value");
    dir.write("app.ts", initial);
    check(true, 1);
    assert_same(&rows(&updater.index), &dir.clean(Scope::whole()), "type");
}

/// EXP-DET-002. Adding a decorator to another member leaves the token
/// and its resolved target fixed, but can invalidate its type-only proof.
#[test]
fn exp_det_002_decorator_metadata_survives_index_round_trip() {
    let plain = "class Parser {}\nclass Service { p!: Parser; run() {} }\n";
    let dir = Dir::new(&[("app.ts", plain)]);
    let updater = dir.whole();
    for (source, exempt) in [
        (plain.to_owned(), true),
        (plain.replace("run()", "@inject() run()"), false),
        (plain.to_owned(), true),
    ] {
        dir.write("app.ts", source.as_str());
        updater.update(ANY).unwrap();
        let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
        let view = reader.view().unwrap();
        let parser = view.definition("app.ts", "Parser").unwrap().unwrap();
        let sites = view.references(parser.key).unwrap();
        assert_eq!(sites.len(), 1);
        let types = view.type_only_sites("app.ts").unwrap();
        assert_eq!(types.contains(&sites[0].name.at), exempt);
    }
}

/// The test build files a place under one byte of the name's digest, so that of 600 names many
/// share a key. The bytes at each place say which name it has.
#[test]
fn exp_perf_001_a_place_under_a_shared_key_is_not_taken_for_another_name() {
    let text: String = (0..600).map(|n| format!("w{n} = {n}\n")).collect();
    let dir = Dir::new(&[("names.py", &text)]);
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
    let view = reader.view().unwrap();
    let mut shared = 0;
    for n in 0..600 {
        let name = format!("w{n}");
        let rows = view.written(&BTreeSet::from([name.clone()])).unwrap();
        let spots = &rows["names.py"];
        let found = at_spots(Grammar::Python, text.as_bytes(), spots, &|word| {
            word == name
        });
        assert_eq!(
            found,
            written(Grammar::Python, text.as_bytes(), &|word| word == name),
            "{name}"
        );
        shared += usize::from(spots.len() > found.len());
    }
    assert!(shared > 500, "only {shared} names share a key");
}

/// Edits one file of `functions` functions beside `others` files. The update takes out that file's
/// rows of written places and puts as many in; returns how many.
fn written_by_an_edit(functions: usize, others: usize) -> i64 {
    let source = |name: &str, functions: usize| {
        let function = |i| format!("def {name}_{i}(value):\n    return value\n\n");
        (0..functions).map(function).collect::<String>()
    };
    let edited = source("edited", functions);
    let dir = Dir::new(&[("edited.py", &edited)]);
    for i in 0..others {
        dir.write(&format!("other_{i}.py"), &source(&format!("other{i}"), 20));
    }
    let updater = dir.whole();
    updater.update(ANY).unwrap();
    let [path] = &databases(&updater.index)[..] else {
        panic!("not one index");
    };
    let db = rusqlite::Connection::open(path).unwrap();
    // The rows of a file are found by the file, without a walk over those of the others.
    let delete = "EXPLAIN QUERY PLAN DELETE FROM written WHERE file = 1";
    let plan: String = db.query_row(delete, [], |r| r.get(3)).unwrap();
    assert!(plan.contains("written_file"), "{plan}");
    let own = "SELECT count(*) FROM written JOIN file ON file.id = written.file
        WHERE path = 'edited.py'";
    let own: i64 = db.query_row(own, [], |r| r.get(0)).unwrap();
    db.execute_batch(
        "CREATE TABLE changed(added INTEGER);
         CREATE TRIGGER added AFTER INSERT ON written BEGIN INSERT INTO changed VALUES (1); END;
         CREATE TRIGGER taken AFTER DELETE ON written BEGIN INSERT INTO changed VALUES (0); END;",
    )
    .unwrap();
    dir.write("edited.py", &format!("{edited}# again\n"));
    assert_eq!(updater.update(ANY).unwrap().files_parsed, 1);
    let count = "SELECT count(*) - sum(added), sum(added) FROM changed";
    let changed: (i64, i64) = db
        .query_row(count, [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(changed, (own, own), "taken out and put in");
    own
}

#[test]
fn exp_perf_001_an_edit_writes_the_rows_of_the_edited_file_only() {
    // A file writes its functions' names, `def`, `value` and `return`. Tests key a name by one
    // byte, so there are a little fewer rows than names.
    let few = written_by_an_edit(10, 1);
    assert_eq!(written_by_an_edit(10, 80), few);
    assert!((10..=13).contains(&few), "{few}");
    let many = written_by_an_edit(100, 1);
    assert!((80..=103).contains(&many), "{many}");
}
