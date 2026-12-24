//! A member that is read by a computed name can be any member (ZEXP-113).

use super::records::resolved;
use super::*;

/// `load` and `save` are similarly named, and nobody writes `load` but its class. `run` calls what
/// it is given.
const TYPESCRIPT: (&str, &str) = (
    "export class C {\n  load() {}\n  save() {}\n}\nexport function load_all() {}\nexport class Loader {}\n",
    "export function run(call: any) { call(); }\n",
);
const PYTHON: (&str, &str) = (
    "class C:\n    def load(self):\n        pass\n\n    def save(self):\n        pass\n\n\
     def load_all():\n    pass\n\nclass Loader:\n    pass\n",
    "def run(call):\n    call()\n",
);

/// A project with `code` in `app` or outside it. It gives for a subject the reasons of an answer
/// about `app` alone, and the places and number of its `computed_member` reason.
fn with_a_read(
    language: &str,
    code: &str,
    is_inside: bool,
) -> impl Fn(&str) -> (Vec<String>, usize, u64) {
    let (module, run) = match language {
        "ts" => TYPESCRIPT,
        _ => PYTHON,
    };
    let place = if is_inside { "app" } else { "lib" };
    let [plugins, user, main] = ["app/plugins", "app/run", &format!("{place}/main")]
        .map(|path| format!("{path}.{language}"));
    let files = [
        (plugins.as_str(), module),
        (user.as_str(), run),
        (main.as_str(), code),
    ];
    let project = resolved("computed-member", &files);
    move |subject| {
        let result = project.ask(with(in_file(subject, &plugins), "scope", json!(["app"])));
        let reasons = &result.completeness.as_ref().expect("an answer").reasons;
        let read = reasons.iter().find_map(|gap| match gap {
            Gap::ComputedMember { sites, total } => {
                assert!(sites.iter().all(|site| site.citation.path == main));
                Some((sites.len(), *total))
            }
            _ => None,
        });
        assert_eq!(result.status == Status::Complete, reasons.is_empty());
        let (listed, total) = read.unwrap_or_default();
        (codes(&result), listed, total)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Counts {
    Everywhere,
    /// Used up where it is read, so it matters only to who asks about that place.
    Inside,
    Never,
}
use Counts::{Everywhere, Inside, Never};

const IN_TYPESCRIPT: &[(&str, &str, Counts)] = &[
    ("kept", "run(obj[key]);\n", Everywhere),
    ("kept with a type", "run((obj as any)[key]);\n", Everywhere),
    ("kept in a name", "const call = obj[key]!;\n", Everywhere),
    ("optional", "run(obj?.[key]);\n", Everywhere),
    ("one of two", "run(obj[key] ?? other);\n", Everywhere),
    ("bound", "run(obj[key].bind(obj));\n", Everywhere),
    ("in a pattern", "const { [key]: call } = obj;\n", Everywhere),
    (
        "in a parameter",
        "function f({ [key]: call }: any) {}\n",
        Everywhere,
    ),
    ("put together", "run(obj[`lo${key}`]);\n", Everywhere),
    ("added up", "run(obj['lo' + 'ad']);\n", Everywhere),
    ("with an escape", "run(obj['lo\\u0061d']);\n", Everywhere),
    ("values", "Object.values(obj).forEach(run);\n", Everywhere),
    (
        "entries",
        "for (const [, f] of Object.entries(obj)) run(f);\n",
        Everywhere,
    ),
    (
        "values by a string",
        "Object['values'](obj).forEach(run);\n",
        Everywhere,
    ),
    ("values taken", "const { values } = Object;\n", Everywhere),
    (
        "values of the global",
        "run(globalThis.Object.values(obj));\n",
        Everywhere,
    ),
    ("reflected", "run(Reflect.get(obj, key));\n", Everywhere),
    (
        "described",
        "run(Object.getOwnPropertyDescriptor(obj, key));\n",
        Everywhere,
    ),
    ("called at once", "obj[key]();\n", Inside),
    ("called with a type", "(obj as any)[key]();\n", Inside),
    ("compared", "if (obj[key] === undefined) {}\n", Inside),
    (
        "asked for its type",
        "if (typeof obj[key] === 'function') {}\n",
        Inside,
    ),
    ("read from", "run(obj[key].length);\n", Inside),
    ("written", "obj[key] = run;\n", Inside),
    ("a number", "run(obj[0]);\n", Never),
    ("a count", "run(obj[key - 1]);\n", Never),
    ("another name", "run(obj['save']);\n", Never),
    ("another name in backticks", "run(obj[`save`]);\n", Never),
    (
        "another name reflected",
        "run(Reflect.get(obj, 'save'));\n",
        Never,
    ),
    (
        "a symbol of the language",
        "run(obj[Symbol.iterator]);\n",
        Never,
    ),
    ("keys alone", "run(Object.keys(obj));\n", Never),
    (
        "a computed name in a literal",
        "run({ [key]: 1 });\n",
        Never,
    ),
];

const IN_PYTHON: &[(&str, &str, Counts)] = &[
    ("kept", "run(getattr(obj, key))\n", Everywhere),
    (
        "kept in a name",
        "call = getattr(obj, key, None)\n",
        Everywhere,
    ),
    (
        "put together",
        "run(getattr(obj, f'lo{key}'))\n",
        Everywhere,
    ),
    (
        "with an escape",
        "run(getattr(obj, 'oth\\x65r'))\n",
        Everywhere,
    ),
    ("two texts", "run(getattr(obj, 'oth' 'er'))\n", Everywhere),
    (
        "by dir",
        "for key in dir(obj):\n    run(getattr(obj, key))\n",
        Everywhere,
    ),
    (
        "from builtins",
        "import builtins\nrun(builtins.getattr(obj, key))\n",
        Everywhere,
    ),
    (
        "renamed",
        "from builtins import getattr as read\n",
        Everywhere,
    ),
    (
        "handed on",
        "from functools import partial\nrun(partial(getattr, obj))\n",
        Everywhere,
    ),
    (
        "vars",
        "for call in vars(C).values():\n    run(call)\n",
        Everywhere,
    ),
    (
        "vars in a class",
        "class D(C):\n    all = vars()\n",
        Everywhere,
    ),
    ("table", "run(C.__dict__)\n", Everywhere),
    (
        "members",
        "import inspect\nrun(inspect.getmembers(obj))\n",
        Everywhere,
    ),
    (
        "members imported",
        "from inspect import getmembers\nrun(getmembers(obj))\n",
        Everywhere,
    ),
    (
        "getter",
        "import operator\nrun(operator.attrgetter(key)(obj))\n",
        Everywhere,
    ),
    (
        "getter renamed",
        "from operator import attrgetter as read\n",
        Everywhere,
    ),
    (
        "caller",
        "from operator import methodcaller\nmethodcaller(key)(obj)\n",
        Everywhere,
    ),
    (
        "own method",
        "run(object.__getattribute__(obj, key))\n",
        Everywhere,
    ),
    ("bound", "run(getattr(obj, key).__func__)\n", Everywhere),
    ("called at once", "getattr(obj, key)()\n", Inside),
    (
        "compared",
        "if getattr(obj, key, None) is None:\n    pass\n",
        Inside,
    ),
    ("written", "setattr(obj, key, run)\n", Inside),
    ("another name", "run(getattr(obj, 'save'))\n", Never),
    (
        "getter of another name",
        "from operator import attrgetter\nrun(attrgetter('save')(obj))\n",
        Never,
    ),
    ("asked for", "run(hasattr(obj, key))\n", Never),
    ("names alone", "run(dir(obj))\n", Never),
    ("an item", "run(obj[key])\n", Never),
    ("a method called vars", "run(obj.vars(key))\n", Never),
];

#[test]
fn exp_cov_003_a_member_that_is_read_by_a_computed_name_may_be_any() {
    let mut wrong = vec![];
    let typescript = IN_TYPESCRIPT.iter().map(|case| ("ts", case));
    let cases = typescript.chain(IN_PYTHON.iter().map(|case| ("py", case)));
    for (language, (name, code, counts)) in cases {
        for is_inside in [true, false] {
            let answer = with_a_read(language, code, is_inside);
            let (codes, listed, total) = answer("load");
            let is_named = codes.iter().any(|code| code == "computed_member");
            let as_expected = match (counts, is_inside) {
                (Everywhere | Inside, true) => is_named && listed as u64 == total && total > 0,
                // Outside of the folder it is counted and not listed.
                (Everywhere, false) => is_named && listed == 0 && total > 0,
                (Inside, false) => codes.is_empty(),
                (Never, _) => !is_named,
            };
            if !as_expected {
                let place = if is_inside { "inside" } else { "outside" };
                wrong.push(format!(
                    "{language} {name} {place}: {codes:?} {listed}/{total}"
                ));
            }
            // A module's own function and class are read from the module, which has its own rule.
            for subject in ["load_all", "Loader"] {
                let (codes, ..) = answer(subject);
                if codes.iter().any(|code| code == "computed_member") {
                    wrong.push(format!("{language} {name}: {subject} is no member"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn exp_cov_003_a_key_whose_text_is_written_out_is_no_computed_name() {
    // `SLOT` and `SLOT_NAME` are similarly named, and only the first is written out.
    // The search for `load` finds nothing here, so only the key decides.
    let keys = "export const SLOT = \"save\";\nexport const SLOT_NAME = \"lo\" + \"ad\";\n\
        export const HIDDEN = \"oth\\u0065r\";\nexport let CHANGED = \"save\";\n\
        export const FIRST = 0;\nexport const HIT = \"load\";\n\
        export enum Flag { Raw, Text = \"save\", Hidden = \"oth\\u0065r\" }\n";
    let cases = [
        ("SLOT", true),
        ("SLOT_NAME", false),
        ("HIDDEN", false),
        ("CHANGED", false),
        ("FIRST", true),
        ("Flag.Raw", true),
        ("Flag.Text", true),
        ("Flag.Hidden", false),
        ("unknown", false),
    ];
    let mut wrong = vec![];
    let (module, run) = TYPESCRIPT;
    for keys_at in ["app/keys", "lib/keys"] {
        for main_at in ["app/main", "lib/main"] {
            for (key, is_written) in cases.into_iter().chain([("HIT", false)]) {
                let path = match keys_at[..3] == main_at[..3] {
                    true => "./keys".to_owned(),
                    false => format!("../{keys_at}"),
                };
                let name = key.split('.').next().unwrap();
                let import = match name {
                    "unknown" => String::new(),
                    _ => format!("import {{ {name} }} from \"{path}\";\n"),
                };
                let files = [
                    ("app/plugins.ts", module.to_owned()),
                    ("app/run.ts", run.to_owned()),
                    (
                        &format!("{keys_at}.ts"),
                        keys.replace(
                            "\"load\"",
                            match key {
                                "HIT" => "\"load\"",
                                _ => "\"other\"",
                            },
                        ),
                    ),
                    (
                        &format!("{main_at}.ts"),
                        format!("{import}run(obj[{key}]);\n"),
                    ),
                ];
                let files: Vec<_> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
                let project = resolved("written-key", &files);
                let question = in_file("load", "app/plugins.ts");
                let result = project.ask(with(question, "scope", json!(["app"])));
                let is_complete = result.status == Status::Complete;
                if is_complete != is_written {
                    let codes = codes(&result);
                    wrong.push(format!("{key} from {keys_at} in {main_at}: {codes:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn exp_iso_001_a_read_outside_what_the_caller_may_see_is_not_counted() {
    let (module, run) = TYPESCRIPT;
    let files = [
        ("app/plugins.ts", module),
        ("app/run.ts", run),
        ("secret/main.ts", "run(obj[key]);\n"),
    ];
    // The caller may see all, or `app` alone.
    let answer = |files: &[(&str, &str)], is_limited: bool| {
        let mut project = resolved("computed-member-grant", files);
        if is_limited {
            project.force_a_grant_on_a_wider_index(Scope::paths(&["app"]).unwrap());
        }
        let question = with(in_file("load", "app/plugins.ts"), "scope", json!(["app"]));
        let result = project.ask(question);
        (result.status, codes(&result))
    };
    let reasons = ["computed_member", "unresolved_sites"].map(String::from);
    assert_eq!(answer(&files, false), (Status::Partial, reasons.to_vec()));
    assert_eq!(answer(&files, true), (Status::Complete, vec![]));
    assert_eq!(answer(&files, true), answer(&files[..2], true));
}

/// EXP-FRESH-004, EXP-EVD-001: a place in a file that changed is not cited and not counted.
#[test]
fn exp_fresh_004_a_read_in_a_changed_file_is_not_cited() {
    let (module, run) = TYPESCRIPT;
    let files = [
        ("app/plugins.ts", module),
        ("app/run.ts", run),
        ("app/main.ts", "run(obj[key]);\n"),
        ("lib/main.ts", "run(obj[key]);\n"),
    ];
    let question = || with(in_file("load", "app/plugins.ts"), "scope", json!(["app"]));
    let read = |gaps: &[Gap]| {
        gaps.iter().find_map(|gap| match gap {
            Gap::ComputedMember { sites, total } => Some((sites.len(), *total)),
            _ => None,
        })
    };
    let project = resolved("computed-member-changed", &files);
    let result = project.ask(question());
    assert_eq!(read(&result.completeness.unwrap().reasons), Some((1, 2)));

    // It changes after the comparison with the index.
    let request = project.accepted(question());
    let edit = || project.write("app/main.ts", "\n");
    let answered = project.engine.run(&request, Instant::now(), edit);
    let (_, _, gaps) = answered.ok().unwrap();
    let is_named = |gap: &Gap| match gap {
        Gap::StaleFiles { paths, .. } => paths == &["app/main.ts"],
        _ => false,
    };
    assert!(gaps.iter().any(is_named), "{gaps:?}");
    assert_eq!(read(&gaps), Some((0, 1)));

    // It changed before the question, in the folder or outside it.
    let result = project.ask(question());
    assert_eq!(read(&result.completeness.unwrap().reasons), Some((0, 1)));
    project.write("lib/main.ts", "\n");
    let result = project.ask(question());
    assert_eq!(result.status, Status::Partial);
    assert_eq!(read(&result.completeness.unwrap().reasons), None);
}

/// `10`, `0xa` and `1_0` name the same member. Each way to declare it stands beside each way to read
/// it, so none of the answers may be complete without the use.
#[test]
fn exp_cov_003_a_member_whose_name_is_a_number_may_be_read_by_another_spelling() {
    let mut wrong = vec![];
    let spellings = [
        &["10", "0xa", "1_0", "\"10\""][..],
        &["0.5", ".5", "5e-1"],
        // A number that is too large.
        &["1e400", "Infinity"],
    ];
    for same in spellings {
        for member in same {
            for key in same {
                for code in [
                    "const f = obj[KEY];\nf();\n",
                    "const { KEY: f } = obj;\nf();\n",
                    "const { [KEY]: f } = obj;\nf();\n",
                    "(obj[KEY])();\n",
                    "obj[KEY].call(null);\n",
                    "Reflect.get(obj, KEY)();\n",
                    "run(obj[KEY]);\n",
                    "obj.KEY();\n",
                ] {
                    // A name after a dot is no number.
                    if code.contains("obj.KEY") && *key != "Infinity" {
                        continue;
                    }
                    let module = format!("export const C = {{ {member}() {{}}, 8() {{}} }};\n");
                    let code = code.replace("KEY", key);
                    let files = [
                        ("app/plugins.ts", module.as_str()),
                        ("app/run.ts", TYPESCRIPT.1),
                        ("app/main.ts", &code),
                    ];
                    let project = resolved("number-spellings", &files);
                    let question = in_file(member.trim_matches('"'), "app/plugins.ts");
                    let question = project.accepted(question);
                    let result = project.engine.answer("r1".into(), question);
                    assert_eq!(subjects(&result).len(), 1, "{member}");
                    if result.status == Status::Complete && sites(&result).is_empty() {
                        wrong.push(format!("{member}: {code:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} are missed: {wrong:#?}", wrong.len());
}

/// A number is no computed name. If a member has a number as its name, it is found as a written
/// one or counts as computed.
#[test]
fn exp_cov_003_a_member_whose_name_is_a_number_is_not_missed() {
    let mut wrong = vec![];
    for (kind, module) in [
        ("method", "export class C {\n  7() {}\n  8() {}\n}\n"),
        (
            "quoted",
            "export class C {\n  \"7\"() {}\n  \"8\"() {}\n}\n",
        ),
        ("field", "export class C {\n  7 = 1;\n  8 = 2;\n}\n"),
        ("object", "export const C = { 7() {}, 8() {} };\n"),
        (
            "interface",
            "export interface C {\n  7: number;\n  8: number;\n}\n",
        ),
    ] {
        for code in [
            "run(obj[7]);\n",
            "run(obj[0x7]);\n",
            "run(obj['7']);\n",
            "const SEVEN = 7;\nrun(obj[SEVEN]);\n",
            "enum Flag { Seven = 7 }\nrun(obj[Flag.Seven]);\n",
            "enum Flag { Six = 6, Seven }\nrun(obj[Flag.Seven]);\n",
            "const SEVEN = 8 - 1;\nrun(obj[SEVEN]);\n",
            "let key = 6;\nrun(obj[++key]);\n",
            "run(obj[6 + 1]);\n",
            "run(obj[8 - 1]);\n",
        ] {
            let files = [
                ("app/plugins.ts", module),
                ("app/run.ts", TYPESCRIPT.1),
                ("app/main.ts", code),
            ];
            let project = resolved("number-key", &files);
            let result = project.ask(in_file("7", "app/plugins.ts"));
            let is_missed = result.status == Status::Complete && sites(&result).is_empty();
            assert_eq!(subjects(&result).len(), 1, "{kind}");
            if is_missed {
                wrong.push(format!("{kind}: {code:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
