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
use unicode_normalization::UnicodeNormalization;
use zexplore_index::data::is_in_name;
use zexplore_index::store::Reader;
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Entry, Scope, Worktree};
use zexplore_syntax::facts::Language;
use zexplore_syntax::lang::{Grammar, extract};
use zexplore_syntax::written::{Written, default_exports, written};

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
                let kept = wanted.at(*grammar, bytes, spots);
                let parsed = in_order(written(*grammar, bytes, &is_name));
                if in_order(kept.clone()) != parsed {
                    differences.push(format!(
                        "{path}, {names:?}\nrows: {kept:?}\nparser: {parsed:?}"
                    ));
                }
            }
        }
        for (path, grammar, bytes) in &code {
            if view.file_facts(path).unwrap() != extract(*grammar, bytes) {
                differences.push(format!("{path}: other facts"));
            }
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

impl Indexed {
    /// The files in which the rows give a place for the name.
    fn found(&self, name: &str) -> BTreeSet<String> {
        let wanted = Wanted::new(&BTreeSet::from([name.to_owned()]));
        let mut reader = Reader::open(&self.updater.index, &self.updater.configuration()).unwrap();
        let rows = reader.view().unwrap().written(wanted.names()).unwrap();
        let code = self.code().into_iter();
        let found = code.filter(|(path, grammar, bytes)| {
            let spots = rows.get(path).map_or(&[][..], Vec::as_slice);
            !wanted.at(*grammar, bytes, spots).is_empty()
        });
        found.map(|(path, ..)| path).collect()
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
/// folders, separated as in `PATH`, and run in release. The names are asked in 32 groups, and those
/// with a character outside ASCII in 8 more, as each question parses each file.
#[test]
#[ignore = "takes whole repositories, which are not part of this one"]
fn exp_perf_001_the_rows_of_whole_repositories_are_the_places_that_the_parser_finds() {
    let roots = std::env::var_os("ZEXPLORE_ROWS_ROOTS").expect("ZEXPLORE_ROWS_ROOTS");
    for root in std::env::split_paths(&roots) {
        let project = Indexed::at(&root, Indexed::folder());
        let copy = edited(&project);
        let was: BTreeSet<_> = project.code().into_iter().map(|f| (f.0, f.2)).collect();
        let changed = copy.code().into_iter().map(|f| (f.0, f.2));
        let changed = changed.filter(|file| !was.contains(file)).count();
        assert!(changed > 0);
        // The words that the edits add too.
        let mut names = project.names();
        names.extend(copy.names());
        let mut asked = vec![BTreeSet::new(); 40];
        for (n, name) in names.iter().enumerate() {
            asked[n % 32].insert(name.clone());
        }
        // The others in smaller groups too: their lookup takes more keys than the name.
        for (n, name) in names.iter().filter(|name| !name.is_ascii()).enumerate() {
            asked[32 + n % 8].insert(name.clone());
        }
        // Four threads, each with its own connection: one is slow on a large repository.
        let compare = |project: &Indexed, what: &str| {
            let differences = std::thread::scope(|scope| {
                let threads: Vec<_> = asked
                    .chunks(asked.len().div_ceil(4))
                    .map(|part| scope.spawn(move || project.differences(part)))
                    .collect();
                let found = threads
                    .into_iter()
                    .flat_map(|thread| thread.join().unwrap());
                found.collect::<Vec<_>>()
            });
            println!(
                "{}, {what}: {} code files, {} names, {} questions, {} differences",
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
        };
        compare(&project, "clean build");
        println!(
            "{}: {changed} files changed or added by the edits",
            root.display()
        );
        compare(&copy, "after edits");
    }
}

/// A copy of the code files in which, three times, a tenth of them are changed, deleted or copied
/// to a new file at random, with an update after each time. The edits are the same in every run.
fn edited(project: &Indexed) -> Indexed {
    let own = Indexed::folder();
    let files = own.join("files");
    for (path, _, bytes) in project.code() {
        let path = files.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let copy = Indexed::at(&files, own);
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for round in 0..3 {
        let code = copy.code();
        for n in 0..(code.len() / 10).max(5) {
            let (path, grammar, bytes) = &code[below(code.len())];
            let at = files.join(path);
            // Deleted a moment ago.
            if !at.exists() {
                continue;
            }
            let added = match grammar.language() {
                Language::Python => "\nzx_new = 'zx_word.other \\x70arse'\n",
                Language::TypeScript => "\nconst zxNew = 'zx_word';\nexport default zxNew;\n",
                Language::Rust => "\nfn zx_new() { let zx_word = \"other\"; }\n",
            };
            match n % 5 {
                0 => fs::write(&at, [bytes, added.as_bytes()].concat()).unwrap(),
                1 => {
                    // This can leave a file that the parser finds errors in, as an edit can.
                    let mut lines: Vec<_> = bytes.split_inclusive(|b| *b == b'\n').collect();
                    let from = below(lines.len().max(1)).min(lines.len());
                    let to = lines.len().min(from + 1 + below(20));
                    lines.drain(from..to);
                    fs::write(&at, lines.concat()).unwrap();
                }
                2 => {
                    let others: Vec<_> = code.iter().filter(|file| file.1 == *grammar).collect();
                    fs::write(&at, &others[below(others.len())].2).unwrap();
                }
                3 => fs::remove_file(&at).unwrap(),
                _ => {
                    let name = at.file_name().unwrap().to_str().unwrap();
                    let new = at.with_file_name(format!("zx{round}_{n}_{name}"));
                    fs::write(new, bytes).unwrap();
                }
            }
        }
        copy.updater.update(Allowed::default()).unwrap();
    }
    copy
}

/// EXP-COV-003, ZEXP-153: a name is found however an escape spells it, beside any other escape, and
/// a longer word or a colour code is no name.
#[test]
fn exp_cov_003_a_name_spelled_with_escapes_is_found_through_the_rows() {
    let found = [
        ("parse", "py", r"x = '\x70arse'"),
        ("parse", "py", r"x = '\160arse'"),
        ("parse", "py", r"x = '\u0070arse'"),
        ("parse", "py", r"x = '\U00000070arse'"),
        ("parse", "py", r"x = '\N{LATIN SMALL LETTER P}arse'"),
        ("parse", "py", "x = 'pa\\\nrse'"),
        ("parse", "py", "# \\N{\nx = '\\x70arse'\n# }\n"),
        ("parse", "ts", r"const x = '\x70arse';"),
        ("parse", "ts", r"const x = '\u{70}arse';"),
        ("parse", "ts", r"const x = p\u0061rse;"),
        ("parse", "ts", r"const x = p\u{61}rse;"),
        ("parse", "ts", "// \\u{\nconst x = '\\x70arse';\n// }\n"),
        ("parse", "ts", r"const x = 'p\a\x72se';"),
        ("parse", "tsx", r"<a b=0\uff50arse"),
        // A letter outside ASCII may be only named, and `\N{..}` then says no more than that.
        (
            "café",
            "py",
            r"x = 'caf\N{LATIN SMALL LETTER E WITH ACUTE}'",
        ),
        ("α", "py", r"x = '\N{GREEK SMALL LETTER ALPHA}'"),
        ("α", "py", r"x = b'\N{BULLET}.é'"),
        ("pé", "py", r"x = '\uff50é#\160'"),
    ];
    let not_found = [
        ("parse", "py", r"x = '\x70arsed'"),
        ("parse", "py", r"x = '\x1b[31mred\x1b[0m'"),
        ("parse", "ts", r"const x = '\u001b[31mred';"),
    ];
    for (wanted, cases) in [(true, &found[..]), (false, &not_found[..])] {
        for (name, extension, text) in cases {
            let path = format!("x.{extension}");
            let project = Indexed::new(&[(&path, text)]);
            assert_eq!(!project.found(name).is_empty(), wanted, "{text:?}");
        }
    }
}

/// EXP-COV-003, ZEXP-153: where a character whose normal form is an ASCII letter, digit or `_`
/// spells that letter of a name that a string writes, the string is found under the name.
#[test]
fn exp_cov_003_a_letter_spelled_in_another_form_is_found_through_the_rows() {
    let outside = (0x80..=u32::from(char::MAX)).filter_map(char::from_u32);
    let spellings = outside.filter_map(|c| {
        let normal: String = std::iter::once(c).nfkc().collect();
        let mut letters = normal.chars();
        let (Some(letter), None) = (letters.next(), letters.next()) else {
            return None;
        };
        let is_part = letter.is_ascii_alphanumeric() || letter == '_';
        (is_in_name(c) && is_part).then_some((c, letter))
    });
    let spellings: Vec<(char, char)> = spellings.collect();
    assert!(spellings.len() > 900, "{}", spellings.len());
    let text: String = spellings
        .iter()
        .map(|(c, _)| format!("f(x, 'q\\U{:08x}q')\n", u32::from(*c)))
        .collect();
    let project = Indexed::new(&[("x.py", &text)]);
    let mut reader =
        Reader::open(&project.updater.index, &project.updater.configuration()).unwrap();
    let view = reader.view().unwrap();
    let letters: BTreeSet<char> = spellings.iter().map(|(_, letter)| *letter).collect();
    for letter in letters {
        let name = format!("q{letter}q");
        let wanted = Wanted::new(&BTreeSet::from([name.clone()]));
        let rows = view.written(wanted.names()).unwrap();
        let found = wanted.at(Grammar::Python, text.as_bytes(), &rows["x.py"]);
        let lines: BTreeSet<u32> = found.iter().map(|place| place.at.line).collect();
        for (n, (c, spelled)) in spellings.iter().enumerate() {
            if *spelled == letter {
                assert!(lines.contains(&(n as u32 + 1)), "{name}: {c:?}");
            }
        }
    }
}
