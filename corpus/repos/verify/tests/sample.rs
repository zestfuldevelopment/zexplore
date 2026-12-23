//! EXP-ACC-001 and EXP-ACC-005: the accuracy sample from the draw to the
//! sealed labels, on a synthetic repository.

mod sampling;

use sampling::{reported, Fixture};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

// `parse` and `parse_config` are deliberately similar. `parse` has three uses
// and two calls outside its file, `parse_config` is only used as `pc`.
const LIB: &str = "def parse(x): return x\ndef parse_config(x): return parse(x)\n";
const APP: &str =
    "from lib import parse, parse_config as pc\nimport lib\npc(parse(1))\nlib.parse(2)\n";

/// The label of every name and line in the two files. Every other unit is a
/// word that is no name, and gets `none`.
const LABELS: &[(&str, &str)] = &[
    ("lib.py:1:5", "definition"),
    ("lib.py:1:11", "local"),
    ("lib.py:1:22", "local"),
    ("lib.py:2:5", "definition"),
    ("lib.py:2:18", "local"),
    ("lib.py:2:29", "calls lib.py:1 syntax"),
    ("lib.py:2:35", "local"),
    ("app.py:1:6", "unmeasured"),
    ("app.py:1:17", "imports lib.py:1 syntax"),
    ("app.py:1:24", "imports lib.py:2 syntax"),
    ("app.py:1:40", "imports lib.py:2 parse_config syntax"),
    ("app.py:2:8", "unmeasured"),
    (
        "app.py:3:1",
        "calls lib.py:2 parse_config syntax # an alias",
    ),
    ("app.py:3:4", "calls lib.py:1 syntax"),
    ("app.py:4:1", "unmeasured"),
    ("app.py:4:5", "calls lib.py:1 syntax"),
    ("lib.py:1", "defines parse"),
    ("lib.py:2", "defines parse_config"),
    ("app.py:1", "none"),
    ("app.py:2", "none"),
    ("app.py:3", "none"),
    ("app.py:4", "none"),
];

/// Labels everything on these sheets, with some labels changed.
fn label(f: &Fixture, sheets: &[&str], changes: &[(&str, &str)]) -> String {
    let known: BTreeMap<&str, &str> = LABELS.iter().chain(changes).copied().collect();
    let mut out = String::new();
    for sheet in sheets {
        for (place, number) in f.numbers(sheet) {
            out += &format!(
                "{number} {}\n",
                known.get(place.as_str()).unwrap_or(&"none")
            );
        }
    }
    out
}

fn new(name: &str, trial: bool) -> Fixture {
    let files = [
        ("lib.py", LIB),
        ("app.py", APP),
        ("made.py", "from lib import parse\n"),
        ("glue.js", "parse()\n"),
        ("README.md", "parse\n"),
        (
            ".gitattributes",
            "made.py linguist-generated\napp.py -linguist-vendored\n",
        ),
    ];
    Fixture::with(
        name,
        trial,
        &files.map(|(path, text)| (path, text.as_bytes())),
    )
}

#[test]
fn exp_acc_001_from_the_draw_to_the_sealed_labels() {
    let f = new("whole", false);
    assert!(f.run(&["units"]).unwrap_err().starts_with("reported.jsonl"));
    f.put(
        "reported.jsonl",
        &[
            reported(("app.py", 3, 4), ("lib.py", 1, 5), false),
            // `pc` is `parse_config`, not `parse`.
            reported(("app.py", 3, 1), ("lib.py", 1, 5), false),
            // A module, then a local, then a symbol behind the name of a module.
            reported(("app.py", 2, 8), ("lib.py", 1, 1), true),
            reported(("app.py", 1, 6), ("lib.py", 1, 11), false),
            reported(("app.py", 4, 1), ("lib.py", 2, 5), false),
            // A place that does not exist, and a site in a generated file.
            reported(("app.py", 99, 1), ("lib.py", 1, 5), false),
            // The middle of a word, with a symbol and with a whole file as the target.
            reported(("app.py", 1, 2), ("lib.py", 1, 5), false),
            reported(("app.py", 1, 3), ("lib.py", 1, 1), true),
            reported(("made.py", 1, 17), ("lib.py", 1, 5), false),
        ]
        .concat(),
    );
    f.ok(&["units"]);
    let sheet = f.get("sheets/units-1.txt");
    assert!(!sheet.contains("made.py") && !sheet.contains("app.py:99"));
    let marked = "app.py:3:4\n    pc(>>parse<<(1))\n";
    assert!(sheet.contains(marked), "{sheet}");

    f.put("settled.txt", "1 calls gone.py:1 syntax\n");
    let message = f.run(&["next"]).unwrap_err();
    let faults = "settled.txt:\n  unit 1: no such place\n  unit 2: no entry\n";
    assert!(message.starts_with(faults), "{message}");

    // The engine's targets are looked at without their sites.
    f.put("settled.txt", &label(&f, &["units-1"], &[]));
    let said = f.ok(&["next"]);
    assert!(
        said.starts_with("2 places are for explore-review only"),
        "{said}"
    );
    assert!(said.contains("Labellers must not open that file"), "{said}");
    let targets = f.get("sheets/targets.txt");
    assert!(!targets.contains("app.py"), "{targets}");
    let heads: Vec<&str> = targets.lines().step_by(2).collect();
    assert!(heads.contains(&"lib.py:1:11") && heads.contains(&"lib.py:2:5"));
    let changed = label(&f, &["units-1"], &[("app.py:4:1", "external")]);
    f.put("settled.txt", &changed);
    let message = f.run(&["next"]).unwrap_err();
    assert!(message.contains("changed after it was fixed"), "{message}");
    f.put("settled.txt", &label(&f, &["units-1"], &[]));
    f.put(
        "targets.txt",
        "lib.py:1:11 nothing # a parameter\nlib.py:2:5 symbol\n",
    );

    // The repository runs out before the quotas are full, so all of it is drawn.
    let before = f.get("sheets/units-1.txt");
    assert!(f.ok(&["next"]).starts_with("More names are needed"));
    let mut draw = f.json("draw.json");
    let batches = draw["batches"].as_array_mut().unwrap();
    batches.push(json!({"pairs": 0, "names": 99, "lines": 99}));
    f.put("draw.json", &draw.to_string());
    f.ok(&["units"]);
    assert_eq!(before, f.get("sheets/units-1.txt"));
    let sheets = ["units-1", "units-2"];
    let all = label(&f, &sheets, &[]);
    let drawn: Vec<String> = sheets
        .iter()
        .flat_map(|s| f.numbers(s).into_keys())
        .collect();
    assert!(LABELS
        .iter()
        .all(|(place, _)| drawn.iter().any(|p| p == place)));
    f.put("settled.txt", &all);

    f.put("first.txt", &all);
    // The second labeller disagrees on whether one name is a symbol of the repository.
    let second = ["second-1", "second-2"];
    let numbers: Vec<_> = second.iter().flat_map(|sheet| f.numbers(sheet)).collect();
    let mut places = numbers.iter().map(|(place, _)| place);
    let place = places.find(|p| p.matches(':').count() == 2).unwrap();
    let known = LABELS.iter().find(|(at, _)| at == place);
    let measured =
        known.is_some_and(|(_, label)| label.contains("lib.py") || *label == "definition");
    let other = if measured { "external" } else { "definition" };
    f.put("second.txt", &label(&f, &second, &[(place, other)]));
    assert_eq!(
        f.ok(&["check", "second"]),
        format!("ok: {} units", numbers.len())
    );
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "units"])).unwrap();
    assert_eq!(counts["labelled_twice"], json!(numbers.len()));
    assert_eq!(counts["agree_on_kind"], json!(numbers.len() - 1));
    assert_eq!(counts["differences"], json!(1));
    // 20 in the first batch, and only a tenth of the second.
    assert_eq!(
        (&counts["check_asked_for"], &counts["checked"]),
        (&json!(21), &json!(21))
    );
    assert!(f.get("sheets/differences.txt").contains("  or\n"));

    // Whole answers. One use of `parse` is hidden behind the module.
    assert!(f.ok(&["next"]).starts_with("Whole answers"));
    let numbers = f.numbers("whole");
    let (parse, config) = (&numbers["lib.py:1:5"], &numbers["lib.py:2:5"]);
    let whole = format!(
        "{parse} site app.py:1 imports\n{parse} site app.py:3 calls\n{parse} site lib.py:2 calls\n\
         {parse} site app.py:4 calls via glue.js\n{parse} end\n\
         {config} site app.py:1:24 imports\n{config} site app.py:1 pc imports\n\
         {config} site app.py:3 pc calls\n{config} end\n"
    );
    let own = f.numbers("whole-second");
    let own = own.values().next().unwrap();
    let mine = |line: &&str| line.starts_with(&format!("{own} "));
    let again: String = whole
        .lines()
        .filter(mine)
        .map(|line| format!("{line}\n"))
        .collect();
    for (name, text) in [("first", &whole), ("second", &again), ("settled", &whole)] {
        f.put(&format!("whole-{name}.txt"), text);
        f.ok(&["check", &format!("whole-{name}")]);
    }
    assert!(f.ok(&["compare", "whole"]).contains("\"agree\": 1"));
    assert!(f.ok(&["next"]).starts_with("Everything is there"));

    let digest = f.ok(&["seal"]);
    let sealed = f.json("sealed.json");
    assert_eq!(
        digest,
        format!(
            "sealed.json {}",
            zexplore_corpus::hex(f.get("sealed.json").as_bytes())
        )
    );
    assert_eq!(sealed["generated_or_vendored"], json!(["made.py"]));
    assert_eq!(sealed["not_in_the_copy"], json!({"glue.js": "file"}));
    assert_eq!(
        (&sealed["reported_pairs"], &sealed["a"]["counted"]),
        (&json!(8), &json!(77))
    );
    assert_eq!(sealed["b"].as_array().unwrap().len(), 7);
    assert_eq!(sealed["c"].as_array().unwrap().len(), 2);
    let uses = sealed["d"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|d| d["uses"].as_array().unwrap());
    let via: Vec<&Value> = uses.filter(|u| u["via"] == "glue.js").collect();
    assert_eq!(via.len(), 1);
    let mut seen = BTreeMap::new();
    for draw in sealed["a"]["draws"].as_array().unwrap() {
        let site = &draw["site"];
        let key = format!("{}:{}", site["line"], site["column"]);
        seen.insert(
            key,
            (draw["counts"] == true, draw["wrong"].as_str().unwrap_or("")),
        );
    }
    let expected = [
        ("1:2", (true, "a site where no name starts")),
        ("1:3", (false, "")),
        ("1:6", (false, "")),
        ("2:8", (false, "")),
        ("3:1", (true, "")),
        ("3:4", (true, "")),
        ("4:1", (true, "a symbol that the name does not mean")),
        ("99:1", (true, "a place that does not exist")),
    ];
    assert_eq!(
        seen,
        expected.map(|(at, draw)| (at.to_string(), draw)).into()
    );
    assert!(f.run(&["seal"]).is_err());
}

#[test]
fn exp_acc_005_the_copy_holds_only_what_zexplore_can_read() {
    let f = new("copy", true);
    let dest = f.base.join("copy");
    let said = f.ok(&["copy", dest.to_str().unwrap()]);
    assert_eq!(said, "5 files copied. Left out:\n  glue.js (file)");
    assert!(dest.join("README.md").exists() && !dest.join("glue.js").exists());
}

#[test]
fn exp_acc_001_a_trial_has_no_quotas() {
    let f = new("trial", true);
    f.batches(json!([{"pairs": 0, "names": 10, "lines": 3}]));
    assert_eq!(
        f.ok(&["units"]),
        "14 units in 1 batches, 3 of them for the second labeller. See sheets/."
    );
    f.put("settled.txt", &label(&f, &["units-1"], &[]));
    assert!(f.ok(&["next"]).starts_with("Whole answers"));
    assert!(f.run(&["seal"]).is_err());
}

#[test]
fn exp_acc_001_what_is_reported_stays_out_of_messages() {
    let f = new("quiet", false);
    f.put("reported.jsonl", "{\"site\": \"secret.py\"}\n");
    let message = f.run(&["units"]).unwrap_err();
    assert_eq!(message, "reported.jsonl: line 1: not a valid entry");
    // Sealed files do not belong in a repository.
    let inside = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let refused = zexplore_corpus::sample::commands::run(&f.base, inside, &["units"]);
    assert!(refused.unwrap_err().ends_with("is inside a Git worktree"));
    // Nor behind a link, even if the folder does not exist yet.
    #[cfg(unix)]
    {
        let link = f.base.join("link");
        std::os::unix::fs::symlink(inside, &link).unwrap();
        let folder = link.join("new");
        let refused = zexplore_corpus::sample::commands::run(&f.base, &folder, &["units"]);
        assert!(refused.unwrap_err().ends_with("is inside a Git worktree"));
    }
}

/// Whether a target can be found with `syntax` or only with `types` decides what is overclaimed.
#[test]
fn exp_acc_001_agreement_on_what_is_needed_has_its_own_count() {
    // `parse` and `parse_config` are defined on lines 1 and 2, and used in turn after them.
    let uses = (0..20).map(|i| ["parse()\n", "parse_config()\n"][i % 2]);
    let defined = ["def parse(): pass\n", "def parse_config(): pass\n"];
    let text: String = defined.into_iter().chain(uses).collect();
    let f = Fixture::with("needs", true, &[("m.py", text.as_bytes())]);
    f.put("reported.jsonl", "");
    f.batches(json!([{"pairs": 0, "names": 99, "lines": 99}]));
    f.ok(&["units"]);
    // Labels a sheet. The first `other` uses need `types`.
    let label = |sheet: &str, mut other: usize| {
        let label = |(place, number): (String, String)| {
            let at: Vec<&str> = place.split(':').skip(1).collect();
            let line: usize = at[0].parse().unwrap();
            let label = match (line, at.get(1)) {
                (1, None) => "defines parse".into(),
                (2, None) => "defines parse_config".into(),
                (1 | 2, Some(&"5")) => "definition".into(),
                (3.., Some(&"1")) => {
                    let needs = if other > 0 { "types" } else { "syntax" };
                    other = other.saturating_sub(1);
                    format!("calls m.py:{} {needs}", 2 - line % 2)
                }
                _ => "none".to_string(),
            };
            format!("{number} {label}\n")
        };
        f.numbers(sheet).into_iter().map(label).collect::<String>()
    };
    f.put("first.txt", &label("units-1", 0));
    let compare = |other: usize| {
        f.put("second.txt", &label("second-1", other));
        let counts: Value = serde_json::from_str(&f.ok(&["compare", "units"])).unwrap();
        assert_eq!(counts["agree_on_kind"], counts["labelled_twice"]);
        assert_eq!(counts["agree_on_target"], counts["symbol_for_either"]);
        assert_eq!(counts["differences"], json!(other));
        let count = |name: &str| counts[name].as_u64().unwrap();
        (count("reference_with_same_target"), count("agree_on_needs"))
    };
    let (references, same) = compare(0);
    assert!(references > 2, "{references}");
    assert_eq!(same, references);
    assert_eq!(compare(2), (references, references - 2));
}

/// Rust answers are never complete, so the plan asks for whole ones in the other languages only.
#[test]
fn exp_acc_001_rust_is_sealed_without_whole_answers() {
    // Two similarly named functions, and a use of each.
    let rust = "fn parse() {}\nfn parse_config() { parse() }\nfn main() { parse_config() }\n";
    let python = "def parse(): pass\ndef parse_config(): parse()\ndef main(): parse_config()\n";
    let typescript = "function parse() {}\nfunction parse_config() { parse() }\nfunction main() { parse_config() }\n";
    let whole = ["whole-first", "whole-second", "whole-settled"];
    for (language, file, text) in [
        ("rust", "main.rs", rust),
        ("python", "main.py", python),
        ("typescript", "main.ts", typescript),
    ] {
        let f = Fixture::with(&format!("d-{language}"), false, &[(file, text.as_bytes())]);
        f.language(language);
        f.batches(json!([{"pairs": 385, "names": 99, "lines": 99}]));
        let column = |line: usize, name: &str| {
            let line = text.lines().nth(line - 1).unwrap();
            line.rfind(name).unwrap() + 1
        };
        let (site, target) = (
            (file, 2, column(2, "parse()")),
            (file, 1, column(1, "parse")),
        );
        f.put("reported.jsonl", &reported(site, target, false));
        f.ok(&["units"]);

        let defined = ["parse", "parse_config", "main"];
        let mut labels = String::new();
        for (place, number) in f.numbers("units-1") {
            let at: Vec<usize> = place
                .split(':')
                .skip(1)
                .map(|n| n.parse().unwrap())
                .collect();
            let label = match at[..] {
                [line] => format!("defines {}", defined[line - 1]),
                [line, at] if at == column(line, defined[line - 1]) && line != 3 => {
                    "definition".to_string()
                }
                [2, at] if at == site.2 => format!("calls {file}:1 syntax"),
                [3, at] if at == column(3, "parse_config") => {
                    format!("calls {file}:2 parse_config syntax")
                }
                [3, at] if at == column(3, "main") => "definition".to_string(),
                _ => "none".to_string(),
            };
            labels += &format!("{number} {label}\n");
        }
        for name in ["first.txt", "settled.txt"] {
            f.put(name, &labels);
        }
        let second = f.numbers("second-1").into_values();
        let own = second.map(|n| {
            let line = labels.lines().find(|l| l.split(' ').next() == Some(&n));
            format!("{}\n", line.unwrap())
        });
        f.put("second.txt", &own.collect::<String>());

        let said = f.ok(&["next"]);
        if language != "rust" {
            assert!(said.starts_with("Whole answers are needed"), "{said}");
            let refused = f.run(&["seal"]).unwrap_err();
            assert!(refused.contains("still missing"), "{refused}");
            continue;
        }
        assert!(said.starts_with("Everything is there"), "{said}");
        assert!(!f.folder().join("sheets/whole.txt").exists());
        for name in whole {
            let refused = f.run(&["check", name]).unwrap_err();
            assert!(refused.contains("no whole answers"), "{refused}");
        }
        assert!(f.run(&["compare", "whole"]).is_err());
        f.ok(&["seal"]);
        let sealed = f.json("sealed.json");
        assert_eq!(sealed["d"], Value::Null);
        assert_eq!(
            sealed["d_not_asked"],
            "the engine never calls a Rust answer complete"
        );
        assert_eq!(sealed["agreement"]["whole"], Value::Null);
        assert_eq!(sealed["a"]["counted"], 77);
        assert_eq!(sealed["c"].as_array().unwrap().len(), 3);
    }
}

/// An answer about a symbol that nothing else names can leave nothing out. A few stay in, because
/// "no uses" is an answer too.
#[test]
fn exp_acc_005_at_most_two_symbols_are_named_nowhere_else() {
    // `test_0` to `test_19` are named once. `f0` to `f8` are each used by one of them.
    let text: String = (0..20)
        .map(|i| match i {
            0..9 => format!("def f{i}(): pass\ndef test_{i}(): f{i}()\n"),
            _ => format!("def test_{i}(): pass\n"),
        })
        .collect();
    for (trial, asked) in [(false, (9, 2)), (true, (2, 0))] {
        let name = format!("once-{trial}");
        let f = Fixture::with(&name, trial, &[("m.py", text.as_bytes())]);
        f.put("reported.jsonl", "");
        f.batches(json!([{"pairs": 0, "names": 99, "lines": 99}]));
        f.ok(&["units"]);
        let label = |place: &str| {
            let mut at = place
                .split(':')
                .skip(1)
                .map(|n| n.parse::<usize>().unwrap());
            let (number, column) = (at.next().unwrap(), at.next());
            let line = text.lines().nth(number - 1).unwrap();
            let name = &line[4..line.find('(').unwrap()];
            match column {
                None => format!("defines {name}"),
                Some(5) => "definition".to_string(),
                Some(c) if line[c - 1..].starts_with('f') => {
                    format!("calls m.py:{} syntax", number - 1)
                }
                Some(_) => "none".to_string(),
            }
        };
        let units = f.numbers("units-1").into_iter();
        let lines = units.map(|(place, number)| format!("{number} {}\n", label(&place)));
        f.put("settled.txt", &lines.collect::<String>());
        let said = f.ok(&["next"]);
        assert!(said.starts_with("Whole answers are needed"), "{said}");
        let sheet = f.get("sheets/whole.txt");
        let unused = sheet.matches(">>test_").count();
        let used = sheet.matches(">>f").count();
        // Nine used symbols and at most two others, but never more than ten in all.
        assert_eq!(used + unused, asked.0 + asked.1 - usize::from(!trial));
        assert!(unused <= asked.1, "{sheet}");
        assert!(unused >= usize::from(!trial), "{sheet}");
    }
}
