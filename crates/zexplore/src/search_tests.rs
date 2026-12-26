//! Text searches, and what a search for the name says about files in no supported language.
use super::*;
use crate::text::LARGEST;

/// `path:line:column`, for every match.
fn matches(result: &QueryResult) -> Vec<String> {
    let Some(Answer::Search { matches }) = &result.answer else {
        panic!("not a search")
    };
    let show = |m: &TextMatch| {
        assert_eq!(
            (m.citation.lines.first, m.citation.lines.last),
            (m.at.line, m.at.line)
        );
        format!("{}:{}:{}", m.citation.path, m.at.line, m.at.column)
    };
    matches.iter().map(show).collect()
}
fn skipped(result: &QueryResult) -> Vec<String> {
    let paths = gaps(result).iter().find_map(|gap| match gap {
        Gap::SkippedFiles { paths, .. } => Some(paths.clone()),
        _ => None,
    });
    paths.unwrap_or_default()
}

/// EXP-COV-002, EXP-COV-003: a search needs no parser, so files that keep the other answers from
/// being complete do not count here.
#[test]
fn exp_cov_003_a_search_reads_every_text_file() {
    let project = Project::new(
        "search",
        &[
            ("b.py", "# TODO TODO\r\ndef broken(:\n"),
            ("a/run.sh", "x\n  TODO"),
            ("a.rs", "make!(TODO);\n"),
            ("a-b.toml", "todo = 1\n"),
            ("notes.md", "a TODOLIST\n"),
        ],
        &[],
    );
    let found = project.ask(search("TODO"));
    assert_eq!(
        matches(&found),
        [
            "a.rs:1:7",
            "a/run.sh:2:3",
            "b.py:1:3",
            "b.py:1:8",
            "notes.md:1:3"
        ]
    );
    assert_eq!(found.status, Status::Complete);
    let absent = project.ask(search("TODO:"));
    let completeness = absent.completeness.as_ref().unwrap();
    assert_eq!(completeness.empty, Some(Empty::Verified));
    assert!(absent.notes.is_empty());
    // A pattern is only text.
    assert_eq!(project.ask(search("T.DO")).status, Status::Complete);
    assert!(matches(&project.ask(search("T.DO"))).is_empty());

    let narrow = with(search("TODO"), "scope", json!(["a", "typo"]));
    let narrow = project.ask(narrow);
    assert_eq!(matches(&narrow), ["a/run.sh:2:3"]);
    assert_eq!(skipped(&narrow), ["typo"]);
}

/// EXP-COV-002: text that could not be searched is named. A binary file is not text.
#[test]
fn exp_cov_002_a_search_names_text_that_it_cannot_read() {
    let project = Project::empty("encodings");
    project.write("latin.txt", b"caf\xe9 name\n");
    project.write("wide.txt", b"\xff\xfen\0a\0m\0e\0");
    project.write("binary.bin", b"\0name\n");
    project.write("zero.py", b"x = '\0name'\n");
    let mut large = vec![b'\n'; LARGEST as usize - 4];
    large.extend(b"name");
    project.write("allowed.txt", &large);
    large.push(b'\n');
    project.write("large.txt", &large);
    project.index(&[]);
    let found = project.ask(search("name"));
    let last = format!("allowed.txt:{}:1", LARGEST - 3);
    assert_eq!(matches(&found), [&last, "latin.txt:1:6", "zero.py:1:7"]);
    assert_eq!(skipped(&found), ["large.txt", "wide.txt"]);
    let accented = project.ask(search("caf\u{e9}"));
    assert_eq!(skipped(&accented), ["large.txt", "latin.txt", "wide.txt"]);
    assert_eq!(codes(&accented), ["skipped_files"]);
}

/// EXP-RES-004: the first matches in the order of the answer, and a reason only if there are more.
#[test]
fn exp_res_004_limits_of_a_search() {
    let many: Vec<(String, String)> = (0..100)
        .map(|i| (format!("f{i:02}.txt"), "x x\n".into()))
        .collect();
    let files: Vec<(&str, &str)> = many.iter().map(|(p, t)| (&p[..], &t[..])).collect();
    let project = Project::new("search-limits", &files, &[]);
    let limited = |limits| project.ask(with(search("x"), "limits", limits));
    let three = limited(json!({"results": 3}));
    assert_eq!(
        matches(&three),
        ["f00.txt:1:1", "f00.txt:1:3", "f01.txt:1:1"]
    );
    assert_eq!(gaps(&three), [limit("results")]);
    assert_eq!(gaps(&limited(json!({"results": 0}))), [limit("results")]);
    let all = limited(json!({"results": 200}));
    assert_eq!((matches(&all).len(), all.status), (200, Status::Complete));
    let late = limited(json!({"wall_ms": 0}));
    // EXP-FRESH-004: the check of the files stopped as well, so no list of changed ones is complete.
    let unknown = Gap::StaleFiles {
        paths: vec![],
        list_complete: false,
        total: None,
    };
    assert_eq!(
        (matches(&late).len(), gaps(&late)),
        (0, &[unknown, limit("wall_ms")][..])
    );
}

/// EXP-FRESH-004: nothing comes from a file that changed before the search or during it.
#[test]
fn exp_fresh_004_a_search_leaves_out_changed_files() {
    let project = two_parsers("search-stale");
    project.write("legacy.py", "parse_config\n");
    let request = project.accepted(search("def parse_config"));
    let edit = || project.write("main.py", "def parse_config\n");
    let answered = project.engine.run(&request, Instant::now(), edit);
    let (snapshot, answer, gaps) = answered.ok().unwrap();
    let Answer::Search { matches } = answer else {
        unreachable!()
    };
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].citation.path, "config.py");
    let stale = Gap::StaleFiles {
        paths: vec!["legacy.py".into(), "main.py".into()],
        list_complete: false,
        total: None,
    };
    assert_eq!(gaps, [stale]);
    assert_eq!(snapshot.unwrap().content_state, ContentState::Unknown);
}

/// EXP-DET-001: the order in which files and edges were indexed changes nothing.
#[test]
fn exp_det_001_the_order_of_indexing_changes_no_answer() {
    let answers = [false, true].map(|reversed| {
        let mut project = Project::empty(&format!("order-{reversed}"));
        project.reversed = reversed;
        for (path, text) in [
            ("config.py", CONFIG),
            ("legacy.py", LEGACY),
            ("main.py", MAIN),
        ] {
            project.write(path, text);
        }
        project.write("b.py", "eval(x)\neval(y)\n");
        project.write("a.sh", "parse_config\n");
        project.write("b.sh", "parse_config\n");
        project.write("a.toml", "a = 'parse_config'\n");
        project.write("b.toml", "a = 'parse_config'\n");
        let eval = |line| {
            edge(
                "calls",
                "b.py#",
                ("b.py", line, 1, "eval"),
                unknown("evaluated_code"),
            )
        };
        project.index(&[&uses()[..], &[eval(1), eval(2)]].concat());
        let requests = [
            definitions("parse_config"),
            references("parse_config"),
            in_file("parse_config", "config.py"),
            search("parse_config"),
        ];
        requests.map(|request| {
            let result = project.ask(request);
            let answer = serde_json::to_string(&(&result.answer, &result.completeness)).unwrap();
            (answer, result.snapshot.unwrap().digest)
        })
    });
    assert_eq!(answers[0], answers[1]);
}

/// EXP-EVD-001: the matches agree with a plain search that shares no code with the engine.
#[test]
fn exp_evd_001_a_search_agrees_with_a_plain_one() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let project = Project::empty("search-corpus");
    for part in ["one", "two"] {
        copy(&corpus, &project.engine.worktree.root.join(part), false);
    }
    project.index(&[]);
    fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => walk(&path, files),
                false => files.push(path),
            }
        }
    }
    let root = &project.engine.worktree.root;
    let mut files = vec![];
    walk(root, &mut files);
    let named = files.into_iter().map(|file| {
        let path = file
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        (path, fs::read_to_string(file).unwrap())
    });
    let mut files: Vec<_> = named.collect();
    files.sort();
    assert!(files.len() > 64, "{} files use one thread", files.len());
    for text in ["parse_config", "e", "\"", "  ", "\u{e9}", "absent from all"] {
        let mut expected = vec![];
        for (path, content) in &files {
            for (i, line) in content.split('\n').enumerate() {
                let found = line.match_indices(text);
                expected.extend(found.map(|(at, _)| format!("{path}:{}:{}", i + 1, at + 1)));
            }
        }
        let result = project.ask(search(text));
        assert_eq!(matches(&result), expected, "{text}");
        assert_eq!(result.status, Status::Complete, "{text}");
    }
}

/// EXP-COV-002: the reason says which unsupported files have the name, and counts all of them.
#[test]
fn exp_cov_002_unsupported_files_are_searched_for_the_name() {
    let project = two_parsers("unsupported");
    for i in 0..LISTED {
        project.write(&format!("a{i:02}.sh"), "parse_configs\n");
    }
    project.write("b.sh", "run parse_config\n");
    project.write("c.sh", "load\n");
    project.write("wide.sh", b"\xff\xfep\0");
    project.write("other/d.sh", "parse_config\n");
    let renamed = edge(
        "imports",
        "main.py#",
        ("main.py", 1, 20, "parse_config"),
        with(exact("config.py#parse_config"), "alias", json!("load")),
    );
    project.index(&[renamed]);
    let unsupported = |request| {
        let paths = [
            "config.py",
            "legacy.py",
            "main.py",
            "wide.sh",
            "a00.sh",
            "b.sh",
            "c.sh",
        ];
        let more = (1..LISTED).map(|i| format!("a{i:02}.sh"));
        let paths: Vec<String> = paths.map(String::from).into_iter().chain(more).collect();
        let result = project.ask(with(request, "scope", json!(paths)));
        let gap = gaps(&result).iter().find_map(|gap| match gap {
            Gap::UnsupportedFiles {
                files,
                total,
                with_name,
                without_name,
                not_searched,
            } => Some((
                files.clone(),
                [*total, *with_name, *without_name, *not_searched],
            )),
            _ => None,
        });
        let (files, counts) = gap.unwrap();
        assert_eq!(files.len(), LISTED);
        let found = |f: &&UnsupportedFile| f.name_found_as_text == Some(true);
        let found: Vec<String> = files
            .iter()
            .take_while(found)
            .map(|f| f.path.clone())
            .collect();
        (found, counts)
    };
    let all = LISTED as u64 + 3;
    let (found, counts) = unsupported(definitions("parse_config"));
    assert_eq!((found, counts), (vec!["b.sh".into()], [all, 1, all - 2, 1]));
    // A use may have the name that an import gave the symbol.
    let (found, counts) = unsupported(in_file("parse_config", "config.py"));
    let both = vec!["b.sh".into(), "c.sh".into()];
    assert_eq!((found, counts), (both, [all, 2, all - 3, 1]));
    // Without such a symbol there is only the name in the request.
    let (found, counts) = unsupported(references("load"));
    assert_eq!((found, counts), (vec!["c.sh".into()], [all, 1, all - 2, 1]));
}

/// EXP-FRESH-004: the same for an unsupported file that changes after the comparison.
#[test]
fn exp_fresh_004_an_unsupported_file_that_changes_is_stale() {
    let project = two_parsers("unsupported-race");
    project.write("run.sh", "run\n");
    project.index(&uses());
    let request = project.accepted(in_file("parse_config", "config.py"));
    let edit = || project.write("run.sh", "parse_config\n");
    let answered = project.engine.run(&request, Instant::now(), edit);
    let (_, _, gaps) = answered.ok().unwrap();
    let stale = Gap::StaleFiles {
        paths: vec!["run.sh".into()],
        list_complete: false,
        total: None,
    };
    assert_eq!(gaps, [stale]);
}

/// Every file below a folder with its bytes and its time, without what Git keeps for itself.
fn tree(dir: &Path, into: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == ".git" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            tree(&entry.path(), into);
        } else {
            let modified = entry.metadata().unwrap().modified().unwrap();
            into.insert(entry.path(), (fs::read(entry.path()).unwrap(), modified));
        }
    }
}

/// EXP-PRIV-001: files that a build, an install or a test runner would run stay unused while the
/// updater and resolver index the repository, and while it is asked. Nothing in it is written.
#[test]
fn exp_priv_001_a_query_runs_and_writes_nothing() {
    let project = Project::empty("marker");
    // Each of the files below would make this one if it ran, from whatever folder.
    let marker = project.dir.join("ran");
    let at = marker.to_str().unwrap().replace('\\', "/");
    let build = format!("fn main() {{ std::fs::write(r\"{at}\", \"\").unwrap(); }}\n");
    let python = format!("open(r'{at}', 'w')\n");
    let package = format!("{{\"scripts\": {{\"prepare\": \"touch '{at}'\"}}}}\n");
    for (path, text) in [
        ("config.py", CONFIG),
        ("main.py", MAIN),
        ("build.rs", &build),
        (
            "Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.0.0\"\nbuild = \"build.rs\"\n",
        ),
        ("src/lib.rs", "pub fn lib() {}\n"),
        ("setup.py", &python),
        ("conftest.py", &python),
        ("package.json", &package),
        (
            "index.js",
            &format!("require(\"fs\").writeFileSync(\"{at}\", \"\");\n"),
        ),
    ] {
        project.write(path, text);
    }
    project.git(&["init", "-q"]);
    project.git(&["add", "."]);
    project.git(&["commit", "-qm", "one"]);
    let files = || {
        let mut files = BTreeMap::new();
        tree(&project.engine.worktree.root, &mut files);
        files
    };
    let before = files();
    assert_eq!(before.len(), 9);

    // The code among them was read and parsed, so this is not a run that left them aside.
    assert!(project.update().files_parsed >= 6);
    for (request, expected) in [
        (definitions("main"), "build.rs"),
        (references("parse_config"), "main.py"),
        (search("ran"), "package.json"),
    ] {
        let result = serde_json::to_value(project.ask(request)).unwrap();
        assert_ne!(result["status"], "failed", "{result}");
        assert!(result["answer"].to_string().contains(expected), "{result}");
    }
    assert!(!marker.exists(), "something ran");
    assert_eq!(files(), before);
}
