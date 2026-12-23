//! EXP-ACC-001 and EXP-ACC-005: the accuracy sample from the draw to the
//! sealed labels, on a synthetic repository.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// `parse` and `parse_config` are deliberately similar. `parse` has three uses
// and two calls outside its file, `parse_config` is only used as `pc`.
const LIB: &str = "def parse(x): return x\ndef parse_config(x): return parse(x)\n";
const APP: &str =
    "from lib import parse, parse_config as pc\nimport lib\npc(parse(1))\nlib.parse(2)\n";

/// The label of every name and line in the two files.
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
    ("app.py:4:5", "calls lib.py:1 types"),
    ("lib.py:1", "defines parse"),
    ("lib.py:2", "defines parse_config"),
    ("app.py:1", "none"),
    ("app.py:2", "none"),
    ("app.py:3", "none"),
    ("app.py:4", "none"),
];

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(["-c", "core.hooksPath=no-hooks"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Outside the worktree, where the tool insists that these files are.
struct Fixture {
    base: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn reported(site: (&str, usize, usize), target: (&str, usize, usize), module: bool) -> String {
    let place = |(path, line, column)| json!({"path": path, "line": line, "column": column});
    let line = json!({"site": place(site), "target": place(target), "module": module,
                      "evidence": "syntactic"});
    format!("{line}\n")
}

impl Fixture {
    fn new(name: &str, trial: bool) -> Fixture {
        let unique = format!("zexplore-sample-{name}-{}", std::process::id());
        let base = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&base);
        let source = base.join("source");
        fs::create_dir_all(&source).unwrap();
        for (path, text) in [
            ("lib.py", LIB),
            ("app.py", APP),
            ("made.py", "from lib import parse\n"),
            ("glue.js", "parse()\n"),
            ("README.md", "parse\n"),
            (
                ".gitattributes",
                "made.py linguist-generated\napp.py -linguist-vendored\n",
            ),
        ] {
            fs::write(source.join(path), text).unwrap();
        }
        git(&source, &["init", "-q"]);
        git(&source, &["add", "-A"]);
        git(&source, &["commit", "-qm", "fixture"]);
        // A fixed URL makes every draw the same on each run. Nothing is fetched,
        // because the cache already holds the commit.
        let url = "https://example.invalid/demo";
        let id = &zexplore_corpus::hex(url.as_bytes())[..16];
        fs::create_dir_all(base.join("cache")).unwrap();
        let cached = format!("cache/sample-{id}.git");
        git(&base, &["clone", "-q", "--bare", "source", &cached]);
        let fixture = Fixture { base };
        let commit = git(&source, &["rev-parse", "HEAD"]);
        let draw = json!({"seed": "00ff", "url": url, "commit": commit,
            "language": "python", "trial": trial,
            "batches": [{"pairs": 385, "names": 10, "lines": 3}]});
        fixture.put("draw.json", &draw.to_string());
        fixture
    }

    fn folder(&self) -> PathBuf {
        self.base.join("sealed")
    }

    fn put(&self, name: &str, text: &str) {
        fs::create_dir_all(self.folder()).unwrap();
        fs::write(self.folder().join(name), text).unwrap();
    }

    fn get(&self, name: &str) -> String {
        fs::read_to_string(self.folder().join(name)).unwrap()
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_str(&self.get(name)).unwrap()
    }

    fn run(&self, command: &[&str]) -> Result<String, String> {
        let cache = self.base.join("cache");
        zexplore_corpus::sample::commands::run(&cache, &self.folder(), command)
    }

    fn ok(&self, command: &[&str]) -> String {
        self.run(command).unwrap()
    }

    /// The number of each place on a sheet.
    fn numbers(&self, sheet: &str) -> BTreeMap<String, String> {
        let text = self.get(&format!("sheets/{sheet}.txt"));
        let heads = text.lines().filter(|line| !line.starts_with(' '));
        heads
            .map(|line| line.split_once(' ').unwrap())
            .map(|(number, place)| (place.to_string(), number.to_string()))
            .collect()
    }

    /// Labels everything on these sheets, with some labels changed.
    fn label(&self, sheets: &[&str], changes: &[(&str, &str)]) -> String {
        let known: BTreeMap<&str, &str> = LABELS.iter().chain(changes).copied().collect();
        let mut out = String::new();
        for sheet in sheets {
            for (place, number) in self.numbers(sheet) {
                out += &format!("{number} {}\n", known[place.as_str()]);
            }
        }
        out
    }
}

#[test]
fn exp_acc_001_from_the_draw_to_the_sealed_labels() {
    let f = Fixture::new("whole", false);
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
    f.put("settled.txt", &f.label(&["units-1"], &[]));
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
    let changed = f.label(&["units-1"], &[("app.py:4:1", "external")]);
    f.put("settled.txt", &changed);
    let message = f.run(&["next"]).unwrap_err();
    assert!(message.contains("changed after it was fixed"), "{message}");
    f.put("settled.txt", &f.label(&["units-1"], &[]));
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
    let all = f.label(&sheets, &[]);
    assert_eq!(all.lines().count(), LABELS.len());
    f.put("settled.txt", &all);

    f.put("first.txt", &all);
    // The second labeller calls one use external.
    let second = ["second-1", "second-2"];
    let uses = |place: &String| {
        LABELS
            .iter()
            .any(|(at, label)| at == place && label.contains("syntax"))
    };
    let numbers: Vec<_> = second.iter().flat_map(|sheet| f.numbers(sheet)).collect();
    let place = numbers
        .iter()
        .map(|(place, _)| place)
        .find(|place| uses(place))
        .unwrap();
    f.put("second.txt", &f.label(&second, &[(place, "external")]));
    assert_eq!(
        f.ok(&["check", "second"]),
        format!("ok: {} units", numbers.len())
    );
    let counts: Value = serde_json::from_str(&f.ok(&["compare", "units"])).unwrap();
    assert_eq!(counts["labelled_twice"], json!(numbers.len()));
    assert_eq!(counts["agree_on_kind"], json!(numbers.len() - 1));
    assert_eq!(counts["differences"], json!(1));
    // There are fewer units than a check asks for, so all the others are checked.
    assert_eq!(counts["checked"], json!(LABELS.len() - 1));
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
    assert_eq!(sealed["not_in_the_copy"], json!(["glue.js"]));
    assert_eq!(
        (&sealed["reported_pairs"], &sealed["a"]["counted"]),
        (&json!(6), &json!(77))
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
    let f = Fixture::new("copy", true);
    let dest = f.base.join("copy");
    let said = f.ok(&["copy", dest.to_str().unwrap()]);
    assert_eq!(said, "5 files copied. Left out:\n  glue.js");
    assert!(dest.join("README.md").exists() && !dest.join("glue.js").exists());
}

#[test]
fn exp_acc_001_a_trial_has_no_quotas() {
    let f = Fixture::new("trial", true);
    assert_eq!(
        f.ok(&["units"]),
        "13 units in 1 batches, 3 of them for the second labeller. See sheets/."
    );
    f.put("settled.txt", &f.label(&["units-1"], &[]));
    assert!(f.ok(&["next"]).starts_with("Whole answers"));
    assert!(f.run(&["seal"]).is_err());
}

#[test]
fn exp_acc_001_what_is_reported_stays_out_of_messages() {
    let f = Fixture::new("quiet", false);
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
