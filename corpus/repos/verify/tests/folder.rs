//! EXP-ACC-005 and EXP-COV-003: the questions in a folder, from the engine's answers to the
//! sealed labels, on a synthetic repository.

mod sampling;

use sampling::Fixture;
use serde_json::{json, Value};

// `load_0` to `load_11` have a similar name each, `load_all_0` to `load_all_11`. In `pkg`, each
// `load_*` is called once by its similar name and once in another file. A call in `top.py` is
// outside the folder. `load_all_*` appears nowhere else.
const COUNT: usize = 12;

fn repository(name: &str) -> Fixture {
    let numbers = || 0..COUNT;
    let pairs =
        numbers().map(|i| format!("def load_{i}(): pass\ndef load_all_{i}(): load_{i}()\n"));
    let uses = numbers().map(|i| format!("from pkg.m import load_{i}\nload_{i}()\n"));
    let (pairs, uses): (String, String) = (pairs.collect(), uses.collect());
    let files = [
        ("pkg/m.py", pairs.as_str()),
        ("pkg/deep/use.py", uses.as_str()),
        ("pkg/notes.txt", "load_0\n"),
        ("pkgs/other.py", "load_0 = 1\n"),
        ("pkg/made/m.py", "def load_x(): pass\nload_x()\n"),
        (".gitattributes", "pkg/made/* linguist-generated\n"),
        ("top.py", uses.as_str()),
    ];
    let files = files.map(|(path, text)| (path, text.as_bytes()));
    Fixture::with(name, false, &files)
}

fn place(path: &str, line: usize, column: usize) -> Value {
    json!({"path": path, "line": line, "column": column})
}

/// What the engine said about one name that `pkg/m.py` defines. A complete answer to `load_*` lacks the import.
fn answer(name: &str, complete: bool) -> Value {
    let number: usize = name.rsplit('_').next().unwrap().parse().unwrap();
    let all = usize::from(name.contains("all"));
    let mut value = json!({"file": "pkg/m.py", "name": name, "operation": "references",
        "symbols": 1, "complete": complete});
    if complete {
        value["definition"] = place("pkg/m.py", number * 2 + 1 + all, 5);
        value["uses"] = json!([place("pkg/m.py", number * 2 + 2, 19 + number / 10)]);
    }
    value
}

fn put(f: &Fixture, answers: impl Iterator<Item = Value>) {
    let lines: String = answers.map(|line| format!("{line}\n")).collect();
    f.put("folders.jsonl", &lines);
}

/// The first `complete` answers about `load_*` are complete, and all about `load_all_*`.
fn asked(f: &Fixture, complete: usize) {
    let names = (0..COUNT).flat_map(|i| [format!("load_{i}"), format!("load_all_{i}")]);
    let of = |(at, name): (usize, String)| answer(&name, at % 2 == 1 || at / 2 < complete);
    put(f, names.enumerate().map(of));
}

/// The number of each question on a sheet, with the number in its name.
fn questions(f: &Fixture, sheet: &str) -> Vec<(usize, usize)> {
    let sheet = f.get(&format!("sheets/{sheet}.txt"));
    let heads = sheet.lines().filter(|line| !line.starts_with(' '));
    let read = |line: &str| {
        let (number, place) = line.split_once(' ').unwrap();
        let line: usize = place.split(':').nth(1).unwrap().parse().unwrap();
        assert!(place.starts_with("pkg/m.py:") && line % 2 == 1, "{place}");
        (number.parse().unwrap(), line / 2)
    };
    heads.map(read).collect()
}

/// Right answers to these questions, except where `other` gives another one.
fn answers(questions: &[(usize, usize)], other: &[(usize, &str)]) -> String {
    let own = |(number, i): &(usize, usize)| {
        if let Some((_, text)) = other.iter().find(|(n, _)| n == number) {
            return text.replace("N ", &format!("{number} "));
        }
        let (called, imported, used) = (i * 2 + 2, i * 2 + 1, i * 2 + 2);
        format!(
            "{number} site pkg/m.py:{called} calls\n\
             {number} site pkg/deep/use.py:{imported} imports\n\
             {number} site pkg/deep/use.py:{used} calls\n{number} end\n"
        )
    };
    questions.iter().map(own).collect()
}

/// Labels A, B and C, which are not the subject here, and leaves out D.
fn label_the_rest(f: &Fixture) {
    f.put("reported.jsonl", "");
    f.batches(json!([{"pairs": 0, "names": 1, "lines": 0}]));
    let mut draw = f.json("draw.json");
    draw["whole_left_out"] = json!("not the subject here");
    draw["batches"] = json!([{"pairs": 0, "names": 999, "lines": 999}]);
    f.put("draw.json", &draw.to_string());
    f.ok(&["units"]);
    let sheet = f.get("sheets/units-1.txt");
    let heads = sheet.lines().filter(|line| !line.starts_with(' '));
    let label = |head: &str| match head.strip_suffix(" (whole line)") {
        Some(head) => format!("{} none\n", head.split(' ').next().unwrap()),
        None => {
            let words: Vec<&str> = head.split(' ').collect();
            format!("{} {} external\n", words[0], words[2])
        }
    };
    f.put("settled.txt", &heads.map(label).collect::<String>());
    f.agree();
}

#[test]
fn exp_acc_005_folder_questions_come_from_complete_answers_that_are_a_test() {
    let f = repository("folder-draw");
    f.put("reported.jsonl", "");
    asked(&f, COUNT);
    let said = f.ok(&["folders"]);
    assert_eq!(
        said,
        "10 folder questions, 2 of them for the second labeller. See sheets/."
    );
    let drawn = questions(&f, "folder");
    assert_eq!(drawn.len(), 10);
    assert_eq!(
        questions(&f, "folder-second"),
        [drawn[0], drawn[5]],
        "the first and the sixth"
    );
    let sheet = f.get("sheets/folder.txt");
    assert_eq!(sheet.matches("every use in pkg/\n").count(), 10);
    // Neither the sheet nor the message may say what the engine claimed.
    assert!(!(said + &sheet).to_lowercase().contains("complete"));

    // The order depends on the seed, the file and the name, and not on the order of the file.
    let lines = f.get("folders.jsonl");
    let turned: Vec<&str> = lines.lines().rev().collect();
    f.put("folders.jsonl", &(turned.join("\n") + "\n"));
    f.ok(&["folders"]);
    assert_eq!(f.get("sheets/folder.txt"), sheet);

    // With 5 to 9, all are taken. A partial answer never is.
    asked(&f, 5);
    f.ok(&["folders"]);
    let mut names: Vec<usize> = questions(&f, "folder").iter().map(|q| q.1).collect();
    names.sort_unstable();
    assert_eq!(names, [0, 1, 2, 3, 4]);

    // With fewer, none is labelled, and the result says so.
    asked(&f, 4);
    let said = f.ok(&["folders"]);
    assert!(said.contains("4 of at least 5"), "{said}");
    label_the_rest(&f);
    f.ok(&["seal"]);
    let e = &f.json("sealed.json")["e"];
    assert_eq!(
        *e,
        json!({"asked": 24, "can_be_a_test": 12, "several_symbols": 0, "complete": 4, "left_out": 0, "answers": null,
            "agreement": null, "not_labelled": "not shown: too few complete answers"})
    );
}

/// The order was computed with `sha256sum`, not with this code.
#[test]
fn exp_acc_005_the_order_of_folder_questions_is_the_documented_one() {
    let f = repository("folder-order");
    f.put("reported.jsonl", "");
    asked(&f, COUNT);
    f.ok(&["folders"]);
    let names: Vec<usize> = questions(&f, "folder").iter().map(|q| q.1).collect();
    assert_eq!(names, ORDER);
}

const ORDER: [usize; 10] = [5, 1, 8, 4, 6, 9, 10, 7, 2, 3];

#[test]
fn exp_acc_005_what_the_engine_said_about_a_folder_is_checked() {
    let f = repository("folder-faults");
    f.put("reported.jsonl", "");
    let good = || (0..COUNT).map(|i| answer(&format!("load_{i}"), true));
    let changed = |key: &str, to: Value| {
        let mut line = answer("load_0", true);
        line[key] = to;
        line
    };
    for bad in [
        // A question about definitions, and one without its uses.
        changed("operation", json!("definitions")),
        changed("uses", Value::Null),
        changed("uses", json!([{"path": "pkg/m.py"}])),
        changed("definition", Value::Null),
        // The answer is about a symbol of another file, about two symbols, or does not say.
        changed("definition", place("pkg/deep/use.py", 1, 19)),
        changed("symbols", json!(2)),
        changed("symbols", Value::Null),
        // No file, and one at the top, which has no folder.
        changed("file", json!("")),
        changed("file", json!("top.py")),
        // The same question twice.
        answer("load_1", false),
    ] {
        put(&f, good().skip(1).chain([bad.clone()]));
        let refused = f.run(&["folders"]).unwrap_err();
        assert_eq!(
            refused, "folders.jsonl: line 12: not a valid entry",
            "{bad}"
        );
    }
    // A name that is not at the place cannot be labelled. The question is left out and counted.
    let moved = changed("definition", place("pkg/m.py", 3, 5));
    // So is a symbol in a generated file, because the plan draws from no such file.
    let generated = json!({"file": "pkg/made/m.py", "name": "load_x",
        "operation": "references", "symbols": 1, "complete": true, "definition": place("pkg/made/m.py", 1, 5),
        "uses": [place("pkg/made/m.py", 2, 1)]});
    // The same name in another file of the folder is a question of its own, here with a partial answer. A file
    // that defines the name twice never gets a complete one, and is counted.
    let mut other = answer("load_1", false);
    other["file"] = json!("pkg/n.py");
    let mut twice = answer("load_2", false);
    (twice["file"], twice["symbols"]) = (json!("pkg/deep/use.py"), json!(2));
    put(&f, good().skip(1).chain([moved, generated, other, twice]));
    label_the_rest(&f);
    f.ok(&["folders"]);
    let drawn = questions(&f, "folder");
    assert!(drawn.iter().all(|(_, i)| *i != 0));
    f.put("folder-first.txt", &answers(&drawn, &[]));
    let twice = questions(&f, "folder-second");
    f.put("folder-second.txt", &answers(&twice, &[]));
    // Of the answers that only the first labeller gave, the first one is checked. A change there
    // is a correction, and one elsewhere has no reason and must leave a trace.
    let single: Vec<_> = drawn.iter().filter(|q| !twice.contains(q)).collect();
    let changed = [(single[0].0, "N none\n"), (single[1].0, "N none\n")];
    f.put("folder-settled.txt", &answers(&drawn, &changed));
    f.ok(&["seal"]);
    let e = &f.json("sealed.json")["e"];
    let counts = &e["agreement"];
    assert_eq!(
        (&counts["check_corrected"], &counts["changed_elsewhere"]),
        (&json!(1), &json!(1))
    );
    assert_eq!((&e["complete"], &e["left_out"]), (&json!(11), &json!(2)));
    assert_eq!(
        (&e["asked"], &e["can_be_a_test"], &e["several_symbols"]),
        (&json!(15), &json!(15), &json!(1))
    );
}

#[test]
fn exp_acc_005_folder_answers_from_two_labellers_to_the_sealed_file() {
    let f = repository("folder-labels");
    asked(&f, COUNT);
    label_the_rest(&f);
    // They come after the other samples and are never left out.
    let said = f.ok(&["next"]);
    assert_eq!(
        said,
        "Answers in a folder are needed, see sheets/folder.txt."
    );
    assert!(f.run(&["seal"]).unwrap_err().contains("still missing"));
    let drawn = questions(&f, "folder");
    let twice = questions(&f, "folder-second");
    let (shared, alone) = (twice[0], drawn[1]);

    // A use outside the folder is no answer, also in a folder with a similar name.
    for outside in ["top.py:2 calls", "pkgs/other.py:1 references"] {
        let zero = drawn.iter().find(|(_, i)| *i == 0).unwrap_or(&drawn[0]);
        let entry = match outside {
            "top.py:2 calls" => format!("N site top.py:{} calls\nN end\n", zero.1 * 2 + 2),
            _ => "N site pkgs/other.py:1 load_0 references\nN end\n".to_string(),
        };
        f.put("folder-first.txt", &answers(&drawn, &[(zero.0, &entry)]));
        let refused = f.run(&["check", "folder-first"]).unwrap_err();
        let expected = format!("folder-first.txt:\n  unit {}: not in the folder", zero.0);
        assert_eq!(refused, expected);
    }
    // Nobody sees the other questions as the same symbol.
    f.put("folder-first.txt", &answers(&drawn, &[(2, "N same 1\n")]));
    assert!(f.run(&["check", "folder-first"]).is_err());

    // An entry for a question that was not asked.
    let extra = answers(&drawn, &[]) + "11 end\n";
    f.put("folder-first.txt", &extra);
    let refused = f.run(&["check", "folder-first"]).unwrap_err();
    assert_eq!(refused, "folder-first.txt:\n  unit 11: not a valid entry");

    // The second labeller misses the import, and the first is unsure of another one.
    let first = answers(&drawn, &[(alone.0, "N end unsure # which file\n")]);
    f.put("folder-first.txt", &first);
    let short = format!("N site pkg/m.py:{} calls\nN end\n", shared.1 * 2 + 2);
    f.put("folder-second.txt", &answers(&twice, &[(shared.0, &short)]));
    assert_eq!(f.ok(&["check", "folder-first"]), "ok: 10 units");
    assert_eq!(f.ok(&["check", "folder-second"]), "ok: 2 units");
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "folder"])).unwrap();
    let expected = json!({"labelled_twice": 2, "agree": 1, "differences": 2, "checked": 1,
        "first_unsure": 1, "second_unsure": 0});
    assert_eq!(counts, expected);
    let sheet = f.get("sheets/folder-differences.txt");
    assert_eq!(sheet.matches("  or\n").count(), 1, "{sheet}");
    assert!(
        sheet.contains("which file") && !sheet.contains("first"),
        "{sheet}"
    );
    assert_eq!(questions(&f, "folder-differences"), [shared, alone]);
    assert_eq!(questions(&f, "folder-check").len(), 1);

    // What a labeller was not sure of is no error, even if the readers agree on another answer.
    for reader in ["folder-reader-1.txt", "folder-reader-2.txt"] {
        f.put(reader, &answers(&[shared, alone], &[]));
    }
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "folder-readers"])).unwrap();
    let expected = json!({"differences": 2, "readers_agree": 2, "readers_disagree": 0,
        "first_was_wrong": 0, "second_was_wrong": 1});
    assert_eq!(counts, expected);
    std::fs::remove_file(f.folder().join("folder-reader-1.txt")).unwrap();

    // Nothing goes on without the readers. They agree on one, and not on the other.
    f.put("folder-settled.txt", &answers(&drawn, &[]));
    assert!(f
        .run(&["next"])
        .unwrap_err()
        .starts_with("folder-reader-1.txt"));
    let own = answers(&[shared, alone], &[]);
    f.put("folder-reader-1.txt", &own);
    f.put(
        "folder-reader-2.txt",
        &answers(&[shared, alone], &[(alone.0, "N none\n")]),
    );
    let digest = zexplore_corpus::hex(own.as_bytes());
    assert_eq!(
        f.ok(&["check", "folder-reader-1"]),
        format!("ok: 2 units, {digest}")
    );
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "folder-readers"])).unwrap();
    let expected = json!({"differences": 2, "readers_agree": 1, "readers_disagree": 1,
        "first_was_wrong": 0, "second_was_wrong": 1});
    assert_eq!(counts, expected);
    // A reader cannot be unsure, and the settled answers are those of the first reader.
    let unsure = answers(&[shared, alone], &[(alone.0, "N end unsure\n")]);
    f.put("folder-reader-2.txt", &unsure);
    assert!(f.run(&["check", "folder-reader-2"]).is_err());
    f.put(
        "folder-reader-2.txt",
        &answers(&[shared, alone], &[(alone.0, "N none\n")]),
    );
    f.put(
        "folder-settled.txt",
        &answers(&drawn, &[(shared.0, &short)]),
    );
    let refused = f.run(&["next"]).unwrap_err();
    assert!(
        refused.contains("not what the readers decided"),
        "{refused}"
    );
    f.put("folder-settled.txt", &answers(&drawn, &[]));

    f.ok(&["seal"]);
    let sealed = f.json("sealed.json");
    let e = &sealed["e"];
    assert_eq!(
        (&e["asked"], &e["can_be_a_test"], &e["complete"]),
        (&json!(24), &json!(12), &json!(12))
    );
    assert_eq!(e["agreement"]["readers"], counts);
    // What the readers decided is no change without a reason.
    assert_eq!(e["agreement"]["check_corrected"], 0);
    assert_eq!(e["agreement"]["changed_elsewhere"], 0);
    let answers = e["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 10);
    for (answer, (number, i)) in answers.iter().zip(&drawn) {
        let line = i * 2 + 1;
        assert_eq!(answer["name"], json!(format!("load_{i}")));
        assert_eq!(answer["symbol"], place("pkg/m.py", line, 5));
        // The generated one is among them, `pkgs/other.py` and the text file are not.
        assert_eq!(answer["files"], json!(3));
        assert_eq!(
            answer["reported"],
            json!([place("pkg/m.py", line + 1, 19 + i / 10)])
        );
        assert_eq!(answer["uses"].as_array().unwrap().len(), 3);
        let disputed = answer.get("disputed");
        assert_eq!(disputed, (*number == alone.0).then_some(&Value::Null));
    }

    // Scored, every one of them left out the import and the call in the other file.
    f.engine("", "");
    let twin = f.twin();
    let twin = twin.to_str().unwrap();
    let score = |which: &str, reading: &str| {
        let report: Value = serde_json::from_str(&f.ok(&["score", twin])).unwrap();
        let own = &report[which]["e"]["readings"][reading]["repositories"];
        own[0]["left_something_out"].clone()
    };
    assert_eq!(score("result", "strict"), 10);
    assert_eq!(score("result", "reader_2"), 9);
    // The check after scoring finds that one label was wrong.
    let (number, i) = drawn[2];
    let short = format!("{number} site pkg/m.py:{} calls\n{number} end\n", i * 2 + 2);
    f.put("folder-corrected.txt", &short);
    assert_eq!(score("result_after_corrections", "strict"), 9);
}

/// No Rust answer is complete, so there is nothing to ask.
#[test]
fn exp_acc_005_rust_has_no_folder_questions() {
    let f = Fixture::with("folder-rust", false, &[("a/m.rs", b"fn load() {}\n")]);
    f.language("rust");
    f.put("reported.jsonl", "");
    let refused = f.run(&["folders"]).unwrap_err();
    assert!(refused.contains("no questions in a folder"), "{refused}");
}
