//! EXP-ACC-001 and EXP-ACC-005: the accuracy sample from the draw to the
//! sealed labels, on a synthetic repository.

mod sampling;

use sampling::{git, reported, Fixture};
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
    ("app.py:1:40", "alias lib.py:2 parse_config"),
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
    let marked = "app.py:3:4 parse\n    pc(>>parse<<(1))\n";
    assert!(sheet.contains(marked), "{sheet}");

    let numbers = f.numbers("units-1");
    let first = numbers.values().find(|n| n.starts_with("1 ")).unwrap();
    f.put("settled.txt", &format!("{first} calls gone.py:1 syntax\n"));
    let message = f.run(&["next"]).unwrap_err();
    let faults = "settled.txt:\n  unit 1: no such place\n  unit 2: no entry\n";
    assert!(message.starts_with(faults), "{message}");

    // The engine's targets are looked at without their sites.
    f.put("settled.txt", &label(&f, &["units-1"], &[]));
    // Not before the second labels are there, because this fixes the labels.
    f.put("first.txt", &label(&f, &["units-1"], &[]));
    let early = f.run(&["next"]).unwrap_err();
    assert!(early.starts_with("second.txt"), "{early}");
    assert!(!f.folder().join("fixed.txt").exists());
    f.agree();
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
    let sheet = f.get("sheets/differences.txt");
    assert!(sheet.contains("  or\n"), "{sheet}");
    assert!(
        !sheet.contains("first") && !sheet.contains("second"),
        "{sheet}"
    );

    // Two readers settle it, each in a file of their own.
    let missing = f.run(&["next"]).unwrap_err();
    assert!(missing.starts_with("reader-1.txt"), "{missing}");
    let number = &numbers.iter().find(|(at, _)| at == place).unwrap().1;
    let ours = label(&f, &second, &[]);
    let ours = ours
        .lines()
        .find(|l| l.starts_with(&format!("{number} ")))
        .unwrap();
    f.put("reader-1.txt", &format!("{ours}\n"));
    f.put("reader-2.txt", &format!("{number} {other}\n"));
    let said = f.ok(&["check", "reader-1"]);
    let digest = zexplore_corpus::hex(format!("{ours}\n").as_bytes());
    assert_eq!(said, format!("ok: 1 units, {digest}"));
    assert!(f.run(&["check", "reader-3"]).is_err());
    let readers = |f: &Fixture| -> Value {
        let counts = f.ok(&["compare", "readers"]);
        serde_json::from_str(&counts).unwrap()
    };
    let expected = json!({"differences": 1, "readers_agree": 0, "readers_disagree": 1,
        "first_was_wrong": 0, "second_was_wrong": 0});
    assert_eq!(readers(&f), expected);
    f.put(
        "reader-2.txt",
        &format!("{ours} # the line that shows it\n"),
    );
    let expected = json!({"differences": 1, "readers_agree": 1, "readers_disagree": 0,
        "first_was_wrong": 0, "second_was_wrong": 1});
    assert_eq!(readers(&f), expected);
    f.put("settled.txt", &label(&f, &sheets, &[(place, other)]));
    let refused = f.run(&["next"]).unwrap_err();
    assert!(refused.contains("changed after it was fixed"), "{refused}");
    f.put("settled.txt", &all);

    // Whole answers. One use of `parse` is hidden behind the module.
    assert!(f.ok(&["next"]).starts_with("Whole answers"));
    let numbers = f.numbers("whole");
    let (parse, config) = (&numbers["lib.py:1:5"], &numbers["lib.py:2:5"]);
    let whole = format!(
        "{parse} site app.py:1 imports\n{parse} site app.py:3 calls\n{parse} site lib.py:2 calls\n\
         {parse} site app.py:4 calls via glue.js\n{parse} end\n\
         {config} site app.py:1:24 imports\n\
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
    // The second labeller leaves out the last use, and both readers put it back.
    let mut short: Vec<&str> = again.lines().collect();
    short.remove(short.len() - 2);
    f.put("whole-second.txt", &format!("{}\n", short.join("\n")));
    assert!(f.ok(&["compare", "whole"]).contains("\"agree\": 0"));
    assert!(f.get("sheets/whole-differences.txt").contains("  or\n"));
    f.put("whole-reader-1.txt", &again);
    f.put("whole-reader-2.txt", &format!("{}\n", short.join("\n")));
    f.ok(&["check", "whole-reader-1"]);
    let said = f.ok(&["compare", "whole-readers"]);
    assert!(said.contains("\"readers_disagree\": 1"), "{said}");
    // The settled answer is the first reader's, not the second one's.
    let left_out = again.lines().rev().nth(1).unwrap();
    f.put(
        "whole-settled.txt",
        &whole.replace(&format!("{left_out}\n"), ""),
    );
    let refused = f.run(&["next"]).unwrap_err();
    assert!(
        refused.starts_with("whole-settled.txt")
            && refused.contains("not what the readers decided"),
        "{refused}"
    );
    f.put("whole-settled.txt", &whole);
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
    let readers = &sealed["agreement"]["units"]["readers"];
    assert_eq!(readers["second_was_wrong"], json!(1));
    let whole = &sealed["agreement"]["whole"]["readers"];
    assert_eq!(whole["readers_disagree"], json!(1));
    // The answer in doubt holds both decisions, one use apart.
    let mut both = sealed["d"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| !d["disputed"].is_null());
    let doubt = both.next().unwrap();
    let count = |key: &str| doubt[key].as_array().unwrap().len();
    assert_eq!(count("uses"), count("disputed") + 1);
    assert!(both.next().is_none());
    assert_eq!(sealed["generated_or_vendored"], json!(["made.py"]));
    assert_eq!(sealed["not_in_the_copy"], json!({"glue.js": "file"}));
    assert_eq!(
        (&sealed["reported_pairs"], &sealed["a"]["strict"]["counted"]),
        (&json!(8), &json!(77))
    );
    // Not the new name `pc` on line 1, but its use on line 3.
    assert_eq!(sealed["b"].as_array().unwrap().len(), 6);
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
            (
                draw["strict"]["counts"] == true,
                draw["strict"]["wrong"].as_str().unwrap_or(""),
            ),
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
    assert_eq!(said, "5 files copied. Left out: 1 file\n  glue.js (file)");
    assert!(dest.join("README.md").exists() && !dest.join("glue.js").exists());
}

#[test]
fn exp_acc_005_a_data_file_that_is_not_text_is_not_in_the_copy() {
    let png = b"\x89PNG\r\n".as_slice();
    let files = [
        ("lib.py", LIB.as_bytes()),
        ("latin.py", b"# caf\xe9\n".as_slice()),
        ("file_png.txt", png),
        ("logo.png", png),
        ("a.js", b"x\n".as_slice()),
        ("b.js", b"x\n".as_slice()),
        (".gitignore", b"latin.py\n".as_slice()),
    ];
    let f = Fixture::with("not-text", true, &files);
    let dest = f.base.join("copy");
    assert_eq!(
        f.ok(&["copy", dest.to_str().unwrap()]),
        "4 files copied. Left out: 2 file, 1 not UTF-8\n  a.js (file)\n  b.js (file)\n  \
         file_png.txt (not UTF-8)"
    );
    for kept in ["lib.py", "latin.py", "logo.png"] {
        assert!(dest.join(kept).exists(), "{kept}");
    }
    // One commit with all of it, also what `.gitignore` names.
    assert_eq!(git(&dest, &["rev-list", "--count", "HEAD"]), "1");
    let held = git(&dest, &["ls-files"]);
    assert_eq!(held, ".gitignore\nlatin.py\nlib.py\nlogo.png");
    assert_eq!(git(&dest, &["status", "--porcelain"]), "");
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
        (count("references_compared"), count("agree_on_needs"))
    };
    let (references, same) = compare(0);
    assert!(references > 2, "{references}");
    assert_eq!(same, references);
    assert_eq!(compare(2), (references, references - 2));

    // `unsure` is not agreed either, so it cannot raise the share.
    let second = label("second-1", 0);
    let doubted = second.lines().map(|line| match line.split_once(" calls") {
        Some((unit, _)) => format!("{unit} unsure\n"),
        None => format!("{line}\n"),
    });
    f.put("second.txt", &doubted.collect::<String>());
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "units"])).unwrap();
    assert_eq!(counts["references_compared"], json!(references));
    assert_eq!(counts["agree_on_needs"], json!(0));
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
        f.put("settled.txt", &labels);
        f.agree();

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
        assert_eq!(sealed["a"]["strict"]["counted"], 77);
        assert_eq!(sealed["a"]["undetermined"], false);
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
        f.agree();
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

/// The limits hold for both repositories of a language together.
#[test]
fn exp_acc_001_the_cost_covers_every_repository_of_the_language() {
    let (small, large) = (new("cost-small", false), new("cost-large", false));
    let limits = json!({"claude": 1000, "gemini": 100});
    for (f, tokens) in [
        (&small, "claude a 0 0 600 0\n"),
        (&large, "claude a 0 0 400 0\n"),
    ] {
        assert!(f.run(&["cost"]).unwrap_err().contains("limits.claude"));
        let mut draw = f.json("draw.json");
        draw["limits"] = limits.clone();
        f.put("draw.json", &draw.to_string());
        assert!(f.run(&["cost"]).unwrap_err().contains("tokens.txt"));
        f.put("tokens.txt", tokens);
    }
    let folder = large.folder();
    let other = folder.to_str().unwrap();
    assert!(small
        .ok(&["cost", other])
        .contains("claude: 1000 of 1000, 0 left"));
    large.put("tokens.txt", "claude a 0 0 401 0\n");
    assert!(small.ok(&["cost"]).contains("400 left"));
    let refused = small.run(&["cost", other]).unwrap_err();
    assert!(refused.contains("1 TOO MANY"), "{refused}");
    assert!(small
        .run(&["cost", other, other])
        .unwrap_err()
        .contains("twice"));
    let mut draw = large.json("draw.json");
    draw["limits"]["claude"] = json!(2000);
    large.put("draw.json", &draw.to_string());
    let refused = small.run(&["cost", other]).unwrap_err();
    assert!(refused.contains("other limits"), "{refused}");
}

/// Without enough complete answers, whole answers are not worth their labels.
#[test]
fn exp_acc_005_too_few_complete_answers_are_seen_before_labelling() {
    // `f0` to `f9` are named twice, and `lone_0` to `lone_9` only once.
    let text: String = (0..10)
        .map(|i| format!("def f{i}(): f{i}()\ndef lone_{i}(): pass\n"))
        .collect();
    let f = Fixture::with("claims", false, &[("m.py", text.as_bytes())]);
    f.put("reported.jsonl", "");
    f.batches(json!([{"pairs": 0, "names": 99, "lines": 99}]));
    // The first `whole` and `copy` of the used names are complete, and all of the others.
    let claims = |whole: usize, copy: usize| {
        let line = |name: String, scope: &str, complete: bool| {
            format!(
                "{}\n",
                json!({"name": name, "operation": "references", "scope": scope,
                    "complete": complete})
            )
        };
        let lines = (0..10).flat_map(|i| {
            [("whole", whole), ("copy", copy)].map(|(scope, most)| {
                line(format!("f{i}"), scope, i < most) + &line(format!("lone_{i}"), scope, true)
            })
        });
        f.put("complete.jsonl", &lines.collect::<String>());
        f.ok(&["claims"])
    };
    f.ok(&["units"]);
    // Half of the used names is enough, so 5 of 10. The others can leave nothing out.
    let said = claims(4, 5);
    assert_eq!(
        said,
        "whole: too few complete answers about references, 4 of 10\n\
         copy: enough complete answers about references"
    );

    let labels = f.numbers("units-1").into_iter().map(|(place, number)| {
        let at: Vec<usize> = place
            .split(':')
            .skip(1)
            .map(|n| n.parse().unwrap())
            .collect();
        let line = text.lines().nth(at[0] - 1).unwrap();
        let name = &line[4..line.find('(').unwrap()];
        let label = match at[1..] {
            [] => format!("defines {name}:5"),
            [5] => "definition".to_string(),
            [c] if line[c - 1..].starts_with(name) => format!("calls m.py:{}:5 syntax", at[0]),
            _ => "none".to_string(),
        };
        format!("{number} {label}\n")
    });
    let labels: String = labels.collect();
    f.put("settled.txt", &labels);
    f.agree();
    assert!(f.ok(&["next"]).contains("Run `claims` first"));
    // Now it counts the symbols that D asks about: at least 8 used ones.
    let said = claims(0, 10);
    let asked = f.numbers("whole").len();
    let expected = format!(
        "whole: too few complete answers about references, 0 of {asked}\n\
                 copy: enough complete answers about references"
    );
    assert_eq!(said, expected);
    f.put("complete.jsonl", "");
    assert!(f.run(&["claims"]).unwrap_err().contains("is missing"));
    f.put("complete.jsonl", "{\"name\": \"secret\"}\n");
    let refused = f.run(&["claims"]).unwrap_err();
    assert_eq!(refused, "complete.jsonl: line 1: not a valid entry");
    // Definitions can be complete where references are not.
    let other = "{\"name\": \"f1\", \"operation\": \"definitions\", \"scope\": \"copy\", \"complete\": true}\n";
    f.put("complete.jsonl", other);
    assert!(f.run(&["claims"]).unwrap_err().contains("line 1"));
    // Two answers for one name and scope.
    let twice = "{\"name\": \"f1\", \"operation\": \"references\", \"scope\": \"copy\", \"complete\": true}\n".repeat(2);
    f.put("complete.jsonl", &twice);
    let refused = f.run(&["claims"]).unwrap_err();
    assert_eq!(refused, "complete.jsonl: line 2: not a valid entry");

    // Then this part is left out, with the reason, and the rest can still be sealed.
    let reason = "not shown: too few complete answers";
    let mut draw = f.json("draw.json");
    draw["whole_left_out"] = json!(reason);
    f.put("draw.json", &draw.to_string());
    assert!(f
        .run(&["check", "whole-first"])
        .unwrap_err()
        .contains(reason));
    f.ok(&["seal"]);
    let sealed = f.json("sealed.json");
    assert_eq!(
        (&sealed["d"], &sealed["d_not_asked"]),
        (&Value::Null, &json!(reason))
    );
}

/// A labeller who cannot decide says so, and the readers settle it. A hard case must not become
/// `unresolvable`, because then a right answer of the engine would count as wrong.
#[test]
fn exp_acc_001_what_a_labeller_is_unsure_of_goes_to_the_readers() {
    let f = new("unsure", false);
    f.put("reported.jsonl", "");
    f.batches(json!([{"pairs": 0, "names": 99, "lines": 99}]));
    f.ok(&["units"]);
    let units = f.numbers("units-1");
    let second = f.numbers("second-1");
    let only_first = |place: &&&str| !second.contains_key(**place);
    let line = ["lib.py:1", "lib.py:2", "app.py:1", "app.py:2", "app.py:3"];
    let line = line.iter().find(only_first).unwrap();
    let name = ["app.py:3:4", "app.py:4:5", "app.py:3:1", "lib.py:2:29"];
    let name = name.iter().find(only_first).unwrap();
    let doubts = [(*line, "unsure"), (*name, "unsure # two files define it")];
    f.put("first.txt", &label(&f, &["units-1"], &doubts));
    f.put("second.txt", &label(&f, &["second-1"], &[]));
    f.ok(&["check", "first"]);
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "units"])).unwrap();
    assert_eq!(
        (&counts["first_unsure"], &counts["differences"]),
        (&json!(2), &json!(2))
    );
    assert_eq!(counts["agree_on_kind"], counts["labelled_twice"]);
    let sheet = f.get("sheets/differences.txt");
    assert!(sheet.contains("unsure # two files define it"), "{sheet}");
    assert!(!sheet.contains("  or\n"), "{sheet}");

    // Readers and settled labels cannot be unsure.
    let entries = |doubt: bool| -> String {
        let all = label(&f, &["units-1"], if doubt { &doubts } else { &[] });
        let own =
            [&units[*line], &units[*name]].map(|n| format!("{} ", n.split(' ').next().unwrap()));
        let lines = all.lines().filter(|l| own.iter().any(|n| l.starts_with(n)));
        lines.map(|l| format!("{l}\n")).collect()
    };
    f.put("reader-1.txt", &entries(true));
    let refused = f.run(&["check", "reader-1"]).unwrap_err();
    assert_eq!(refused.matches("not a valid entry").count(), 2, "{refused}");
    f.put("settled.txt", &label(&f, &["units-1"], &doubts));
    assert!(f.run(&["check", "settled"]).is_err());
    for reader in ["reader-1.txt", "reader-2.txt"] {
        f.put(reader, &entries(false));
    }
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "readers"])).unwrap();
    let expected = json!({"differences": 2, "readers_agree": 2, "readers_disagree": 0,
        "first_was_wrong": 0, "second_was_wrong": 0});
    assert_eq!(counts, expected);
    f.put(
        "settled.txt",
        &label(&f, &["units-1"], &[(*name, "external")]),
    );
    let refused = f.run(&["next"]).unwrap_err();
    assert!(
        refused.starts_with("settled.txt") && refused.contains("not what the readers decided"),
        "{refused}"
    );
    f.put("settled.txt", &label(&f, &["units-1"], &[]));
    assert!(f.ok(&["next"]).starts_with("Whole answers"));

    // The same for a whole answer that only the first labeller gave.
    let (symbols, twice) = (f.numbers("whole"), f.numbers("whole-second"));
    let uses = |place: &str| match place {
        "lib.py:1:5" => "app.py:1 imports,app.py:3 calls,lib.py:2 calls,app.py:4 calls",
        _ => "app.py:1:24 imports,app.py:3 pc calls",
    };
    let answers = |end: &str, wanted: &dyn Fn(&str) -> bool| -> String {
        let answer = |(place, n): (&String, &String)| {
            let end = if twice.contains_key(place) {
                "end"
            } else {
                end
            };
            let sites = uses(place)
                .split(',')
                .map(|site| format!("{n} site {site}\n"));
            sites.collect::<String>() + &format!("{n} {end}\n")
        };
        symbols
            .iter()
            .filter(|(place, _)| wanted(place))
            .map(answer)
            .collect()
    };
    f.put("whole-first.txt", &answers("end unsure", &|_| true));
    f.put(
        "whole-second.txt",
        &answers("end", &|place| twice.contains_key(place)),
    );
    f.ok(&["check", "whole-first"]);
    let said = f.ok(&["compare", "whole"]);
    assert!(
        said.contains("\"agree\": 1") && said.contains("\"differences\": 1"),
        "{said}"
    );
    assert!(f.get("sheets/whole-differences.txt").contains("end unsure"));
    // The same answer from both, but the second labeller is not sure of it.
    let sure = f.get("whole-second.txt");
    f.put("whole-second.txt", &sure.replace(" end\n", " end unsure\n"));
    let said = f.ok(&["compare", "whole"]);
    assert!(said.contains("\"differences\": 2"), "{said}");
    f.put("whole-second.txt", &sure);
    // The settled answers cannot be unsure.
    f.put("whole-settled.txt", &answers("end unsure", &|_| true));
    assert!(f.run(&["check", "whole-settled"]).is_err());
    f.put(
        "whole-reader-1.txt",
        &answers("end unsure", &|place| !twice.contains_key(place)),
    );
    assert!(f.run(&["check", "whole-reader-1"]).is_err());
    for reader in ["whole-reader-1.txt", "whole-reader-2.txt"] {
        f.put(reader, &answers("end", &|place| !twice.contains_key(place)));
    }
    let said = f.ok(&["compare", "whole-readers"]);
    assert!(
        said.contains("\"readers_agree\": 1") && said.contains("\"first_was_wrong\": 0"),
        "{said}"
    );
}
