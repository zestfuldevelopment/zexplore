//! EXP-PERF-001 (ZEXP-163): the places that the index keeps are the places that the parser finds.
//! For each name that a file writes, what the rows give for it, read from the bytes of the file, is
//! what `written` gives. That the rows after edits are those of a clean build is checked with the
//! index's own tables.
use super::scratch;
use crate::records::Wanted;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use zexplore_index::data::is_in_name;
use zexplore_index::store::Reader;
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Entry, Scope, Worktree};
use zexplore_syntax::facts::Language;
use zexplore_syntax::lang::Grammar;
use zexplore_syntax::written::{Written, at_spots, default_exports, written};

/// An index of the files in a folder, and the folder for it.
struct Indexed {
    root: PathBuf,
    updater: Updater,
    own: PathBuf,
}

impl Drop for Indexed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.own);
    }
}

impl Indexed {
    fn folder() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let (process, n) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let own = scratch::dir().join(format!("zx-rows-{process}-{n}"));
        fs::create_dir_all(&own).unwrap();
        own
    }

    fn at(root: &Path, own: PathBuf) -> Indexed {
        let updater = Updater {
            worktree: Worktree {
                root: root.to_owned(),
                grant: Scope::whole(),
                outer_ignore_rules: String::new(),
            },
            index: own.join("index"),
        };
        updater.update(Allowed::default()).unwrap();
        Indexed {
            root: root.to_owned(),
            updater,
            own,
        }
    }

    fn new(files: &[(&str, &str)]) -> Indexed {
        let own = Indexed::folder();
        for (path, text) in files {
            let path = own.join("files").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Indexed::at(&own.join("files"), own)
    }

    /// The indexed code files with their bytes.
    fn code(&self) -> Vec<(String, Grammar, Vec<u8>)> {
        let mut reader = Reader::open(&self.updater.index, &self.updater.configuration()).unwrap();
        let files = reader.view().unwrap().files().unwrap();
        let code = files.into_iter().filter_map(|file| {
            let grammar = Grammar::from_path(&file.path)?;
            matches!(file.entry, Entry::File { .. }).then(|| {
                let bytes = fs::read(self.root.join(&file.path)).unwrap();
                (file.path, grammar, bytes)
            })
        });
        code.collect()
    }

    /// Each question of `asked` whose places differ between the rows and the parser, and each
    /// file whose default exports do.
    fn differences(&self, asked: &[BTreeSet<String>]) -> Vec<String> {
        let code = self.code();
        let mut reader = Reader::open(&self.updater.index, &self.updater.configuration()).unwrap();
        let view = reader.view().unwrap();
        let mut differences = vec![];
        for names in asked {
            let wanted = Wanted::new(names);
            let is_name = |word: &str| wanted.has(word);
            let rows = view.written(wanted.names()).unwrap();
            for (path, grammar, bytes) in &code {
                let spots = rows.get(path).map_or(&[][..], Vec::as_slice);
                // A question parses only a file that the pre-filter keeps, and whole
                // repositories are too large to parse each file for each question.
                if spots.is_empty() && !wanted.may_write(*grammar, bytes) {
                    continue;
                }
                let kept = at_spots(*grammar, bytes, spots, &is_name);
                let parsed = in_order(written(*grammar, bytes, &is_name));
                // The pre-filter must not be what hides a place that a row has.
                assert!(
                    parsed.is_empty() || wanted.may_write(*grammar, bytes),
                    "{path}"
                );
                if in_order(kept.clone()) != parsed {
                    differences.push(format!(
                        "{path}, {names:?}\nrows: {kept:?}\nparser: {parsed:?}"
                    ));
                }
            }
        }
        for (path, grammar, bytes) in &code {
            if grammar.language() == Language::TypeScript {
                let kept = view.default_export_places(path).unwrap();
                let parsed = default_exports(*grammar, bytes);
                if kept != parsed {
                    differences.push(format!("{path}: default {kept:?}, not {parsed:?}"));
                }
            }
        }
        differences
    }

    /// Each word and string of the files, the parts of each, and `default`.
    fn names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::from(["default".to_owned()]);
        for (_, grammar, bytes) in self.code() {
            for place in written(grammar, &bytes, &|_| true) {
                let is_separator = |c: char| "./:#@\\".contains(c);
                let parts = place.name.split(is_separator);
                let words = place.name.split(|c: char| !is_in_name(c));
                names.extend(parts.chain(words).map(str::to_owned));
                names.insert(place.name);
            }
        }
        names.remove("");
        names
    }
}

fn in_order(mut places: Vec<Written>) -> Vec<Written> {
    places.sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
    places.dedup();
    places
}

fn one_by_one(names: BTreeSet<String>) -> Vec<BTreeSet<String>> {
    names
        .into_iter()
        .map(|name| BTreeSet::from([name]))
        .collect()
}

/// The ways to write a name that is not the same bytes, or that is not a word of its own. The two
/// files of each language have a `parse` each.
const SPELLINGS: [(&str, &str); 6] = [
    (
        "config.py",
        "def parse(text):\n    return text\n\nﬁle = 1\nprint(file, ﬁle)\n\
         __all__ = [\"parse\"]\n",
    ),
    (
        "main.py",
        "from config import parse\n\ndef run(tree: \"List[parse]\", other: r\"parse\\.x\"):\n    \
         \"\"\"Calls parse.\"\"\"\n    # parse in a comment\n    \
         patch(\"config.parse:run\", f\"{parse}\", \"par\\x73e\", r\"par\\x73e\", \
         \"\\N{BULLET}\", \"\\N{LATIN SMALL LETTER P}arse\", 'grüße.parse', b\"parse\")\n    \
         return parse(tree)\n",
    ),
    (
        "config.ts",
        "export function parse(text: string) {\n  return text;\n}\n\
         export default parse;\n",
    ),
    (
        "main.ts",
        "import other from \"./config\";\nimport { parse as p\\u0061rse2 } from \"./config\";\n\
         class Reader {\n  #parse = p\\u0061rse;\n  read() {\n    \
         return this.#parse(config[\"parse\"], \"par\\se\", `parse`, `a ${parse} b`);\n  }\n}\n\
         export default config.parse;\nexport * as parse from \"./parse\";\n",
    ),
    (
        "lib.rs",
        "pub fn parse() {\n    \"parse\";\n    parse()\n}\n",
    ),
    ("notes.md", "parse\n"),
];

#[test]
fn exp_perf_001_the_rows_of_a_file_are_the_places_that_the_parser_finds() {
    let project = Indexed::new(&SPELLINGS);
    let names = project.names();
    for name in [
        "parse", "#parse", "file", "ﬁle", "default", "grüße", "other",
    ] {
        assert!(names.contains(name), "{name}");
    }
    assert_eq!(
        project.differences(&one_by_one(names)),
        Vec::<String>::new()
    );
}

#[test]
fn exp_perf_001_the_rows_of_the_labelled_cases_are_the_places_that_the_parser_finds() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cases = cases.join("../zexplore-syntax/tests/data/review-cases");
    let mut roots: Vec<PathBuf> = fs::read_dir(cases)
        .unwrap()
        .map(|case| case.unwrap().path().join("files"))
        .collect();
    roots.sort();
    assert!(roots.len() > 100);
    for root in roots {
        let project = Indexed::at(&root, Indexed::folder());
        let asked = one_by_one(project.names());
        assert_eq!(
            project.differences(&asked),
            Vec::<String>::new(),
            "{}",
            root.display()
        );
    }
}

#[test]
fn exp_perf_001_a_missing_or_wrong_row_is_seen() {
    let files = [(
        "config.py",
        "def parse(text):\n    return text\n\nparse(1)\n",
    )];
    for plant in [
        "DELETE FROM written WHERE name = (SELECT min(name) FROM written)",
        // The first place of each row as another kind of place.
        "UPDATE written SET places = CAST(substr(places, 1, 2) || X'09' || substr(places, 4)
         AS BLOB)",
    ] {
        let project = Indexed::new(&files);
        let asked = one_by_one(project.names());
        assert_eq!(project.differences(&asked), Vec::<String>::new());
        let entries = fs::read_dir(&project.updater.index).unwrap();
        let mut entries = entries.map(|entry| entry.unwrap().path());
        let database = entries.find(|path| path.extension().is_some_and(|e| e == "db"));
        let db = rusqlite::Connection::open(database.unwrap()).unwrap();
        assert!(db.execute(plant, []).unwrap() > 0, "{plant}");
        drop(db);
        assert_ne!(project.differences(&asked), Vec::<String>::new(), "{plant}");
    }
}

/// For whole repositories, which take too long for every run. Set `ZEXPLORE_ROWS_ROOTS` to their
/// folders, separated as in `PATH`, and run in release. The names are asked in 32 groups, and each
/// with a character outside ASCII alone as well.
#[test]
#[ignore = "takes whole repositories, which are not part of this one"]
fn exp_perf_001_the_rows_of_whole_repositories_are_the_places_that_the_parser_finds() {
    let roots = std::env::var_os("ZEXPLORE_ROWS_ROOTS").expect("ZEXPLORE_ROWS_ROOTS");
    for root in std::env::split_paths(&roots) {
        let project = Indexed::at(&root, Indexed::folder());
        let names = project.names();
        let mut asked = vec![BTreeSet::new(); 32];
        for (n, name) in names.iter().enumerate() {
            asked[n % 32].insert(name.clone());
        }
        let other = names.iter().filter(|name| !name.is_ascii()).cloned();
        asked.extend(one_by_one(other.collect()));
        let differences = project.differences(&asked);
        println!(
            "{}: {} code files, {} names, {} questions, {} differences",
            root.display(),
            project.code().len(),
            names.len(),
            asked.len(),
            differences.len()
        );
        assert!(
            differences.is_empty(),
            "{:#?}",
            &differences[..differences.len().min(5)]
        );
    }
}
