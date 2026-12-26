//! A member that is read by a computed name can be any member (ZEXP-113).

use super::records::resolved;
use super::*;

/// ZEXP-169, EXP-ACC-002 and EXP-COV-002. Each row calls either `load` or `loads`
/// once, from the statement or method shown. When the key can be that name, the
/// written method is only a possible target. The parser cannot name the computed
/// method. In the other rows the call leads to the written method in `a.ts`.
#[test]
fn exp_acc_002_exp_cov_002_zexp_169_computed_class_members_keep_calls_open() {
    let mut wrong = Vec::new();
    for (members, caller, subject, from, open) in [
        ("static [key]() {}", "B.load();", "load", "", true),
        (
            "static [key]() {}",
            "class C extends B {}\nC.load();",
            "load",
            "",
            true,
        ),
        (
            "static [key]() {}",
            "class C extends B { static go() { super.load(); } }",
            "load",
            "C.go",
            true,
        ),
        (
            "[key]() {}",
            "class C extends B { go() { super.loads(); } }",
            "loads",
            "C.go",
            true,
        ),
        (
            "[key]() {}",
            "class C extends B { go() { super['loads'](); } }",
            "loads",
            "C.go",
            true,
        ),
        ("[key]() {}", "new B().loads();", "loads", "", true),
        ("[key]() {}", "B.load();", "load", "", false),
        (
            "static [key]() {}",
            "class C extends B { go() { super.loads(); } }",
            "loads",
            "C.go",
            false,
        ),
        (
            "static [Symbol.iterator]() {}",
            "B.load();",
            "load",
            "",
            false,
        ),
        (
            "[Symbol.iterator]() {}",
            "class C extends B { go() { super.loads(); } }",
            "loads",
            "C.go",
            false,
        ),
        ("static ['other']() {}", "B.load();", "load", "", false),
        (
            "['other']() {}",
            "class C extends B { go() { super.loads(); } }",
            "loads",
            "C.go",
            false,
        ),
        (
            "",
            "class C extends B { [key]() {} go() { super.loads(); } }",
            "loads",
            "C.go",
            false,
        ),
    ] {
        let a = "export class A { static load() {} loads() {} }\n";
        let b = format!(
            "import {{ A }} from './a';\nconst key = process.env.ZEXP_FIXTURE_KEY;\n\
             class B extends A {{ {members} }}\n{caller}\n"
        );
        let project = resolved("computed-class-member", &[("a.ts", a), ("b.ts", &b)]);
        let result = project.ask(in_file(subject, "a.ts"));
        let Answer::References { sites, .. } = result.answer.as_ref().unwrap() else {
            panic!("expected references");
        };
        let calls: Vec<_> = sites
            .iter()
            .filter(|s| s.kind == EdgeKind::Calls)
            .map(|s| (s.citation.path.as_str(), s.from.as_str(), s.evidence.class))
            .collect();
        let expected = if open {
            (
                Status::Partial,
                vec![("b.ts", from, EvidenceClass::Inferred)],
            )
        } else {
            (
                Status::Complete,
                vec![("b.ts", from, EvidenceClass::Syntactic)],
            )
        };
        if (result.status, &calls) != (expected.0, &expected.1) {
            wrong.push(format!(
                "{members}; {caller}: {:?} {calls:?} {:?}",
                result.status,
                codes(&result)
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The written member may be in the same class as the computed member. Both
/// `B.load()` and the `super.load()` in `C.go` can call either member.
#[test]
fn exp_acc_002_exp_cov_002_zexp_169_the_written_member_can_be_in_the_same_class() {
    let project = resolved(
        "computed-own-class-member",
        &[
            (
                "a.ts",
                "export class B { static load() {} static [process.env.ZEXP_FIXTURE_KEY]() {} static loads() {} }\n",
            ),
            (
                "b.ts",
                "import { B } from './a';\nB.load();\nclass C extends B { static go() { super.load(); } }\n",
            ),
        ],
    );
    let result = project.ask(in_file("load", "a.ts"));
    let Answer::References { sites, .. } = result.answer.as_ref().unwrap() else {
        panic!("expected references");
    };
    let calls: Vec<_> = sites
        .iter()
        .filter(|s| s.kind == EdgeKind::Calls)
        .map(|s| (s.citation.path.as_str(), s.from.as_str(), s.evidence.class))
        .collect();
    assert_eq!(
        (result.status, calls),
        (
            Status::Partial,
            vec![
                ("b.ts", "", EvidenceClass::Inferred),
                ("b.ts", "C.go", EvidenceClass::Inferred),
            ]
        )
    );
}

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

/// A calculation can also give a number that is only a name in quotes, as `-1` and `-Infinity`.
#[test]
fn exp_cov_003_a_member_in_quotes_whose_name_a_calculation_gives_is_not_missed() {
    let mut wrong = vec![];
    for (member, keys) in [
        ("\"-Infinity\"", &["-Infinity", "-1e400", "-1 / 0"][..]),
        ("'-Infinity'", &["-Infinity", "-1e400", "-1 / 0"]),
        ("\"Infinity\"", &["1e400", "1 / 0", "+Infinity"]),
        ("\"NaN\"", &["0 / 0", "-NaN"]),
        ("\"-1\"", &["-1", "~0", "1 - 2"]),
        ("\"-0.5\"", &["-.5", "-1 / 2"]),
    ] {
        for key in keys {
            for code in [
                "const f = obj[KEY];\nf();\n",
                "const { [KEY]: f } = obj;\nf();\n",
                "Reflect.get(obj, KEY)();\n",
                "run(obj[KEY]);\n",
            ] {
                let module = format!("export const C = {{ {member}() {{}}, load() {{}} }};\n");
                let code = code.replace("KEY", key);
                let files = [
                    ("app/plugins.ts", module.as_str()),
                    ("app/run.ts", TYPESCRIPT.1),
                    ("app/main.ts", &code),
                ];
                let project = resolved("quoted-numbers", &files);
                let name = member.trim_matches(['"', '\'']);
                let question = project.accepted(in_file(name, "app/plugins.ts"));
                let result = project.engine.answer("r1".into(), question);
                assert_eq!(subjects(&result).len(), 1, "{member}");
                if result.status == Status::Complete && sites(&result).is_empty() {
                    wrong.push(format!("{member}: {code:?}"));
                }
                // No number is the name of the other member.
                let other = project.ask(in_file("load", "app/plugins.ts"));
                if codes(&other).iter().any(|code| code == "computed_member") {
                    wrong.push(format!("load beside {member}: {code:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} are wrong: {wrong:#?}", wrong.len());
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

/// Each way to reach `Object` and `Reflect` beside each way to use them. In front of the code stands
/// what it needs, and `IT` is the object.
#[test]
fn exp_cov_003_a_member_can_be_had_through_each_way_to_the_global_objects() {
    let reached = |name: &str| {
        let taken = format!("const {{ {name}: taken }} = globalThis as any;\n");
        [
            (String::new(), name.to_owned()),
            (String::new(), format!("({name} as any)")),
            (String::new(), format!("({name})")),
            (String::new(), format!("globalThis.{name}")),
            (String::new(), format!("window.{name}")),
            (String::new(), format!("self?.{name}")),
            (String::new(), format!("global\n  .{name}")),
            (String::new(), format!("(globalThis as any).{name}")),
            (String::new(), format!("globalThis[\"{name}\"]")),
            (String::new(), format!("window.window.{name}")),
            (String::new(), name.replacen('e', "\\u0065", 1)),
            (taken, "taken".into()),
            (format!("const own = {name};\n"), "own".into()),
            (
                format!("const own = {{ {name} }};\n"),
                format!("own.{name}"),
            ),
            (format!("const own = other ?? {name};\n"), "own".into()),
            (String::new(), format!("({name} || null)")),
            (String::new(), format!("own.{name}")),
            (format!("const own = window.{name};\n"), "own".into()),
        ]
    };
    let of_object = [
        ("run(IT.values(obj));", Everywhere),
        ("run(IT\n  .values(obj));", Everywhere),
        ("run(IT?.values(obj));", Everywhere),
        ("run(IT.values?.(obj));", Everywhere),
        ("run(IT[\"values\"](obj));", Everywhere),
        ("run(IT[key](obj));", Everywhere),
        ("run(IT.entries(obj));", Everywhere),
        ("run(IT.values);", Everywhere),
        ("run(IT.values.call(null, obj));", Everywhere),
        ("const { values: all } = IT;", Everywhere),
        ("run(IT.getOwnPropertyDescriptor(obj, key));", Everywhere),
        ("run(IT.getOwnPropertyDescriptor(...all));", Everywhere),
        (
            "run(IT.getOwnPropertyDescriptor(...all, \"save\"));",
            Everywhere,
        ),
        ("run(IT.getOwnPropertyDescriptors(obj));", Everywhere),
        (
            "run(IT.prototype.__lookupGetter__.call(obj, key));",
            Everywhere,
        ),
        ("IT.defineProperty(obj, key, { value: 3 });", Inside),
        ("IT.defineProperty(...all);", Inside),
        ("IT.defineProperties(obj, { [key]: { value: 3 } });", Inside),
        ("IT.defineProperties(obj, all);", Inside),
        ("IT.assign(obj, { [key]: 3 });", Inside),
        ("IT.assign(obj, other);", Inside),
        ("IT.assign(...all);", Inside),
        ("IT.assign(obj, { ...{ [key]: run } });", Inside),
        ("IT.assign(obj, { ...make(key) });", Inside),
        ("IT.assign(obj, { ...other });", Inside),
        ("IT.defineProperties(obj, { ...make(key) });", Inside),
        ("IT.assign(obj, IT.fromEntries([[key, 3]]));", Inside),
        (
            "IT.defineProperties(obj, IT.fromEntries([[key, all]]));",
            Inside,
        ),
        ("IT.defineProperty(...all, \"save\");", Inside),
        ("const define = IT.defineProperty;", Everywhere),
        ("const copy = IT.assign;", Everywhere),
        ("run(IT.defineProperty);", Everywhere),
    ];
    let of_reflect = [
        ("run(IT.get(obj, key));", Everywhere),
        ("run(IT\n  .get(obj, key));", Everywhere),
        ("run(IT?.get(obj, key));", Everywhere),
        ("run(IT[\"get\"](obj, key));", Everywhere),
        ("run(IT.get(...all, \"save\"));", Everywhere),
        ("run(IT.get(obj, /* of */ key));", Everywhere),
        ("run(IT.get.call(null, obj, key));", Everywhere),
        ("run(IT.get.bind(null, obj));", Everywhere),
        ("run(IT.getOwnPropertyDescriptor(obj, key));", Everywhere),
        ("IT.set(obj, key, 3);", Inside),
        ("IT.deleteProperty(obj, key);", Inside),
        ("IT.defineProperty(obj, key, { value: 3 });", Inside),
    ];
    let mut wrong = vec![];
    for (name, uses) in [("Object", &of_object[..]), ("Reflect", &of_reflect[..])] {
        for (before, it) in reached(name) {
            for (code, counts) in uses {
                let code = format!("{before}{}\n", code.replace("IT", &it));
                for is_inside in [true, false] {
                    let (codes, ..) = with_a_read("ts", &code, is_inside)("load");
                    let is_named = codes.iter().any(|code| code == "computed_member");
                    // A name for the whole object counts wherever it is, and so does a value that
                    // may be the object.
                    let expected = is_inside
                        || *counts == Everywhere
                        || !before.is_empty()
                        || it.contains("||")
                        || it.contains('\\');
                    if is_named != expected {
                        wrong.push(format!("{code} inside: {is_inside}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} are wrong: {wrong:#?}", wrong.len());
}

/// What touches no member by a name that is not written.
#[test]
fn exp_cov_003_a_harmless_use_of_the_global_objects_keeps_no_answer_open() {
    let mut wrong = vec![];
    for code in [
        "Object.freeze(obj);",
        "window.Object.freeze(obj);",
        "Object?.keys(obj);",
        "names.map(Object.keys);",
        "Object.create(null);",
        "Object.create(null, { save: { value: 1 } });",
        "Object.assign({}, other);",
        "Object.assign(obj, { save: 1 });",
        "Object.assign({}, { ['save']: 1 });",
        "Object.defineProperty(obj, 'save', { value: 1 });",
        "Object.defineProperties(obj, { save: { value: 1 } });",
        "Object.getOwnPropertyDescriptor(obj, 'save');",
        "Reflect.get(obj, /* of */ 'save');",
        "Reflect.set(obj, 'save', 1);",
        "Reflect.has(obj, key);",
        "Reflect.ownKeys(obj);",
        "Object.prototype.hasOwnProperty.call(obj, key);",
        "Object(obj);",
        "new Object();",
        "if (obj instanceof Object) {}",
        "if (obj.constructor === Object) {}",
        "if (typeof Object === 'function') {}",
        "if (typeof Reflect === 'object') {}",
        "Object.is(obj, other);",
        "Object.prototype.toString.call(obj);",
        "run(obj.constructor.name);",
        "new obj.constructor();",
        "if (obj.constructor === other) {}",
        "class D { constructor() {} }",
        "let x: Object = 1;",
        "let x: { Object: number };",
        "const all = { Object: 1 };",
        "Type.Object({ a: 1 });",
        "if (text === 'Object') {}",
        "switch (text) { case 'Object': break; }",
        "if ('constructor' in obj) {}",
        "const all = { 'Object': 1, \"constructor\": 2 };",
        "let x: 'Object';",
        "Object.assign(obj, { ...{ save: 1 } });",
    ] {
        let (codes, ..) = with_a_read("ts", &format!("{code}\n"), true)("load");
        if codes.iter().any(|code| code == "computed_member") {
            wrong.push(code);
        }
    }
    for code in [
        "import builtins\nbuiltins.print(obj)",
        "import builtins\nbuiltins.getattr(obj, 'save')",
        "import builtins\nhasattr(builtins, key)",
        "import builtins\ngetattr(builtins, 'print')",
        "import builtins\nmock.patch.object(builtins, 'open')",
        "mock.patch('builtins.open')",
        "mock.patch.object(obj, 'save')",
        "mock.patch.multiple(obj, save=1)",
        "monkeypatch.setattr(obj, 'save', key)",
        "monkeypatch.setattr('app.plugins.C', key)",
        "value = config.vars",
        "__builtins__.setattr(obj, 'save', 1)",
        "obj.__setattr__('save', key)",
        "C.__setattr__(obj, 'save', key)",
        "super().__getattribute__('save')",
        "object.__getattribute__(obj, 'save')",
        "obj.__delattr__('save')",
        "if obj.__module__ == 'builtins':\n    pass",
        "if text == 'getattr':\n    pass",
        "hasattr(obj, '__dict__')",
        "from builtins import print, str as text, ValueError",
        "import builtins\nraise builtins.ValueError(builtins.str(builtins.type(obj)))",
        "mock.patch('app.plugins.C')",
        "patch('app.plugins.C', key)",
        "client.patch(f'/items/{key}')",
        "all = {'vars': 1}",
    ] {
        let (codes, ..) = with_a_read("py", &format!("{code}\n"), true)("load");
        if codes.iter().any(|code| code == "computed_member") {
            wrong.push(code);
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// Each way to reach Python's own functions beside each of them. `F` is the function.
#[test]
fn exp_cov_003_a_member_can_be_had_through_each_way_to_the_builtins() {
    let ways = [
        ("", "F"),
        ("import builtins\n", "builtins.F"),
        ("", "__builtins__.F"),
        ("import builtins as b\n", "b.F"),
        ("from builtins import F as own\n", "own"),
        ("own = F\n", "own"),
        ("import builtins\nb = builtins\n", "b.F"),
        ("import builtins\n", "vars(builtins)[\"F\"]"),
        ("import builtins\n", "builtins.__dict__[\"F\"]"),
        ("import builtins\n", "getattr(builtins, \"F\")"),
        ("", "__builtins__[\"F\"]"),
        ("", "globals()[\"__builtins__\"][\"F\"]"),
        ("import sys\n", "sys.modules[\"builtins\"].F"),
        (
            "from importlib import import_module\n",
            "import_module('builtins').F",
        ),
        ("", "__import__(\"builtins\").F"),
        ("import builtins\n", "(builtins).F"),
        ("import builtins\n", "[builtins][0].F"),
        ("import builtins\nclass D:\n    mod = builtins\n", "D.mod.F"),
        (
            "def make():\n    import builtins as b\n    return b\n",
            "make().F",
        ),
        ("from lib import mid\n", "mid.builtins.F"),
        ("", "__builtins__.get(\"F\")"),
        ("", "run.__builtins__[\"F\"]"),
        ("", "F.__call__"),
    ];
    let mut wrong = vec![];
    let mut check = |code: String, is_everywhere: bool| {
        for is_inside in [true, false] {
            let (codes, ..) = with_a_read("py", &code, is_inside)("load");
            let is_named = codes.iter().any(|code| code == "computed_member");
            if is_named != (is_inside || is_everywhere) {
                wrong.push(format!("{code} inside: {is_inside}"));
            }
        }
    };
    for (before, reached) in ways {
        for (function, call, is_kept) in [
            ("getattr", "run(IT(obj, key))\n", true),
            ("vars", "run(IT(obj))\n", true),
            ("setattr", "IT(obj, key, 3)\n", false),
            ("delattr", "IT(obj, key)\n", false),
        ] {
            let call = call.replace("IT", reached);
            let code = format!("{before}{call}").replace('F', function);
            // A use of the module or a new name for the function counts wherever it is.
            let is_direct = matches!(reached, "F" | "builtins.F" | "__builtins__.F");
            check(code, is_kept || !is_direct);
        }
    }
    for (code, is_everywhere) in [
        ("obj.__setattr__(key, \"c\")\n", false),
        ("obj.__setattr__(key, value)\n", false),
        ("C.__setattr__(obj, key, \"c\")\n", false),
        ("object.__setattr__(\"c\", key, \"c\")\n", false),
        ("super().__setattr__(key, \"c\")\n", false),
        ("obj.__setattr__(*both)\n", false),
        ("obj.__setattr__(*first, \"save\", \"c\")\n", false),
        ("obj.__delattr__(key)\n", false),
        ("C.__delattr__(\"c\", key)\n", false),
        ("run(obj.__getattribute__(key))\n", true),
        ("run(C.__getattribute__(\"c\", key))\n", true),
        ("run(obj.__setattr__)\n", true),
        (
            "import inspect\nrun(inspect.classify_class_attrs(C))\n",
            true,
        ),
        ("mock.patch.object(obj, key, 3)\n", false),
        ("mock.patch.object(*both)\n", false),
        ("patch.object(obj, key)\n", false),
        ("mock.patch.multiple(obj, **{key: 3})\n", false),
        ("run(mock.patch.object)\n", true),
        ("monkeypatch.setattr(obj, key, 3)\n", false),
        ("mp.setattr(obj, key, 3)\n", false),
        ("mp.delattr(obj, key)\n", false),
        // The path that `patch` writes to can have the name in a part that is filled in.
        ("patch(f\"{P}.load\")\n", false),
        ("patch(\"%s.load\" % P)\n", false),
        ("patch(P + \".x\")\n", false),
        ("@patch(f\"app.C.{key}\")\ndef test(it):\n    pass\n", false),
        ("mock.patch(\"app.C.\" + key)\n", false),
        ("unittest.mock.patch(target=path)\n", false),
        ("mocker.patch(path)\n", false),
        ("mocker.patch(*all)\n", false),
        // Python's own functions, and all members, by a name that is written.
        (
            "import builtins\nown = getattr(builtins, \"__dict__\")\n",
            true,
        ),
        ("import builtins\nown = getattr(builtins, \"eval\")\n", true),
        ("import builtins\nown = getattr(builtins, \"exec\")\n", true),
        ("own = getattr(operator, \"attrgetter\")\n", true),
        ("own = getattr(operator, 'methodcaller')\n", true),
        ("own = getattr(inspect, \"getmembers\")\n", true),
        ("own = getattr(obj, \"__dict__\")\n", true),
        ("own = attrgetter(\"__dict__\")\n", true),
        ("own = builtins.__getattribute__(\"getattr\")\n", true),
        ("own = methodcaller(\"__getattribute__\", key)\n", true),
        ("own = methodcaller(\"__setattr__\", key, 1)\n", true),
        // Another file can have it as `mid.getattr`.
        ("from builtins import getattr\n", true),
        ("from builtins import print, vars\n", true),
        ("from builtins import (setattr)\n", true),
        ("from builtins import *\n", true),
        // What evaluates code or gives names can give a member too.
        (
            "import builtins\nrun(builtins.eval(\"obj.\" + key))\n",
            true,
        ),
        ("import builtins\nbuiltins.exec(code)\n", true),
        ("import builtins\nrun(builtins.eval)\n", true),
        (
            "import builtins\nrun(builtins.compile(code, \"x\", \"eval\"))\n",
            true,
        ),
        ("import builtins\nrun(builtins.__import__(key))\n", true),
        ("import builtins\nrun(builtins.globals()[key])\n", true),
        ("import builtins\nrun(builtins.unknown)\n", true),
        ("from builtins import eval\n", true),
        ("from builtins import eval as own\n", true),
        ("from builtins import print, exec as own\n", true),
    ] {
        check(code.to_owned(), is_everywhere);
    }
    assert!(wrong.is_empty(), "{} are wrong: {wrong:#?}", wrong.len());
}

/// The name of a member in quotes is kept as it is written, so an escape in it can stand for a digit
/// or a letter of `NaN`.
#[test]
fn exp_cov_003_a_member_whose_name_has_an_escape_may_be_a_number() {
    let mut open = vec![];
    for (member, key) in [
        (r#""\x37""#, "0x7"),
        (r#""\u{37}""#, "8 - 1"),
        (r#""\u004eaN""#, "0 / 0"),
        (r#""-\x49nfinity""#, "-1 / 0"),
        // Without an escape no number is its name.
        (r#""save""#, "0x7"),
    ] {
        let module = format!("export const C = {{ {member}() {{}}, load() {{}} }};\n");
        let main = format!("run(obj[{key}]);\n");
        let files = [
            ("app/plugins.ts", module.as_str()),
            ("app/run.ts", TYPESCRIPT.1),
            ("app/main.ts", &main),
        ];
        let project = resolved("escaped-number", &files);
        let name = if member.contains('\\') {
            member
        } else {
            "save"
        };
        let result = project.ask(in_file(name, "app/plugins.ts"));
        assert_eq!(subjects(&result).len(), 1, "{member}");
        if codes(&result).iter().any(|code| code == "computed_member") {
            open.push(member);
        }
    }
    assert_eq!(open.len(), 4, "{open:?}");
    assert!(!open.contains(&r#""save""#));
}

/// `obj.constructor` is `Object` for an object that no class made.
#[test]
fn exp_cov_003_the_constructor_of_an_object_may_be_the_global_one() {
    for (code, counts) in [
        ("run(obj.constructor.values(obj));\n", Everywhere),
        ("run(({}).constructor.entries(obj));\n", Everywhere),
        ("run(obj[\"constructor\"].values(obj));\n", Everywhere),
        (
            "run(Object.getPrototypeOf({}).constructor.values(obj));\n",
            Everywhere,
        ),
        (
            "run(Object.prototype.constructor.values(obj));\n",
            Everywhere,
        ),
        (
            "const own = obj.constructor;\nrun(own.values(obj));\n",
            Everywhere,
        ),
        ("const { constructor: own } = obj;\n", Everywhere),
        (
            "obj.constructor.defineProperty(obj, key, { value: 3 });\n",
            Inside,
        ),
        ("obj.__defineGetter__(key, run);\n", Everywhere),
    ] {
        for is_inside in [true, false] {
            let (codes, ..) = with_a_read("ts", code, is_inside)("load");
            let is_named = codes.iter().any(|code| code == "computed_member");
            assert_eq!(
                is_named,
                is_inside || counts == Everywhere,
                "{code} {is_inside}"
            );
        }
    }
}

/// A string that is exactly the name of one of these objects can reach it.
#[test]
fn exp_cov_003_the_name_of_a_global_object_in_a_string_reaches_it() {
    let mut wrong = vec![];
    for name in ["Object", "Reflect", "constructor"] {
        for code in [
            "run(globalThis[`IT`].values(obj));",
            "run(globalThis[(\"IT\")].values(obj));",
            "const { \"IT\": own } = globalThis;",
            "const { [\"IT\"]: own } = globalThis;",
            "const { [`IT`]: own } = globalThis;",
            "const own = \"IT\";",
            "const own = Reflect.get(globalThis, \"IT\");",
            "run(Reflect.getOwnPropertyDescriptor(globalThis, 'IT'));",
            "for (const own of [\"IT\"]) run(own);",
            "run(\"IT\" + \"\");",
        ] {
            let code = format!("{}\n", code.replace("IT", name));
            for is_inside in [true, false] {
                let (codes, ..) = with_a_read("ts", &code, is_inside)("load");
                if !codes.iter().any(|code| code == "computed_member") {
                    wrong.push(format!("{code} inside: {is_inside}"));
                }
            }
        }
    }
    for code in [
        "const { __lookupGetter__: own } = obj;\n",
        "const { \"__defineGetter__\": own } = obj;\n",
        "const own = \"__lookupSetter__\";\n",
    ] {
        let (codes, ..) = with_a_read("ts", code, false)("load");
        if !codes.iter().any(|code| code == "computed_member") {
            wrong.push(code.to_owned());
        }
    }
    assert!(wrong.is_empty(), "{} are missed: {wrong:#?}", wrong.len());
}

/// Ways to hand on all of a module, or a member that nobody can tell. Nothing is called.
const HANDS_ON_TYPESCRIPT: &[&str] = &[
    "export function f(k: string) { return ns[k]; }",
    "export function f(k: string) { const { [k]: g } = ns; return g; }",
    "export function f() { const { ...g } = ns; return g; }",
    "export function f() { return Object.values(ns); }",
    "export function f() { return { ...ns }; }",
    "export function f() { return [ns]; }",
    "export function f() { return ns; }",
    "export const f = ns;",
    "export { ns };",
    "export default ns;",
];
const HANDS_ON_PYTHON: &[&str] = &[
    "def f(k):\n    return getattr(ns, k)",
    "def f(k):\n    return ns.__dict__[k]",
    "def f(k):\n    return vars(ns)[k]",
    "def f():\n    return vars(ns)",
    "def f():\n    return [ns]",
    "def f():\n    return ns",
    "KEPT = ns",
    "def f(x=ns):\n    return x",
];

/// `references` also asks for uses as a value. A place in the asked files that hands on the module
/// can be one, and the answer lists none there. So the place is open, with a call or without.
#[test]
fn exp_cov_003_a_place_that_hands_on_the_module_is_open_without_any_call() {
    let (ts, py) = (
        "export function run() {}\nexport function runs() {}\n",
        "def run():\n    pass\n\ndef runs():\n    pass\n",
    );
    // Each way to get the module as `ns`, with the files that it needs.
    let ts_ways = [
        ("import * as ns from './a';", vec![]),
        ("import ns = require('./a');", vec![]),
        (
            "import { inner as ns } from './mid';",
            vec![("app/mid.ts", "export * as inner from './a';\n")],
        ),
        (
            "import * as ns from './mid';",
            vec![("app/mid.ts", "export * from './a';\n")],
        ),
        (
            "import * as ns from './mid';",
            vec![("app/mid.ts", "export { run as go } from './a';\n")],
        ),
    ];
    let py_ways = [
        // Here the module and the package are `app.a` and `app`.
        ("import app.a", vec![]),
        ("import app.a # the package", vec![]),
        ("import app.a as ns", vec![]),
        ("from app import a as ns", vec![]),
        ("from . import a as ns", vec![]),
        (
            "import app.mid as ns",
            vec![("app/mid.py", "from app.a import run\n")],
        ),
        (
            "import app.mid as ns",
            vec![("app/mid.py", "from app.a import *\n")],
        ),
    ];
    let mut wrong = vec![];
    let mut count = 0;
    for (own, extension, ways, uses, reads) in [
        (
            ts,
            "ts",
            &ts_ways[..],
            HANDS_ON_TYPESCRIPT,
            &[
                "export function f() { return ns.other; }",
                "const { other } = ns;\nexport { other };",
                "const { \"other\": taken } = ns;\nexport { taken };",
            ][..],
        ),
        (
            py,
            "py",
            &py_ways[..],
            HANDS_ON_PYTHON,
            &["def f():\n    return ns.other"],
        ),
    ] {
        let (first, twin, user, far) = (
            format!("app/a.{extension}"),
            format!("app/twin.{extension}"),
            format!("app/user.{extension}"),
            format!("lib/user.{extension}"),
        );
        // A Python package can have a file of its own or none.
        let packages: &[bool] = if extension == "py" {
            &[true, false]
        } else {
            &[true]
        };
        let ways = ways
            .iter()
            .flat_map(|way| packages.iter().map(move |has| (way, *has)));
        for ((way, others), has_package) in ways {
            let hands_on_all = way.ends_with("the package");
            for (used, inside) in uses
                .iter()
                .chain(reads)
                .map(|u| (*u, true))
                .chain([(uses[0], false)])
            {
                // `import ns = require(..)` hands the module on by itself, and a quoted key is
                // not looked at.
                let is_read =
                    reads.contains(&used) && !way.contains("ns = ") && !used.contains('"');
                let is_open = inside && !is_read;
                let user = if inside { &user } else { &far };
                if !inside && way.contains("from . ") {
                    continue;
                }
                let way = if inside {
                    (*way).to_owned()
                } else {
                    way.replace("'./", "'../app/")
                };
                let text = match way.contains(" as ns") || way.contains("ns = ") {
                    true => format!("{way}\n{used}\n"),
                    _ if hands_on_all => format!("{way}\n{}\n", used.replace("ns", "app")),
                    false => format!("{way}\n{}\n", used.replace("ns", "app.a")),
                };
                let mut files = vec![
                    (first.as_str(), own),
                    (twin.as_str(), own),
                    (user, text.as_str()),
                ];
                files.extend(others.iter().copied());
                if extension == "py" && has_package {
                    files.push(("app/__init__.py", ""));
                }
                let project = resolved("hands-on", &files);
                // `runs` in the twin has the similar name, and nobody hands on its module. In the
                // whole project the user from outside the folder counts too. Only a package that is
                // handed on has the twin in it as well.
                let everywhere = !is_read;
                for (name, path, scope, is_open) in [
                    ("run", &first, Some("app"), is_open),
                    ("run", &first, None, everywhere),
                    ("runs", &twin, Some("app"), hands_on_all && is_open),
                    ("runs", &twin, None, hands_on_all && everywhere),
                ] {
                    let mut question = in_file(name, path);
                    if let Some(scope) = scope {
                        question = with(question, "scope", json!([scope]));
                    }
                    let result = project.ask(question);
                    count += 1;
                    let places = unresolved(&result).0;
                    let is_named = places.iter().any(|at| at.starts_with(&format!("{user}:")));
                    if (result.status != Status::Complete) != is_open || is_named != is_open {
                        wrong.push(format!(
                            "{name} in {scope:?}, file {has_package}, open = {is_open}: {:?} {places:?} {text}",
                            result.status
                        ));
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {count} wrong: {wrong:#?}",
        wrong.len()
    );
}

/// A load by a computed name may give the module as well. A loader that is only handed on counts
/// too, because the load can be written where nothing shows it: in `map(import_module, names)`,
/// or in another file that imports the loader under another name.
#[test]
fn exp_cov_003_a_load_by_a_computed_name_is_open_without_any_call() {
    let typescript = [
        ("export const f = (k: string) => require(k);", true),
        ("export const f = (k: string) => import(k);", true),
        ("export const f = (k: string) => module.require(k);", true),
        ("export const f = (k: string) => vi.importActual(k);", true),
        ("export const f = (k: string) => vi.importMock(k);", true),
        (
            "export const f = (k: string) => jest.requireActual(k);",
            true,
        ),
        ("export const all = import.meta.glob('./*.ts');", true),
        ("export const all = import.meta.webpackContext('./');", true),
        ("export const load = require;", true),
        ("export const load = module.require;", true),
        ("export const load = import.meta.glob;", true),
        ("export const load = vi.importActual;", true),
        ("export const load = jest.requireActual;", true),
        ("export const all = names.map(vi.importMock);", true),
        ("const { requireMock } = jest;", true),
        ("const { importActual: load } = vi;", true),
        ("export { createRequire } from 'module';", true),
        ("export { createRequire as make } from 'module';", true),
        ("export { other } from 'module';", false),
        ("export const load = vi.importOther;", false),
        ("vi.importActual('./b');", false),
        ("export const f = (x: any) => typeof x.require;", false),
        (
            "import { createRequire } from 'module';\nexport const load = createRequire(import.meta.url);",
            true,
        ),
    ];
    let python = [
        ("from pickle import *\nKEPT = loads(data)", true),
        (
            "from importlib import import_module\ndef f(k):\n    return import_module(k)",
            true,
        ),
        (
            "from importlib import import_module as im\ndef f(k):\n    return im(k)",
            true,
        ),
        ("def f(k):\n    return __import__(k)", true),
        ("import sys\ndef f(k):\n    return sys.modules[k]", true),
        ("import sys\ndef f(k):\n    return sys.modules.get(k)", true),
        ("import sys\nTABLE = sys.modules", true),
        (
            "import runpy\ndef f(k):\n    return runpy.run_module(k)",
            true,
        ),
        (
            "import inspect\ndef f(x):\n    return inspect.getmodule(x)",
            true,
        ),
        ("def f(x):\n    return x.__globals__", true),
        ("import importlib\nLOAD = importlib.import_module", true),
        ("from importlib import import_module as im", true),
        (
            "from importlib import import_module\nKEPT = list(map(import_module, names))",
            true,
        ),
        ("import sys\nS = sys\nKEPT = S.modules[name]", true),
        ("LOAD = __import__", true),
        ("import importlib\nLIB = importlib", true),
        ("import sys\nKEPT = sys", true),
        ("import inspect\nLOAD = inspect.getmodule", true),
        ("import sys\nKEPT = sys.path", false),
        ("import inspect\nKEPT = inspect.getfile", false),
    ];
    let typescript = typescript.map(|case| ("ts", "export function run() {}\n", case));
    let python = python.map(|case| ("py", "def run():\n    pass\n", case));
    let mut wrong = vec![];
    for (extension, own, (code, is_open)) in typescript.into_iter().chain(python) {
        // At the top of the project and in a folder that the question is about.
        for (folder, scope) in [("", None), ("app/", Some("app"))] {
            let (first, user) = (
                format!("{folder}a.{extension}"),
                format!("{folder}user.{extension}"),
            );
            let text = format!("{code}\n");
            let project = resolved("loads", &[(&first, own), (&user, &text)]);
            let mut question = in_file("run", &first);
            if let Some(scope) = scope {
                question = with(question, "scope", json!([scope]));
            }
            let result = project.ask(question);
            let places = unresolved(&result).0;
            let is_named = places.iter().any(|at| at.starts_with(&format!("{user}:")));
            if (result.status != Status::Complete) != is_open || is_named != is_open {
                wrong.push(format!(
                    "{folder} open = {is_open}: {:?} {places:?} {code}",
                    result.status
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// `import ns = require(..)`, a quoted key in a pattern, and an export under a quoted name. None of
/// them may hide a use.
#[test]
fn exp_cov_003_a_required_module_and_a_quoted_key_hide_no_use() {
    let own = "export function run() {}\n";
    let inner = Some(("app/mid.ts", "export * as inner from './a';\n"));
    let quoted = Some(("app/mid.ts", "export * as 'inner' from './a';\n"));
    let dashed = Some(("app/mid.ts", "export * as 'in-ner' from './a';\n"));
    let spaced = Some(("app/mid.ts", "export * as 'in ner' from './a';\n"));
    let accented = Some(("app/mid.ts", "export * as 'innér' from './a';\n"));
    let renamed = Some(("app/mid.ts", "export { run as go } from './a';\n"));
    let nested = "export namespace N {\n  export function run() {}\n}\n";
    let default = "export default function run() {}\n";
    let whole = "function run() {}\nexport = run;\n";
    let cases = [
        // What the module is, a file between, what it is imported from, and what the user does.
        (own, None, "./a", "ns.run();"),
        (own, None, "./a", "export const f = ns.run;"),
        (own, None, "./a", "ns['run']();"),
        (own, None, "./a", "ns?.run();"),
        (own, None, "./a", "const { run } = ns;\nrun();"),
        (own, None, "./a", "const { run: go } = ns;\ngo();"),
        (own, None, "./a", "const { 'run': go } = ns;\ngo();"),
        (
            own,
            None,
            "./a",
            "const { 'run': go } = ns;\nexport { go };",
        ),
        (own, None, "./a", "let go;\n({ 'run': go } = ns);\ngo();"),
        (own, None, "./a", "const { 'r\\u0075n': go } = ns;\ngo();"),
        (own, None, "./a", "const { ['run']: go } = ns;\ngo();"),
        (
            own,
            None,
            "./a",
            "const { 'other': x, ...go } = ns;\nexport { go };",
        ),
        (own, None, "./a", "export = ns;"),
        (own, None, "./a", "export { ns as other };"),
        (own, None, "./a", "export const f = (ns as any)[key];"),
        (own, None, "./a", "export const f = ns![key];"),
        (own, None, "./a", "export const f = ns?.[key];"),
        (own, None, "./a", "export const f = (ns)[key];"),
        (own, None, "./a", "for (const k in ns) keep(ns[k]);"),
        (own, None, "./a", "export const f = { ns };"),
        (own, None, "./a", "keep(ns);"),
        (
            own,
            None,
            "./a",
            "export const f = () => { const m = ns; return m; };",
        ),
        (own, inner, "./mid", "export const f = ns.inner;"),
        (own, inner, "./mid", "export const f = ns.inner[key];"),
        (own, inner, "./mid", "ns.inner[key]();"),
        (own, inner, "./mid", "ns.inner.run();"),
        (
            own,
            inner,
            "./mid",
            "const { inner } = ns;\nexport { inner };",
        ),
        (own, inner, "./mid", "const { inner: m } = ns;\nm[key]();"),
        (own, inner, "./mid", "const { 'inner': m } = ns;\nm[key]();"),
        (
            own,
            inner,
            "./mid",
            "const { 'inner': m } = ns;\nexport { m };",
        ),
        (
            own,
            inner,
            "./mid",
            "const { 'inner': { ...m } } = ns;\nexport { m };",
        ),
        (
            own,
            inner,
            "./mid",
            "const { 'inner': { [key]: m } } = ns;\nexport { m };",
        ),
        // A name that has to be quoted. The open call can be one of what is handed on.
        (
            own,
            dashed,
            "./mid",
            "const { 'in-ner': m } = ns;\nexport const f = m[key];\nother.go();",
        ),
        (
            own,
            dashed,
            "./mid",
            "const { 'in-ner': m } = ns;\nexport { m };\nother.go();",
        ),
        (
            own,
            spaced,
            "./mid",
            "const { 'in ner': m } = ns;\nexport const f = m[key];\nother.go();",
        ),
        (
            own,
            accented,
            "./mid",
            "const { 'innér': m } = ns;\nexport const f = m[key];\nother.go();",
        ),
        (
            own,
            quoted,
            "./mid",
            "const { 'inner': m } = ns;\nexport const f = m[key];\nother.go();",
        ),
        (
            own,
            quoted,
            "./mid",
            "const { 'inner': m = 0 } = ns;\nexport { m };\nother.go();",
        ),
        (own, inner, "./mid", "import m = ns.inner;\nexport { m };"),
        (own, renamed, "./mid", "ns.go();"),
        (own, renamed, "./mid", "const { 'go': m } = ns;\nm();"),
        (own, renamed, "./mid", "export const f = ns.go;"),
        (nested, None, "./a", "ns.N.run();"),
        (nested, None, "./a", "export const f = ns.N;"),
        (nested, None, "./a", "const { 'N': m } = ns;\nexport { m };"),
        (nested, None, "./a", "import m = ns.N;\nexport { m };"),
        (nested, None, "./a", "import m = ns.N;\nm[key]();"),
        (default, None, "./a", "ns.default();"),
        (default, None, "./a", "const { 'default': m } = ns;\nm();"),
        (
            default,
            None,
            "./a",
            "const { 'default': m } = ns;\nexport { m };",
        ),
        (whole, None, "./a", "ns();"),
        (whole, None, "./a", "new ns();"),
        (whole, None, "./a", "export const f = ns;"),
        (whole, None, "./a", "export const f = ns.bind(null);"),
        (whole, None, "./a", "ns.call(null);"),
    ];
    let mut wrong = vec![];
    for (own, between, from, uses) in cases {
        for way in [
            format!("import ns = require('{from}');"),
            format!("import * as ns from '{from}';"),
        ] {
            // Only the first way can name what a file is as a whole.
            if own == whole && way.contains(" * ") {
                continue;
            }
            let user = format!("{way}\n{uses}\n");
            let mut files = vec![("app/a.ts", own), ("app/user.ts", user.as_str())];
            files.extend(between);
            let project = resolved("hidden-use", &files);
            for scope in [None, Some("app")] {
                let mut question = in_file("run", "app/a.ts");
                if let Some(scope) = scope {
                    question = with(question, "scope", json!([scope]));
                }
                let result = project.ask(question);
                let is_shown = sites(&result).iter().any(|s| s.contains("app/user.ts"));
                if result.status == Status::Complete && !is_shown {
                    wrong.push(format!("{scope:?} {:?} {user}", sites(&result)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} hide a use: {wrong:#?}", wrong.len());
}

/// Other ways to take a module whole, in which no name for it is used as a value.
#[test]
fn exp_cov_003_a_module_that_is_held_without_a_name_is_open_without_any_call() {
    let python = [
        ("class Box:\n    from app import a", true),
        ("class Box:\n    import app.a as held", true),
        ("def f():\n    from app import a\n    return locals()", true),
        ("def f():\n    from app import a\n    return vars()", true),
        ("from app import a\nKEPT = globals()", true),
        ("SETTINGS = ['app.a']", true),
        ("import sys\nKEPT = sys.modules['app.a']", true),
        ("KEPT = __import__('app.a')", true),
        ("import sys\nKEPT = sys.modules['app.other']", false),
        ("def f():\n    from app import a\n    return a.other", false),
        ("class Box:\n    from app import twin", false),
        ("def f():\n    from app import a", false),
    ];
    let typescript = [
        ("export const kept = require('./a');", true),
        ("export const kept = import('./a');", true),
        ("export * as inner from './a';", false),
        ("export * from './a';", false),
        (
            "import * as ns from './a';\nnamespace N {\n  export import other = ns;\n}",
            true,
        ),
        (
            "import * as ns from './a';\nexport const kept: typeof ns = null;",
            false,
        ),
        // Such an import counts by itself, whatever its file does with the name.
        (
            "import ns = require('./a');\nexport const kept: typeof ns = null;",
            true,
        ),
        (
            "import ns = require('./a');\nexport let kept: ns.Other;",
            true,
        ),
        ("export const kept = keep('./a');", true),
        ("import './a';", false),
    ];
    let mut wrong = vec![];
    let python = python.map(|case| ("py", "def run():\n    pass\n", case));
    let typescript = typescript.map(|case| ("ts", "export function run() {}\n", case));
    for (extension, own, (code, is_open)) in python.into_iter().chain(typescript) {
        let (first, twin, user) = (
            format!("app/a.{extension}"),
            format!("app/twin.{extension}"),
            format!("app/user.{extension}"),
        );
        let text = format!("{code}\n");
        let mut files = vec![(first.as_str(), own), (twin.as_str(), own), (&user, &text)];
        if extension == "py" {
            files.push(("app/__init__.py", ""));
        }
        // Its last file is the package's own, and Python can do without.
        for scope in [None, Some("app"), Some("app without a file")] {
            let without = scope == Some("app without a file");
            if without && extension != "py" {
                continue;
            }
            let files = &files[..files.len() - usize::from(without)];
            let project = resolved("held", files);
            let scope = scope.map(|_| "app");
            let mut question = in_file("run", &first);
            if let Some(scope) = scope {
                question = with(question, "scope", json!([scope]));
            }
            let result = project.ask(question);
            let places = unresolved(&result).0;
            let is_named = places.iter().any(|at| at.starts_with(&format!("{user}:")));
            if (result.status != Status::Complete) != is_open || is_named != is_open {
                wrong.push(format!(
                    "{scope:?} open = {is_open}: {:?} {places:?} {:?} {code}",
                    result.status,
                    codes(&result)
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// Text that is run can use anything, so no answer is complete where a function that runs text is
/// called, or `eval` is kept. `evals` is the similar name (ZEXP-148).
#[test]
fn exp_cov_002_text_that_is_run_can_use_anything_however_it_is_run() {
    let typescript = [
        ("eval(key)", true),
        ("(eval)(key)", true),
        ("(0, eval)(key)", true),
        ("eval?.(key)", true),
        ("eval.call(null, key)", true),
        ("[key].map(eval)", true),
        ("new Function(key)", true),
        ("new Function('return this')()[key]", true),
        ("Function('return this')()", true),
        ("Function(key)", true),
        ("(Function)(key)()", true),
        ("(Function as any)(key)()", true),
        ("new (Function)(key)()", true),
        ("(0, Function)(key)()", true),
        ("(Functions as any)(key)()", false),
        ("(Function as any)", false),
        // As in `ssrCompile.ts` of vue-core, line 92, where it is the only such code in its folder.
        (
            "(cache[key] = Function('require', code)(fakeRequire))",
            true,
        ),
        (
            "(cache.key = Functions('require', code)(fakeRequire))",
            false,
        ),
        ("evals(key)", false),
        ("window.evals(key)", false),
        ("new Functions(key)", false),
        ("{ type: Function }", false),
        ("(x: any) => x instanceof Function", false),
        ("(g: Function) => g", false),
        ("Function.prototype.toString", false),
    ];
    let python = [
        ("eval(key)", true),
        ("exec(key)", true),
        ("eval(key)()", true),
        ("list(map(eval, keys))", true),
        ("evals(key)", false),
        ("builtins.evals(key)", false),
    ];
    let typescript = typescript.map(|(code, open)| (format!("export const f = {code};\n"), open));
    let python = python.map(|(code, open)| (format!("import builtins\nF = {code}\n"), open));
    let own = ["export function run() {}\n", "def run(): pass\n"];
    let mut wrong = vec![];
    for (language, cases) in [("ts", &typescript[..]), ("py", &python[..])] {
        let own = own[usize::from(language == "py")];
        let (first, user) = (format!("a.{language}"), format!("user.{language}"));
        for (code, is_open) in cases {
            let files = [(first.as_str(), own), (user.as_str(), code.as_str())];
            let result = resolved("run-text", &files).ask(in_file("run", &first));
            if (result.status != Status::Complete) != *is_open {
                wrong.push(format!("open = {is_open}: {:?} {code}", result.status));
            }
        }
    }
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// What a script declares at its top is a member of the global object. So a place that takes a
/// member from that by a computed name, or hands the object on, can use it without any call.
#[test]
fn exp_cov_003_a_place_that_hands_on_the_global_object_is_open_without_any_call() {
    let of_the_object = [
        ("export const f = (k: string) => WINDOW[k];", true),
        ("export const f = (k: string) => (WINDOW as any)[k];", true),
        ("export const f = (k: string) => WINDOW.window[k];", true),
        ("export const f = () => WINDOW;", true),
        ("export const f = () => ({ ...WINDOW });", true),
        ("export const f = () => Object.values(WINDOW);", true),
        (
            "export const f = (k: string) => { const { [k]: g } = WINDOW; return g; };",
            true,
        ),
        (
            "export const f = () => { const { ...g } = WINDOW; return g; };",
            true,
        ),
        ("export const kept = [WINDOW];", true),
        ("export const f = () => WINDOW.other;", false),
        ("export const f = () => WINDOW['other'];", false),
        // Whatever the name is: `Array.constructor` runs text, and `Image` has the page's window.
        ("const { other } = WINDOW;\nexport { other };", true),
        ("const { 'other': g } = WINDOW;\nexport { g };", true),
        (
            "const { Array: x } = WINDOW;\nexport const f = x.constructor(key)();",
            true,
        ),
        (
            "const { parent: w } = WINDOW;\nexport const f = w[key];",
            true,
        ),
        (
            "const { eval: x } = WINDOW;\nexport const f = x(key);",
            true,
        ),
        ("const { other = WINDOW } = given;\nexport { other };", true),
        ("let w;\n({ ...w } = WINDOW);\nexport { w };", true),
        ("export const f = (k: string) => { WINDOW[k] = 1; };", false),
        ("export const f = typeof WINDOW === 'undefined';", false),
        ("export const f = (w: typeof WINDOW) => w.other;", false),
    ];
    let names = [
        "window",
        "globalThis",
        "self",
        "global",
        "frames",
        "parent",
        "top",
    ];
    let mut cases: Vec<_> = names
        .iter()
        .flat_map(|object| of_the_object.map(|(code, open)| (code.replace("WINDOW", object), open)))
        .collect();
    // In another script `this` is the object as well.
    cases.push(("const kept = this;".into(), true));
    cases.push(("const kept = window[key];".into(), true));
    // The object's name in an escape.
    cases.push((
        "export const f = (k: string) => wind\\u006fw[k];".into(),
        true,
    ));
    let mut wrong = vec![];
    for (code, is_open) in cases {
        let code = format!("{code}\n");
        let files = [
            (
                "app/a.ts",
                "function run() {}\nnamespace Inner {\n  export function walk() {}\n}\n",
            ),
            ("app/module.ts", "export function runs() {}\n"),
            ("app/user.ts", &code),
        ];
        let project = resolved("globals", &files);
        for scope in [None, Some("app")] {
            for (name, path, is_open) in [
                ("run", "app/a.ts", is_open),
                ("walk", "app/a.ts", is_open),
                ("runs", "app/module.ts", false),
            ] {
                let mut question = in_file(name, path);
                if let Some(scope) = scope {
                    question = with(question, "scope", json!([scope]));
                }
                let result = project.ask(question);
                let places = unresolved(&result).0;
                let is_named = places.iter().any(|at| at.starts_with("app/user.ts:"));
                if (result.status != Status::Complete) != is_open || is_named != is_open {
                    wrong.push(format!(
                        "{name} in {scope:?}, open = {is_open}: {:?} {places:?} {code}",
                        result.status
                    ));
                }
            }
        }
    }
    // Outside the asked folder it is no use there, and no call can receive it.
    let files = [
        ("app/a.ts", "function run() {}\n"),
        (
            "lib/user.ts",
            "export const f = (k: string) => window[k];\n",
        ),
    ];
    let project = resolved("globals-outside", &files);
    let result = project.ask(with(in_file("run", "app/a.ts"), "scope", json!(["app"])));
    if result.status != Status::Complete {
        wrong.push(format!("outside: {:?}", codes(&result)));
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// A window has itself as `frames`, and the window around it as `parent` and `top` (ZEXP-171).
/// Each is an everyday name of a variable too, and as with `self` no binding is looked for. `load`
/// is the script's function and `loads` the similarly named one. A place in `user.ts` that can use
/// `load` is named; where nothing there can, the answer is `complete`.
#[test]
fn exp_cov_003_a_window_name_counts_as_the_global_object_whoever_binds_it() {
    let counts = [
        "export function get(): any { return NAME; }",
        "export const f = () => keep(window.NAME);",
        "export const f = () => keep(window['NAME']);",
        "export const f = () => keep(self.NAME);",
        "export const f = () => keep(global.NAME.window);",
        "declare const NAME: any;\nexport const f = () => keep(NAME);",
        "export class C { NAME() {} go() { keep(NAME); } }",
        // Any member of the language's `Math` can be written through it.
        "export const f = (k: string) => { NAME.Math[k] = make; };\nexport const g = () => Math.load();",
        "export const f = (k: string) => { window.NAME.Math[k] = make; };\nexport const g = () => Math.load();",
        // The file's own names. They are no window, and this is the price of not looking.
        "export const f = (NAME: any) => keep(NAME);",
        "export const f = () => { const { NAME } = make(); keep({ NAME }); };",
        "import { NAME } from 'x';\nexport const f = () => keep(NAME);",
        "export class C { go() { const self = this; keep(self.NAME); } }",
        "export const f = () => NAME();",
    ];
    let takes_nothing = [
        "export const f = (j: any) => keep(j.NAME);",
        "export class C { NAME: any; go() { keep(this.NAME); } }",
        "export const f = () => keep({ NAME: 1 });",
        "export const f = () => keep(NAME.location);",
        // A write is looked up as the resolver binds the name.
        "export const f = (NAME: any, k: string) => { NAME.Math[k] = make; };\nexport const g = () => Math.load();",
    ];
    let mut wrong = vec![];
    for name in ["frames", "parent", "top"] {
        let open = counts.iter().map(|code| (code, true));
        let closed = takes_nothing.iter().map(|code| (code, false));
        for (code, is_open) in open.chain(closed) {
            let code = format!("{}\n", code.replace("NAME", name));
            let files = [
                ("app/a.ts", "function load() {}\nfunction loads() {}\n"),
                ("app/user.ts", &code),
            ];
            let result = resolved("window-names", &files).ask(in_file("load", "app/a.ts"));
            let places = unresolved(&result).0;
            let is_named = places.iter().any(|at| at.starts_with("app/user.ts:"));
            if (result.status != Status::Complete) != is_open || is_named != is_open {
                wrong.push(format!(
                    "open = {is_open}: {:?} {places:?} {code}",
                    result.status
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// One more name for the global object must close no answer (ZEXP-171): what stands under
/// `window.parent` can still be an object of the project, or a script's own `parent`.
#[test]
fn exp_cov_003_a_call_through_a_window_name_stays_open() {
    let mut wrong = vec![];
    for name in ["frames", "parent", "top"] {
        for (own, asked, code) in [
            (
                "export class A { load() {} loads() {} }\n",
                "load",
                "window.NAME.load();",
            ),
            (
                "export function load() {}\nexport function loads() {}\n",
                "load",
                "globalThis.NAME.load();",
            ),
            (
                "export class A { load() {} loads() {} }\n",
                "load",
                "keep(window.NAME.load);",
            ),
            ("function NAME() {}\n", "NAME", "window.NAME();"),
        ] {
            let own = own.replace("NAME", name);
            let code = format!(
                "export const f = () => {{ {} }};\n",
                code.replace("NAME", name)
            );
            let files = [("app/a.ts", own.as_str()), ("app/user.ts", &code)];
            let asked = asked.replace("NAME", name);
            let result = resolved("window-calls", &files).ask(in_file(&asked, "app/a.ts"));
            if result.status == Status::Complete {
                wrong.push(format!("{asked}: {code}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// Taking a written name out of the global object is no computed read, and it hides no use of the
/// function with that name.
#[test]
fn exp_cov_003_a_written_name_out_of_the_global_object_hides_no_use() {
    let takes = [
        "const { run: go } = window;",
        "const { 'run': go } = window;",
        "const { run: go = other } = window;",
        "const { window: { run: go } } = window;",
        "const { window: { [key]: go } } = window;",
        "const { Inner: { run: go } } = window;",
        "const { Inner: go } = window;",
        "const { 'Inner': go } = window;",
        "const { run: go } = window as any;",
        "const { run: go } = (globalThis);",
        "const { r\\u0075n: go } = window;",
        "const { ...go } = window;",
        "const go = window.run;",
        "const go = window['run'];",
        "const { run: go } = window || {};",
    ];
    let mut wrong = vec![];
    for own in [
        "function run() {}\n",
        "namespace Inner {\n  export function run() {}\n}\n",
    ] {
        // What the script does not have is not taken from it.
        let is_inner = own.contains("Inner");
        for code in takes {
            if code.contains("Inner") != is_inner
                && !code.contains("...")
                && !code.contains("[key]")
            {
                continue;
            }
            for user in ["app/user.ts", "lib/user.ts"] {
                let gives = format!("{code}\nexport {{ go }};\n");
                let from = if user.starts_with("lib") {
                    "../lib/user"
                } else {
                    "./user"
                };
                for call in [
                    "go();",
                    "go.run();",
                    "go[key]();",
                    "export const kept = go;",
                ] {
                    let main = format!("import {{ go }} from '{from}';\n{call}\n");
                    let files = [("app/a.ts", own), (user, &gives), ("app/main.ts", &main)];
                    let project = resolved("globals-taken", &files);
                    for scope in [None, Some("app")] {
                        // The use is where the value is taken. To keep the variable that has it
                        // is a use of the variable.
                        let is_taken_outside = user.starts_with("lib") && scope.is_some();
                        if is_taken_outside && call.contains("kept") {
                            continue;
                        }
                        let mut question = in_file("run", "app/a.ts");
                        if let Some(scope) = scope {
                            question = with(question, "scope", json!([scope]));
                        }
                        let result = project.ask(question);
                        if result.status == Status::Complete && sites(&result).is_empty() {
                            wrong.push(format!(
                                "{scope:?} {user}: {code} {call} is_inner {is_inner}"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} hide a use: {wrong:#?}", wrong.len());
}

/// A package without an `__init__.py` is no module of the index, and neither is a file behind a path
/// that a build tool maps. The answer names each place for the first. For the second it is partial,
/// and names one import or the definition.
#[test]
fn exp_cov_003_a_module_without_a_file_that_is_handed_on_is_open_without_any_call() {
    /// A name, the file of `run`, the other files, and those that the answer has to name.
    type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a [&'a str]);
    let own = "def run():\n    pass\n";
    let cases: &[Case] = &[
        (
            "another module",
            "app/a.py",
            &[
                ("app/b.py", ""),
                ("app/user.py", "import app.b\ndef f():\n    return app\n"),
            ],
            &["app/user.py"],
        ),
        (
            "two users",
            "app/a.py",
            &[
                ("app/user.py", "import app.a\ndef f():\n    return app\n"),
                ("app/second.py", "import app.a\nKEPT = app\n"),
            ],
            &["app/user.py", "app/second.py"],
        ),
        (
            "one in, one out",
            "app/a.py",
            &[
                ("lib/user.py", "import app.a\ndef f():\n    return app\n"),
                ("app/second.py", "import app.a\nKEPT = app\n"),
            ],
            &["app/second.py"],
        ),
        (
            "nested, outer",
            "app/sub/a.py",
            &[(
                "app/user.py",
                "import app.sub.a\ndef f():\n    return app\n",
            )],
            &["app/user.py"],
        ),
        (
            "nested, inner",
            "app/sub/a.py",
            &[(
                "app/user.py",
                "import app.sub.a\ndef f():\n    return app.sub\n",
            )],
            &["app/user.py"],
        ),
        (
            "nested, other module",
            "app/sub/a.py",
            &[
                ("app/b.py", ""),
                ("app/user.py", "import app.b\ndef f():\n    return app\n"),
            ],
            &["app/user.py"],
        ),
        (
            "as p",
            "app/sub/a.py",
            &[(
                "app/user.py",
                "import app.sub as p\ndef f():\n    return p\n",
            )],
            &["app/user.py"],
        ),
        (
            "from app import sub",
            "app/sub/a.py",
            &[(
                "app/user.py",
                "from app import sub\ndef f():\n    return sub\n",
            )],
            &["app/user.py"],
        ),
        (
            "import app",
            "app/a.py",
            &[("app/user.py", "import app\ndef f():\n    return app\n")],
            &["app/user.py"],
        ),
        (
            "import app, computed",
            "app/a.py",
            &[(
                "app/user.py",
                "import app\ndef f(k):\n    return getattr(app, k)\n",
            )],
            &["app/user.py"],
        ),
        (
            "through a file",
            "app/a.py",
            &[
                ("app/mid.py", "import app.a\n"),
                (
                    "app/user.py",
                    "from app.mid import app as p\ndef f():\n    return p\n",
                ),
            ],
            &["app/user.py"],
        ),
        (
            "through a file as whole",
            "app/a.py",
            &[
                ("app/mid.py", "import app.a\n"),
                (
                    "app/user.py",
                    "from app import mid\ndef f():\n    return mid\n",
                ),
            ],
            &["app/user.py"],
        ),
        (
            "through a file outside",
            "app/a.py",
            &[
                ("lib/mid.py", "import app.a\n"),
                (
                    "app/user.py",
                    "from lib import mid\ndef f():\n    return mid.app\n",
                ),
            ],
            &["app/user.py"],
        ),
        (
            "member of a file outside",
            "app/a.py",
            &[
                ("lib/mid.py", "import app.a\n"),
                (
                    "app/user.py",
                    "from lib.mid import app\ndef f():\n    return app\n",
                ),
            ],
            &["app/user.py"],
        ),
        (
            "control: other package",
            "app/a.py",
            &[
                ("other/b.py", ""),
                (
                    "app/user.py",
                    "import other.b\ndef f():\n    return other\n",
                ),
            ],
            &[],
        ),
        (
            "control: written",
            "app/a.py",
            &[(
                "app/user.py",
                "import app.a\ndef f():\n    return app.a.other\n",
            )],
            &[],
        ),
        (
            "control: outside",
            "app/a.py",
            &[("lib/user.py", "import app.a\ndef f():\n    return app\n")],
            &[],
        ),
        (
            "from . import sub",
            "app/sub/a.py",
            &[(
                "app/user.py",
                "from . import sub\ndef f():\n    return sub\n",
            )],
            &["app/user.py"],
        ),
        (
            "a module that the resolver does not find, through a file outside",
            "app/deep/a.py",
            &[
                ("lib/mid.py", "import deep.a\n"),
                (
                    "app/user.py",
                    "from lib import mid\ndef f():\n    return mid.deep\n",
                ),
            ],
            &["app/deep/a.py"],
        ),
    ];
    let mut wrong = Vec::new();
    for (root, has_files) in [
        ("", "all"),
        ("", "none"),
        ("", "outer"),
        ("src/", "all"),
        ("src/", "none"),
        ("src/", "outer"),
    ] {
        for (name, a, others, open) in cases {
            let mut files = vec![(format!("{root}{a}"), own)];
            files.extend(others.iter().map(|(p, text)| (format!("{root}{p}"), *text)));
            if has_files != "none" {
                let folders = files.iter().filter_map(|(path, _)| path.rsplit_once('/'));
                let folders: BTreeSet<_> = folders.map(|(folder, _)| folder.to_owned()).collect();
                // With `outer`, a package inside another one has none.
                let folders = folders.iter().filter(|f| {
                    has_files == "all" || f.trim_start_matches(root).matches('/').count() == 0
                });
                files.extend(folders.map(|f| (format!("{f}/__init__.py"), "")));
            }
            let files: Vec<_> = files.iter().map(|(p, text)| (p.as_str(), *text)).collect();
            let project = resolved("without-a-file", &files);
            let question = in_file("run", &format!("{root}{a}"));
            let result = project.ask(with(question, "scope", json!([format!("{root}app")])));
            let places = unresolved(&result).0;
            let is_named = |path: &str| {
                let path = format!("{root}{path}:");
                places.iter().any(|at| at.starts_with(&path))
            };
            if (result.status == Status::Complete) != open.is_empty()
                || !open.iter().all(|path| is_named(path))
            {
                wrong.push(format!(
                    "{root} {has_files} {name}: {:?} {places:?}",
                    result.status
                ));
            }
        }
    }
    let (first, second) = (
        "import * as ns from '@/a';\nexport const kept = ns;\n",
        "import * as ns from '@/a';\nexport const other = ns;\n",
    );
    for user in ["app/user.ts", "aaa/user.ts"] {
        let files = [
            ("app/a.ts", "export function run() {}\n"),
            (user, first),
            ("app/v.ts", second),
        ];
        let project = resolved("without-a-file", &files);
        let result = project.ask(with(in_file("run", "app/a.ts"), "scope", json!(["app"])));
        let places = unresolved(&result).0;
        if result.status != Status::Partial || places.is_empty() {
            wrong.push(format!("{user}: {:?} {places:?}", result.status));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// At the top of a project, and in a folder that the question is about.
const LAYOUTS: [(&str, Option<&str>); 2] = [("", None), ("app/", Some("app"))];

/// The question about `name` in `file`, about `scope` where one is given.
fn asked_in(name: &str, file: &str, scope: Option<&str>) -> Value {
    let question = in_file(name, file);
    match scope {
        Some(scope) => with(question, "scope", json!([scope])),
        None => question,
    }
}

/// A file of another language that comes or goes leaves the answer as it was, and an updated
/// index says the same as a new one (EXP-ACC-002, EXP-FRESH-001, ZEXP-142).
#[test]
fn exp_fresh_001_a_class_of_another_language_changes_no_answer() {
    for (folder, scope) in LAYOUTS {
        let (first, other) = (format!("{folder}a.rs"), format!("{folder}b.ts"));
        let rs = (
            first.as_str(),
            "struct A;\nimpl A {\n    fn load(&self) {}\n    fn run(&self) { self.load() }\n}\n",
        );
        let ts = (
            other.as_str(),
            "export class B extends make() { load() {} }\n",
        );
        let asked = |project: &Project| {
            let result = project.ask(asked_in("load", rs.0, scope));
            let answer = serde_json::to_value(result).unwrap();
            (answer["answer"].clone(), answer["completeness"].clone())
        };
        let alone = asked(&super::records::resolved("language", &[rs]));
        let both = super::records::resolved("language", &[rs, ts]);
        assert_eq!(asked(&both), alone);
        let update = |project: &Project| {
            let updater = zexplore_index::update::Updater {
                worktree: zexplore_index::worktree::Worktree {
                    root: project.engine.worktree.root.clone(),
                    grant: zexplore_index::worktree::Scope::whole(),
                    outer_ignore_rules: String::new(),
                },
                index: project.engine.index.clone(),
            };
            updater.update(Default::default()).unwrap();
        };
        let mut changed = super::records::resolved("language", &[rs]);
        changed.write(ts.0, ts.1);
        update(&changed);
        changed.engine.configuration = both.engine.configuration.clone();
        assert_eq!(asked(&changed), alone);
        std::fs::remove_file(changed.engine.worktree.root.join(ts.0)).unwrap();
        update(&changed);
        assert_eq!(asked(&changed), alone);
    }
}

/// `patch` under another name and `mocker.spy` write a member as `patch` does, and `entry_points`
/// loads whatever it is called on (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_a_member_written_by_another_name_is_counted() {
    // `load` is a member, which a write by a computed name may mean, and `parse` a function of the
    // module, which a load by a computed name may reach.
    let k = "class K:\n    def load(self):\n        pass\n\n    def loads(self):\n        pass\n\n\
             def parse():\n    pass\n";
    let mid = "from importlib import metadata\nV = metadata.version('x')\n";
    let forms = [
        (
            "from unittest.mock import patch as p\ndef go(name):\n    p(name)\n",
            false,
        ),
        (
            "from unittest.mock import patch as p\ndef go(key):\n    p.object(K, key)\n",
            false,
        ),
        (
            "from mock import patch as p\ndef go(all):\n    p.multiple(K, **all)\n    p.object(K, *all)\n",
            false,
        ),
        ("def go(mocker, key):\n    mocker.spy(K, key)\n", false),
        (
            "def go(module_mocker, key):\n    module_mocker.spy(K, key)\n",
            false,
        ),
        (
            "from .mid import metadata\ndef go():\n    metadata.entry_points()\n",
            false,
        ),
        (
            "from .mid import metadata as m\ndef go():\n    m.entry_points(group='x')\n",
            false,
        ),
        (
            "from . import mid\ndef go():\n    mid.metadata.entry_points()\n",
            false,
        ),
        (
            "from unittest.mock import patch as p\ndef go():\n    p('os.sep', '/')\n    p.object(K, 'loads')\n",
            true,
        ),
        ("def go(mocker):\n    mocker.spy(K, 'loads')\n", true),
        ("def go(spies, key):\n    spies.spy(K, key)\n", true),
        (
            "from .patches import patch as p\ndef go(name):\n    p(name)\n",
            true,
        ),
        (
            "from .mid import metadata\ndef go():\n    metadata.version('x')\n",
            true,
        ),
        ("def go(metadata):\n    metadata.entry_point()\n", true),
    ];
    let mut wrong = vec![];
    for (form, complete) in forms {
        for top in ["", "pkg/"] {
            let at = |path: &str| format!("{top}{path}");
            let paths = [
                at("app/__init__.py"),
                at("app/a.py"),
                at("app/mid.py"),
                at("app/use.py"),
            ];
            let user = format!("from .a import K\n{form}");
            let files: Vec<(&str, &str)> = paths
                .iter()
                .map(String::as_str)
                .zip(["", k, mid, user.as_str()])
                .collect();
            let project = super::records::resolved("other-names", &files);
            let target = match form.contains("entry_point") {
                true => "parse",
                false => "load",
            };
            let answer = serde_json::to_value(project.ask(in_file(target, &paths[1]))).unwrap();
            if answer["completeness"]["complete"] != complete {
                wrong.push(format!("{top}{form:?}: {}", answer["completeness"]));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A member written in brackets overrides as the same member written plainly does, and one whose
/// name is not written out may be any member (EXP-ACC-002, ZEXP-137).
#[test]
fn exp_acc_002_a_member_in_brackets_is_answered_as_a_plain_one() {
    let base = "export class Base {\n  load() {}\n  run() { this.load(); }\n}\n";
    let low = |members: &str| {
        format!(
            "import {{ Base }} from './base';\ndeclare const key: string;\n\
             export class Low extends Base {{\n  {members}\n}}\n"
        )
    };
    let mut wrong = vec![];
    for (folder, scope) in LAYOUTS {
        let paths = [format!("{folder}base.ts"), format!("{folder}low.ts")];
        let asked = |members: &str| {
            let low = low(members);
            let files = [(paths[0].as_str(), base), (paths[1].as_str(), low.as_str())];
            let project = super::records::resolved("bracket-member", &files);
            let question = asked_in("load", &paths[0], scope);
            let answer = serde_json::to_value(project.ask(question)).unwrap();
            answer["completeness"].clone()
        };
        let (none, plain) = (asked("other() {}"), asked("load() {}"));
        assert_eq!(none["complete"], true, "{folder}");
        if asked("['load']() {}") != plain {
            wrong.push(format!("{folder}['load']: {plain}"));
        }
        if asked("[key]() {}")["complete"] != false {
            wrong.push(format!("{folder}[key]"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A class written as a value is below the type of the language that it extends, so a value of
/// that type may be one (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_a_nameless_class_is_below_the_type_it_extends() {
    let use_it = "export function go(m: Map<string, number>) {\n  m.load();\n}\n";
    let mut wrong = vec![];
    for (low, complete) in [
        ("export class Low extends Map { load() {} }\n", false),
        ("export default class extends Map { load() {} }\n", false),
        ("f(class extends Map { load() {} });\n", false),
        (
            "export const low = () => class extends Map { load() {} };\n",
            false,
        ),
        (
            "class Mid extends Map {}\nf(class extends Mid { load() {} });\n",
            false,
        ),
        ("f(class extends make() { load() {} });\n", false),
        ("f(class extends Map { loads() {} });\n", true),
        ("f(class extends Set { load() {} });\n", true),
        ("f(class { load() {} });\n", true),
    ] {
        for (folder, scope) in LAYOUTS {
            let paths = ["a.ts", "low.ts", "use.ts"].map(|file| format!("{folder}{file}"));
            let files = [
                (paths[0].as_str(), "export class K {\n  load() {}\n}\n"),
                (paths[1].as_str(), low),
                (paths[2].as_str(), use_it),
            ];
            let project = super::records::resolved("nameless-below", &files);
            let question = asked_in("load", &paths[0], scope);
            let answer = serde_json::to_value(project.ask(question)).unwrap();
            if answer["completeness"]["complete"] != complete {
                wrong.push(format!("{folder}{low:?}: {}", answer["completeness"]));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// What is done with the result of evaluated code does not hide that code is evaluated
/// (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_a_call_of_what_evaluated_code_returns_is_open() {
    let mut wrong = vec![];
    let python = [
        "eval(k)()",
        "exec(k)()",
        "eval(k)()()",
        "eval(k)()\n    eval(k)",
    ];
    let typescript = ["eval(k)()", "Function(k)()", "Function(k)()()"];
    let cases = python
        .iter()
        .map(|body| (".py", format!("def go(k):\n    {body}\n")))
        .chain(
            typescript
                .iter()
                .map(|body| (".ts", format!("export function go(k: any) {{ {body}; }}\n"))),
        );
    for (ending, code) in cases {
        let a = match ending {
            ".py" => "def load():\n    pass\n",
            _ => "export function load() {}\n",
        };
        for (folder, scope) in LAYOUTS {
            let paths = [format!("{folder}a{ending}"), format!("{folder}use{ending}")];
            let files = [(paths[0].as_str(), a), (paths[1].as_str(), code.as_str())];
            let project = super::records::resolved("evaluated-result", &files);
            let question = asked_in("load", &paths[0], scope);
            let answer = serde_json::to_value(project.ask(question)).unwrap();
            if answer["completeness"]["complete"] != false {
                wrong.push(format!("{folder}{code:?}: {}", answer["completeness"]));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// The four forms as explore-graph wrote them, with the loaded or evaluated name built from a
/// parameter and the result called (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_what_is_loaded_or_evaluated_and_then_called_is_open() {
    let mut wrong = vec![];
    for (ending, body) in [
        ("py", "def g(k):\n    return eval(k)()\n"),
        (
            "py",
            "import builtins\ndef g(k):\n    return builtins.eval(k)()\n",
        ),
        (
            "py",
            "import pkgutil\ndef g(k):\n    return pkgutil.resolve_name(__name__ + ':' + k)()\n",
        ),
        (
            "py",
            "import pydoc\ndef g(k):\n    return pydoc.locate(__name__ + '.' + k)()\n",
        ),
        (
            "ts",
            "export function g(k: string) {\n  return eval(k)();\n}\n",
        ),
    ] {
        let (own, import) = match ending {
            "py" => ("def load():\n    return 3\n", "from lib.own import load\n"),
            _ => (
                "export function load() {\n  return 3;\n}\n",
                "import { load } from './own';\n",
            ),
        };
        let reg = format!("{import}{body}");
        for (folder, scope) in LAYOUTS {
            let paths = ["own", "reg"].map(|file| format!("{folder}lib/{file}.{ending}"));
            let files = [(paths[0].as_str(), own), (paths[1].as_str(), reg.as_str())];
            let project = super::records::resolved("evaluated-then-called", &files);
            let question = asked_in("load", &paths[0], scope);
            let answer = serde_json::to_value(project.ask(question)).unwrap();
            if answer["completeness"]["complete"] != false {
                wrong.push(format!("{folder}{body:?}: {}", answer["completeness"]));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A call of what a call by a computed name returns is still a call by a computed name: a
/// dispatch table of factories may use anything (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_a_call_of_what_a_computed_call_returns_is_open() {
    let mut wrong = vec![];
    for (ending, body, complete) in [
        ("py", "    T[k]()\n", false),
        ("py", "    T[k]()()\n", false),
        ("py", "    T[k]()()()\n", false),
        ("py", "    getattr(o, k)()\n", false),
        ("py", "    getattr(o, k)()()\n", false),
        ("ts", "d[k]();", false),
        ("ts", "d[k]()();", false),
        ("ts", "d[k]()()();", false),
        // In parentheses, and in what TypeScript writes around a value.
        ("py", "    (T[k])()\n", false),
        ("py", "    (T[k])()()\n", false),
        ("py", "    ((T[k]))()()\n", false),
        ("py", "    (T[k]())()\n", false),
        ("py", "    (T[k])().run()\n", false),
        ("py", "    (getattr(o, k))()\n", false),
        ("py", "    (getattr(o, k))()()\n", false),
        ("ts", "(d[k])();", false),
        ("ts", "(d[k])()();", false),
        ("ts", "(d[k]())();", false),
        ("ts", "(d[k] as any)();", false),
        ("ts", "d[k]!();", false),
        ("ts", "(<any>d[k])();", false),
        ("ts", "(0, d[k])();", false),
        // Also where `Reflect.apply` or `operator.call` gets what is called (ZEXP-154).
        ("ts", "Reflect.apply(d[k], null, []);", false),
        ("ts", "Reflect.apply(d[k](), null, []);", false),
        ("ts", "Reflect.apply((d[k] as any), null, []);", false),
        ("py", "    operator.call((T[k]))\n", false),
        ("py", "    operator.call(T[k]())\n", false),
        // With a member between the pick and a call of it.
        ("ts", "d[k]().x()();", false),
        ("ts", "d[k]().x.y()();", false),
        ("ts", "d[k]().x().y()();", false),
        ("ts", "d[k]().x!();", false),
        ("ts", "d[k]().bind(null)();", false),
        ("ts", "d[k]()['run']()();", false),
        ("ts", "d[k]()[0]()();", false),
        ("ts", "d[k]()?.x()();", false),
        ("ts", "Reflect.apply(d[k]().x, null, []);", false),
        ("ts", "Reflect.apply(d[k]().x.y, null, []);", false),
        ("ts", "Reflect.apply(d[k]().x(), null, []);", false),
        ("py", "    T[k]().x()()\n", false),
        ("py", "    T[k]().bind(o)()\n", false),
        ("py", "    T[k]()['run']()()\n", false),
        ("py", "    getattr(o, k)().x()()\n", false),
        ("py", "    operator.call(T[k]().x)\n", false),
        // Their neighbours, by a written name or key.
        ("py", "    T['x']()()\n", true),
        ("py", "    getattr(o, 'x')()()\n", true),
        ("ts", "d['x']()();", true),
        ("py", "    T[0]()()\n", true),
        ("py", "    T[-1]()()\n", true),
        ("ts", "d.x()();", true),
        ("ts", "d[0]()();", true),
        ("ts", "(d['x'])();", true),
        ("ts", "(d.x)()();", true),
        ("py", "    (T.get)()\n", true),
        ("py", "    T['x']().y()()\n", true),
        ("py", "    getattr(o, 'x')().y()()\n", true),
        ("py", "    getattr(o, k).y()()\n", true),
        ("ts", "d['x']().y()();", true),
        ("ts", "d.x().y()();", true),
    ] {
        let code = match ending {
            "py" => format!("T = {{}}\ndef go(o, k):\n{body}"),
            _ => format!("export function go(d: any, k: string) {{ {body} }}\n"),
        };
        let load = match ending {
            "py" => "def load():\n    pass\n",
            _ => "export function load() {}\n",
        };
        for (folder, scope) in LAYOUTS {
            let paths = [
                format!("{folder}a.{ending}"),
                format!("{folder}use.{ending}"),
            ];
            let files = [
                (paths[0].as_str(), load),
                (paths[1].as_str(), code.as_str()),
            ];
            let project = super::records::resolved("computed-result", &files);
            let question = asked_in("load", &paths[0], scope);
            let answer = serde_json::to_value(project.ask(question)).unwrap();
            if answer["completeness"]["complete"] != complete {
                wrong.push(format!("{folder}{code:?}: {}", answer["completeness"]));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// What stands between a picked call, `R`, and the next one does not hide the pick: a call by a
/// computed name stays open with each of these around it (EXP-COV-002, ZEXP-137). With a written
/// key the same forms stay complete.
#[test]
fn exp_cov_002_nothing_between_hides_a_picked_call() {
    let ts = [
        "R",
        "R.x",
        "R.x.y",
        "R.x().y",
        "R[0]",
        "R['x']",
        "R[j]",
        "R?.x",
        "R?.[0]",
        "R?.()",
        "R!",
        "R!.x",
        "R`t`",
        "(R)",
        "(R).x",
        "(R as any)",
        "(R as any).x",
        "(<any>R).x",
        "(await R)",
        "(await R).x",
        "R.bind(null)",
    ];
    let py = [
        "R",
        "R.x",
        "R.x.y",
        "R.x().y",
        "R[0]",
        "R['x']",
        "R[j]",
        "(R)",
        "(R).x",
        "(await R)",
        "(await R).x",
        "R.bind(o)",
    ];
    let mut wrong = vec![];
    let mut ask = |ending: &str, body: &str, complete: bool| {
        let (load, code) = match ending {
            "py" => (
                "def load():\n    pass\ndef load_all():\n    pass\n",
                format!("import operator\nasync def go(T, o, k, j):\n    {body}\n"),
            ),
            _ => (
                "export function load() {}\nexport function load_all() {}\n",
                format!(
                    "export async function go(d: any, o: any, k: string, j: string) {{ {body} }}\n"
                ),
            ),
        };
        for (folder, scope) in LAYOUTS {
            let paths = [
                format!("{folder}a.{ending}"),
                format!("{folder}use.{ending}"),
            ];
            let files = [
                (paths[0].as_str(), load),
                (paths[1].as_str(), code.as_str()),
            ];
            let project = super::records::resolved("between", &files);
            for name in ["load", "load_all"] {
                let question = asked_in(name, &paths[0], scope);
                let answer = serde_json::to_value(project.ask(question)).unwrap();
                if answer["completeness"]["complete"] != complete {
                    wrong.push(format!(
                        "{folder}{body} {name}: expected complete {complete}"
                    ));
                }
            }
        }
    };
    for (ending, between, picks, written) in [
        ("ts", &ts[..], vec!["d[k]"], vec!["d['x']", "d[0]", "d.x"]),
        (
            "py",
            &py[..],
            vec!["T[k]", "getattr(o, k)"],
            vec!["T['x']", "T[0]", "getattr(o, 'x')"],
        ),
    ] {
        let handed = match ending {
            "py" => "operator.call",
            _ => "Reflect.apply",
        };
        for form in between {
            // A computed key between is a pick of its own.
            let own_pick = form.contains("[j]");
            for pick in &picks {
                let of = form.replace('R', &format!("{pick}()"));
                ask(ending, &format!("{of}();"), false);
                ask(ending, &format!("{of}()();"), false);
                ask(ending, &format!("{handed}({of}, null);"), false);
            }
            // A chain that starts at the same place as its pick: with a written key, the last
            // call is a call of a value.
            for pick in &written {
                if !form.starts_with('(') && !own_pick {
                    let of = form.replace('R', &format!("{pick}()"));
                    ask(ending, &format!("{of}()();"), true);
                }
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// ZEXP-182. A written `load` is a possible target of `this.load()`. An
/// unknown key may replace it and must keep the reference answer open.
#[test]
fn exp_acc_002_exp_cov_002_zexp_182_this_calls_through_computed_members() {
    let mut wrong = Vec::new();
    let prelude = "const key = process.env.ZEXP_FIXTURE_KEY;\n\
                   const fixed = 'other';\n\
                   const Flags = { Other: 'other' } as const;\n\
                   enum Keys { Other = 'other' }\n\
                   enum Numeric { First, Next }\n";
    for (prefix, opposite) in [("", "static "), ("static ", "")] {
        let load = format!("{prefix}load() {{}} {prefix}loads() {{}}");
        let go = format!("{prefix}go() {{ this.load(); }}");
        let mut ask = |label: &str, classes: String, open: bool| {
            let source = format!("{prelude}{classes}\n");
            let project = resolved("computed-this-call", &[("a.ts", &source)]);
            let result = project.ask(in_file("load", "a.ts"));
            let Answer::References { sites, .. } = result.answer.as_ref().unwrap() else {
                panic!("expected references: {prefix}{label}");
            };
            let calls: Vec<_> = sites
                .iter()
                .filter(|s| s.kind == EdgeKind::Calls)
                .map(|s| s.evidence.class)
                .collect();
            let (status, class) = if open {
                (Status::Partial, EvidenceClass::Inferred)
            } else {
                (Status::Complete, EvidenceClass::Syntactic)
            };
            let reasons = codes(&result);
            if result.status != status
                || calls != [class]
                || open && !reasons.iter().any(|code| code == "unresolved_sites")
            {
                wrong.push(format!(
                    "{prefix}{label}: {:?} {calls:?} {reasons:?}",
                    result.status
                ));
            }
        };
        for member in [
            "[key]() {}",
            "[key] = () => {};",
            "get [key]() { return () => {}; }",
        ] {
            let computed = format!("{prefix}{member}");
            for (label, classes) in [
                ("after", format!("class A {{ {load} {computed} {go} }}")),
                ("before", format!("class A {{ {computed} {load} {go} }}")),
                (
                    "computed in the caller's subclass",
                    format!("class A {{ {load} }} class B extends A {{ {computed} {go} }}"),
                ),
                (
                    "computed in the inherited owner",
                    format!("class A {{ {load} {computed} }} class B extends A {{ {go} }}"),
                ),
                (
                    "base caller with a computed member below",
                    format!("class A {{ {load} {go} }} class B extends A {{ {computed} }}"),
                ),
            ] {
                ask(&format!("{member} {label}"), classes, true);
            }
        }
        for (label, body) in [
            ("arrow", "const run = () => this.load(); run();"),
            ("callback", "[0].map(() => this.load());"),
        ] {
            ask(
                label,
                format!("class A {{ {load} {prefix}[key]() {{}} {prefix}go() {{ {body} }} }}"),
                true,
            );
        }
        for (key, declaration) in [
            ("'other'", ""),
            ("Symbol.iterator", ""),
            ("fixed", ""),
            ("Keys.Other", ""),
            ("Numeric.Next", ""),
            ("Flags.Other", ""),
            ("Declared", "declare const Declared = 'other';"),
            ("Ambient.Other", "declare enum Ambient { Other = 'other' }"),
            ("N.Other", "declare namespace N { const Other = 'other'; }"),
        ] {
            ask(
                key,
                format!("{declaration}\nclass A {{ {load} {prefix}[{key}]() {{}} {go} }}"),
                false,
            );
        }
        for (key, declaration) in [
            ("matching", "const matching = 'load';"),
            ("Matching.Load", "enum Matching { Load = 'load' }"),
            ("Ambient.Key", "declare enum Ambient { Key }"),
            ("Ambient.Key", "declare const enum Ambient { Key }"),
            (
                "N.Ambient.Key",
                "declare namespace N { enum Ambient { Key } }",
            ),
            ("Flags.Other", "Flags.Other = key as any;"),
        ] {
            ask(
                key,
                format!("{declaration}\nclass A {{ {load} {prefix}[{key}]() {{}} {go} }}"),
                true,
            );
        }
        if prefix.is_empty() {
            ask(
                "base field shadows a nearer method",
                format!("class A {{ [key] = () => {{}}; }} class B extends A {{ {load} {go} }}"),
                true,
            );
        }
        ask(
            "opposite side",
            format!("class A {{ {load} {opposite}[key]() {{}} {go} }}"),
            false,
        );
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn exp_acc_002_exp_cov_002_zexp_182_enum_keys_in_declaration_files_remain_open() {
    let source = "import { Keys } from './keys';\n\
        class A { load() {} loads() {} [Keys.Dynamic]() {} go() { this.load(); } }";
    let project = resolved(
        "computed-enum-declaration",
        &[
            ("keys.d.ts", "export enum Keys { Dynamic }"),
            ("a.ts", source),
        ],
    );
    let result = project.ask(in_file("load", "a.ts"));
    let Answer::References { sites, .. } = result.answer.as_ref().unwrap() else {
        panic!("expected references");
    };
    let calls: Vec<_> = sites
        .iter()
        .filter(|s| s.kind == EdgeKind::Calls)
        .map(|s| s.evidence.class)
        .collect();
    assert_eq!(
        (result.status, calls.as_slice()),
        (Status::Partial, &[EvidenceClass::Inferred][..])
    );
    assert!(codes(&result).iter().any(|code| code == "unresolved_sites"));
}

/// ZEXP-187. The runtime value of an uninitialized ambient enum member can
/// spell `load`. `loads` is a distinct method, and the read can also name it.
#[test]
fn exp_cov_002_exp_cov_003_zexp_187_reads_using_implicit_enum_keys() {
    for (declaration, key, expected) in [
        ("declare enum E { A }", "E.A", Status::Partial),
        ("declare const enum E { A }", "E.A", Status::Partial),
        (
            "declare namespace N { enum E { A } }",
            "N.E.A",
            Status::Partial,
        ),
        ("enum E { A, B }", "E.B", Status::Complete),
        ("const enum E { A }", "E.A", Status::Complete),
        ("declare enum E { A = 'other' }", "E.A", Status::Complete),
        ("declare const key = 'other';", "key", Status::Complete),
        (
            "declare namespace N { const key = 'other'; }",
            "N.key",
            Status::Complete,
        ),
    ] {
        let source = format!(
            "{declaration}\n\
            const o = {{ load() {{ return 1; }}, loads() {{ return 2; }} }};\n\
            export const selected = o[{key}];"
        );
        let project = resolved("computed-ambient-enum-read", &[("a.ts", &source)]);
        let result = project.ask(in_file("load", "a.ts"));
        assert_eq!(result.status, expected, "{declaration}");
        assert_eq!(
            codes(&result).iter().any(|code| code == "computed_member"),
            expected == Status::Partial,
            "{declaration}"
        );
    }
    let source = "import { Keys } from 'keys';\n\
        const o = { load() { return 1; }, loads() { return 2; } };\n\
        export const selected = o[Keys.Dynamic];";
    for (path, expected) in [
        ("keys.d.ts", Status::Partial),
        ("keys.d.mts", Status::Partial),
        ("keys.d.cts", Status::Partial),
        ("keys.ts", Status::Complete),
    ] {
        let config = format!(r#"{{"compilerOptions":{{"paths":{{"keys":["./{path}"]}}}}}}"#);
        let project = resolved(
            "computed-ambient-enum-declaration-read",
            &[
                ("tsconfig.json", &config),
                (path, "export enum Keys { Dynamic }"),
                ("a.ts", source),
            ],
        );
        let result = project.ask(in_file("load", "a.ts"));
        assert_eq!(result.status, expected, "{path}");
        assert_eq!(
            codes(&result).iter().any(|code| code == "computed_member"),
            expected == Status::Partial,
            "{path}"
        );
    }
}

/// A written field or getter can supply a function. A matching computed
/// member can replace what is read, and the call of that value stays open.
#[test]
fn exp_acc_002_exp_cov_002_zexp_182_this_reads_before_calling_a_value() {
    let mut wrong = Vec::new();
    for prefix in ["", "static "] {
        for (written, computed) in [
            ("load = () => {};", "[key] = () => {};"),
            ("get load() { return () => {}; }", "[key]() {}"),
        ] {
            let source = format!(
                "const key = process.env.ZEXP_FIXTURE_KEY;\n\
                 class A {{ {prefix}{written} {prefix}loads() {{}}\n\
                 {prefix}{computed} {prefix}go() {{ this.load(); }} }}\n"
            );
            let project = resolved("computed-this-value", &[("a.ts", &source)]);
            let result = project.ask(in_file("load", "a.ts"));
            let Answer::References { sites, .. } = result.answer.as_ref().unwrap() else {
                panic!("expected references: {prefix}{written}");
            };
            let refs: Vec<_> = sites.iter().map(|s| (s.kind, s.evidence.class)).collect();
            let reasons = codes(&result);
            if result.status != Status::Partial
                || refs != [(EdgeKind::References, EvidenceClass::Inferred)]
                || !reasons.iter().any(|code| code == "unresolved_sites")
            {
                wrong.push(format!(
                    "{prefix}{written}: {:?} {refs:?} {reasons:?}",
                    result.status
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
