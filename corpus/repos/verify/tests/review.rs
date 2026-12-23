//! EXP-ACC-001, EXP-ACC-002 and EXP-ACC-005: faults that a review found in
//! the accuracy sample, each on a synthetic repository.

mod sampling;

use sampling::{reported, Fixture};
use serde_json::{json, Value};

const LIB: &str = "def parse(x): return x\ndef parse_config(x): return parse(x)\n";

/// Every marked text on a sheet.
fn marks(sheet: &str) -> Vec<String> {
    let after = sheet.split(">>").skip(1);
    after
        .map(|rest| rest.split("<<").next().unwrap().to_string())
        .collect()
}

/// Settles every name as `role` and every line as `none`.
fn settle(f: &Fixture, role: &str) {
    let numbers = f.numbers("units-1");
    let label = |place: &str| match place.matches(':').count() {
        1 => "none",
        _ => role,
    };
    let lines = numbers.iter().map(|(p, n)| format!("{n} {}\n", label(p)));
    f.put("settled.txt", &lines.collect::<String>());
}

#[test]
fn exp_acc_001_a_site_in_a_string_or_comment_does_not_stand_out() {
    let app = "from lib import parse\n# parse it, then parse_config\nx = f\"{parse(1)}\"\ny = \"parse later\"\n";
    let f = Fixture::with(
        "marks",
        false,
        &[("lib.py", LIB.as_bytes()), ("app.py", app.as_bytes())],
    );
    f.batches(json!([{"pairs": 385, "names": 99, "lines": 9}]));
    f.put(
        "reported.jsonl",
        &[
            reported(("app.py", 2, 3), ("lib.py", 1, 5), false),
            reported(("app.py", 3, 8), ("lib.py", 1, 5), false),
            // The middle of a word, where no name starts.
            reported(("app.py", 1, 7), ("lib.py", 1, 5), false),
        ]
        .concat(),
    );
    f.ok(&["units"]);
    let sheet = f.get("sheets/units-1.txt");
    assert!(marks(&sheet).iter().all(|mark| !mark.is_empty()), "{sheet}");
    assert!(sheet.contains("# >>parse<< it"), "{sheet}");
    assert!(!sheet.contains("app.py:1:7 "), "{sheet}");
    // Without any engine output, the list has names in f-strings and some
    // words from comments and strings too.
    f.put("reported.jsonl", "");
    f.ok(&["units"]);
    let sheet = f.get("sheets/units-1.txt");
    assert!(sheet.contains("app.py:3:8 parse\n"), "{sheet}");
    let outside = ["app.py:2:", "app.py:4:6", "app.py:4:12"];
    let outside = outside.iter().any(|place| {
        let heads = sheet.lines().filter(|line| !line.starts_with(' '));
        heads
            .into_iter()
            .any(|line| line.contains(place) && line.matches(':').count() == 2)
    });
    assert!(outside, "{sheet}");
}

#[test]
fn exp_acc_001_a_place_in_a_string_needs_no_column() {
    let app = "from lib import parse\nx = f\"{parse(1)}\"\ny = \"parse\"\n";
    let f = Fixture::with(
        "strings",
        true,
        &[("lib.py", LIB.as_bytes()), ("app.py", app.as_bytes())],
    );
    f.batches(json!([{"pairs": 0, "names": 99, "lines": 0}]));
    f.ok(&["units"]);
    let numbers = f.numbers("units-1");
    settle(&f, "local");
    let unit = &numbers["app.py:2:8"];
    let text = f.get("settled.txt").replace(
        &format!("\n{unit} local\n"),
        &format!("\n{unit} calls app.py:3 syntax\n"),
    );
    f.put("settled.txt", &text);
    f.ok(&["check", "settled"]);
}

#[test]
fn exp_acc_001_a_file_that_is_not_utf8_is_read_byte_for_byte() {
    // A Latin-1 e with an acute accent stands before the call on its line.
    let app = b"from lib import parse\nx = '\xe9'; parse(1)\n";
    let f = Fixture::with(
        "latin",
        false,
        &[("lib.py", LIB.as_bytes()), ("app.py", app)],
    );
    f.batches(json!([{"pairs": 385, "names": 99, "lines": 9}]));
    f.put(
        "reported.jsonl",
        &[
            reported(("app.py", 2, 10), ("lib.py", 1, 5), false),
            reported(("lib.py", 2, 29), ("app.py", 2, 10), false),
        ]
        .concat(),
    );
    f.ok(&["units"]);
    let numbers = f.numbers("units-1");
    let sheet = f.get("sheets/units-1.txt");
    assert!(numbers.contains_key("app.py:2:10"), "{sheet}");
    assert!(sheet.contains("x = '?'; >>parse<<(1)"), "{sheet}");
    settle(&f, "local");
    f.finish();
    let sealed = f.json("sealed.json");
    let draws = sealed["a"]["draws"].as_array().unwrap();
    assert!(
        draws.iter().all(|draw| draw["strict"]["wrong"].is_null()),
        "{draws:?}"
    );
    assert_eq!(sealed["not_utf8"], json!(["app.py"]));
}

#[test]
fn exp_acc_002_a_symbol_at_the_start_of_a_file_is_not_the_file() {
    let config = "parse = 1\nparse_config = 2\n";
    let app = "import config\nconfig\n";
    let files = [("config.py", config.as_bytes()), ("app.py", app.as_bytes())];
    let f = Fixture::with("module", false, &files);
    f.batches(json!([{"pairs": 385, "names": 99, "lines": 9}]));
    let module = reported(("app.py", 2, 1), ("config.py", 1, 1), true);
    let symbol = reported(("app.py", 2, 1), ("config.py", 1, 1), false);
    for order in [[&module, &symbol], [&symbol, &module]] {
        f.put("reported.jsonl", &format!("{}{}", order[0], order[1]));
        f.ok(&["units"]);
        settle(&f, "unmeasured");
        f.agree();
        let said = f.ok(&["next"]);
        assert!(
            said.starts_with("1 places are for explore-review only"),
            "{said}"
        );
    }
}

#[test]
fn exp_acc_005_what_the_copy_lacks_is_sealed_and_can_be_named() {
    let files = [
        ("lib.py", LIB.as_bytes()),
        ("glue.js", b"x\n".as_slice()),
        ("notes.txt", b"caf\xe9\n".as_slice()),
    ];
    let f = Fixture::linked("links", &files, "alias.py", "lib.py");
    f.batches(json!([{"pairs": 0, "names": 99, "lines": 9}]));
    f.put("reported.jsonl", "");
    f.ok(&["units"]);
    let numbers = f.numbers("units-1");
    settle(&f, "local");
    let line = &numbers["lib.py:1"];
    let text = f.get("settled.txt");
    let text = text.replace(
        &format!("{line} none\n"),
        &format!("{line} defines parse\n"),
    );
    f.put("settled.txt", &text);
    f.agree();
    f.ok(&["next"]);
    let uses = format!("{line} site lib.py:2 calls via alias.py\n{line} end\n");
    f.put("whole-first.txt", &uses);
    f.ok(&["check", "whole-first"]);
    f.finish();
    let sealed = f.json("sealed.json");
    let left_out = json!({"alias.py": "symlink", "glue.js": "file", "notes.txt": "not UTF-8"});
    assert_eq!(sealed["not_in_the_copy"], left_out);
}

/// Twelve functions, each with a name of its own and a call to itself.
fn many() -> String {
    let own = (0..12).map(|i| format!("def f{i}(): f{i}()\n"));
    own.collect()
}

/// Labels every unit of `many`, and gives the ten symbols of D in their order.
fn whole_sheet(f: &Fixture) -> Vec<usize> {
    f.batches(json!([{"pairs": 0, "names": 99, "lines": 99}]));
    f.put("reported.jsonl", "");
    f.ok(&["units"]);
    let numbers = f.numbers("units-1");
    let label = |place: &str| {
        let mut parts = place.split(':').skip(1);
        let line: usize = parts.next().unwrap().parse().unwrap();
        match parts.next() {
            None => format!("defines f{}:5", line - 1),
            Some("5") => "definition".to_string(),
            Some(_) => format!("calls m.py:{line}:5 syntax"),
        }
    };
    let lines = numbers.iter().map(|(p, n)| format!("{n} {}\n", label(p)));
    f.put("settled.txt", &lines.collect::<String>());
    f.agree();
    f.ok(&["next"]);
    let mut first: Vec<usize> = f
        .numbers("whole")
        .values()
        .map(|n| n.parse().unwrap())
        .collect();
    first.sort_unstable();
    assert_eq!(first.len(), 10);
    first
}

#[test]
fn exp_acc_005_another_declaration_makes_room_for_the_next_symbol() {
    let f = Fixture::with("same", false, &[("m.py", many().as_bytes())]);
    let first = whole_sheet(&f);
    let end = |unit: &usize| format!("{unit} end\n");

    // The first symbol is another declaration of the second one.
    let mut text = format!("{} same {}\n", first[0], first[1]);
    text.extend(first[1..].iter().map(end));
    f.put("whole-first.txt", &text);
    let said = f.run(&["check", "whole-first"]).unwrap_err();
    assert!(
        !said.contains("no entry") && said.contains("1 more"),
        "{said}"
    );
    let all = f.numbers("whole");
    assert_eq!(all.len(), 11);
    let next = all.values().map(|n| n.parse().unwrap()).max().unwrap();
    f.put("whole-first.txt", &(text + &end(&next)));
    assert_eq!(f.ok(&["check", "whole-first"]), "ok: 11 units");

    // The second labeller sees two symbols, so they answer both in full.
    let second = f.numbers("whole-second");
    assert_eq!(second.len(), 2);
    let own = second.values().map(|n| n.parse().unwrap());
    let answers: String = own.map(|n: usize| end(&n)).collect();
    f.put("whole-second.txt", &answers);
    assert_eq!(f.ok(&["check", "whole-second"]), "ok: 2 units");
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "whole"])).unwrap();
    // `same` stands for the answer of the unit that it names.
    assert_eq!(
        (&counts["labelled_twice"], &counts["agree"]),
        (&json!(2), &json!(2))
    );

    // If the second labeller finds a use, the readers see the answer that `same` stands for, and
    // not the word, because only the first labeller can write it.
    let use_in = |unit: usize| {
        let own = all.iter().find(|(_, n)| **n == unit.to_string());
        let line = own.unwrap().0.split(':').nth(1).unwrap();
        let name = format!("f{}", line.parse::<usize>().unwrap() - 1);
        let column = "def (): ".len() + name.len() + 1;
        format!("{unit} site m.py:{line}:{column} calls\n")
    };
    let use_of = use_in(first[0]);
    f.put("whole-second.txt", &format!("{use_of}{answers}"));
    let said = f.ok(&["compare", "whole"]);
    assert!(said.contains("\"differences\": 1"), "{said}");
    let sheet = f.get("sheets/whole-differences.txt");
    assert!(
        !sheet.contains("same") && sheet.contains("  or\n"),
        "{sheet}"
    );
    let shown = format!("    {}", end(&first[0]));
    assert_eq!(sheet.matches(&shown).count(), 2, "{sheet}");
    // Both readers agree with the first labeller, so `same` stays.
    let all = f.get("whole-first.txt");
    f.put("whole-settled.txt", &all);
    f.put("whole-reader-1.txt", &end(&first[0]));
    f.put("whole-reader-2.txt", &end(&first[0]));
    assert!(f.ok(&["next"]).starts_with("Everything is there"));
    // Written out it would count one symbol twice.
    let written_out = all.replace(
        &format!("{} same {}\n", first[0], first[1]),
        &end(&first[0]),
    );
    f.put("whole-settled.txt", &written_out);
    assert!(f.run(&["next"]).is_err());
    f.put("whole-settled.txt", &all);
    // If they do not, the answer must be there, so that both decisions count.
    f.put("whole-reader-2.txt", &format!("{use_of}{}", end(&first[0])));
    let refused = f.run(&["next"]).unwrap_err();
    assert!(
        refused.contains("not what the readers decided"),
        "{refused}"
    );
    // The symbol that had taken its place can stay in the file, and D still holds ten. The check
    // corrects the second answer. The third and the fourth change without a reason.
    let mut changed = written_out;
    for unit in &first[1..4] {
        changed = changed.replace(&end(unit), &(use_in(*unit) + &end(unit)));
    }
    f.put("whole-settled.txt", &changed);
    let said = f.ok(&["next"]);
    assert!(said.starts_with("Everything is there"), "{said}");
    f.ok(&["seal"]);
    let sealed = f.json("sealed.json");
    let asked = sealed["d"].as_array().unwrap();
    let units: Vec<u64> = asked.iter().map(|d| d["unit"].as_u64().unwrap()).collect();
    let expected: Vec<u64> = first.iter().map(|unit| *unit as u64).collect();
    assert_eq!(units, expected);
    assert_eq!(asked[0]["disputed"].as_array().unwrap().len(), 1);
    let counts = &sealed["agreement"]["whole"];
    assert_eq!(
        (&counts["check_corrected"], &counts["changed_elsewhere"]),
        (&json!(1), &json!(2))
    );
}

/// The first labeller was not sure of the answer that `same` stands for. The readers settle both,
/// and the doubt is no error.
#[test]
fn exp_acc_005_a_doubt_about_the_answer_that_same_names_is_settled_for_both() {
    let f = Fixture::with("doubt", false, &[("m.py", many().as_bytes())]);
    let first = whole_sheet(&f);
    let end = |unit: &usize| format!("{unit} end\n");
    let mut text = format!("{} same {}\n{} end unsure\n", first[0], first[1], first[1]);
    text.extend(first[2..].iter().map(end));
    f.put("whole-first.txt", &text);
    f.run(&["check", "whole-first"]).unwrap_err();
    let next = f
        .numbers("whole")
        .values()
        .map(|n| n.parse().unwrap())
        .max();
    f.put("whole-first.txt", &(text + &end(&next.unwrap())));
    f.ok(&["check", "whole-first"]);
    let second = f.numbers("whole-second");
    let answers = second.values().map(|n| end(&n.parse().unwrap()));
    f.put("whole-second.txt", &answers.collect::<String>());
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "whole"])).unwrap();
    // The second labeller has the first and the sixth symbol.
    assert_eq!(counts["differences"], 2);
    // Both readers find the use that both labellers missed. Only the second one was sure.
    let use_of = |unit: &usize| {
        let all = f.numbers("whole");
        let (place, _) = all.iter().find(|(_, n)| **n == unit.to_string()).unwrap();
        let line: usize = place.split(':').nth(1).unwrap().parse().unwrap();
        let column = format!("def f{}(): ", line - 1).len() + 1;
        format!("{unit} site m.py:{line}:{column} calls\n{}", end(unit))
    };
    for reader in ["whole-reader-1.txt", "whole-reader-2.txt"] {
        f.put(reader, &(use_of(&first[0]) + &use_of(&first[1])));
    }
    let said: Value = serde_json::from_str(&f.ok(&["compare", "whole-readers"])).unwrap();
    assert_eq!(
        (&said["first_was_wrong"], &said["second_was_wrong"]),
        (&json!(0), &json!(1)),
        "{said}"
    );
}
