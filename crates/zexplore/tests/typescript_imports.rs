//! ZEXP-164, ZEXP-165 · EXP-ACC-002, EXP-COV-002, EXP-COV-003.
//! Each source offers load and loadLine. Only go calls load. Passing the namespace
//! to register can give it either function without naming one. A compiler, a
//! runtime and a platform may select different files for that same use.
//!
//! Labels in support/typescript_imports.json are paths in the source tree.
//! TypeScript 5.9.3: tsc --traceResolution --noCheck, bundler resolution, ESNext.
//! Node 26.14.0: require from the emitted CommonJS tree, also --conditions=browser
//! or --conditions=react-native for exports. For platform fields use esbuild
//! 0.28.2 with mainFields [platform, "main"]. For versioned and mapped imports, bundle
//! the TS sources with esbuild's node platform and no tsconfig. Alias pkg to
//! pkg/src only for "versioned source fallback" and "mapped root same source".
//! Link dependencies into node_modules only for those external checks.
//! For built entries emit pkg/src to pkg/dist. An absent
//! tsc or node label means the tool did not resolve the specifier in that layout.
//! The engine tests need only Rust and the fixture, never those tools.

mod support;

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use support::{Files, Project, references};
use zexplore::result::{Answer, EdgeKind, Gap, Status};
use zexplore_index::worktree::Scope;
use zexplore_syntax::evidence::EvidenceClass;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    case: String,
    #[serde(default)]
    plain: bool,
    spec: Option<String>,
    importer: Option<String>,
    manifest: Option<Value>,
    config: Option<Value>,
    tsc: Option<String>,
    node: Option<String>,
    esbuild: Option<String>,
    browser: Option<String>,
    #[serde(rename = "react-native")]
    native: Option<String>,
    /// A competing file that none of the tested tools selects.
    beside: Option<String>,
}

const SOURCE: &str = "export function load() { return 'ok'; }\nexport function loadLine() {}\n";
const DECLARATIONS: &str =
    "export declare function load(): string;\nexport declare function loadLine(): void;\n";

const NAMED: &str = "import { load } from 'SPEC';\nexport function go() { load(); }\n";
const MEMBER: &str = "import * as all from 'SPEC';\nexport function go() { all.load(); }\n";
const PASS: &str =
    "import * as all from 'SPEC';\ndeclare function register(m: unknown): void;\nregister(all);\n";
const REQUIRE: &str = "declare function register(m: unknown): void;\nregister(require('SPEC'));\n";
const DYNAMIC: &str = "declare function register(m: unknown): void;\nexport async function go() { register(await import('SPEC')); }\n";

impl Case {
    fn package(&self) -> bool {
        self.spec
            .as_deref()
            .is_some_and(|s| matches!(s, "pkg" | "#load") || s.starts_with("pkg/"))
    }

    fn offered(&self) -> BTreeSet<&str> {
        [
            &self.tsc,
            &self.node,
            &self.esbuild,
            &self.browser,
            &self.native,
        ]
        .into_iter()
        .filter_map(|p| p.as_deref())
        .collect()
    }

    fn project(&self, form: &str, star: bool) -> Project {
        let mut files = Files::new();
        for path in self.offered().into_iter().chain(self.beside.as_deref()) {
            let text = if path.ends_with(".d.ts") {
                DECLARATIONS
            } else {
                SOURCE
            };
            files.insert(path.into(), text.as_bytes().to_vec());
        }
        let mut importer = self.importer.as_deref().unwrap_or("use.ts");
        if self.package() && self.importer.is_none() {
            importer = "app/use.ts";
            files.insert(
                "app/package.json".into(),
                br#"{"name":"app","dependencies":{"pkg":"workspace:*"}}"#.to_vec(),
            );
        }
        if let Some(manifest) = &self.manifest {
            let path = if self.package() {
                "pkg/package.json"
            } else {
                "m/package.json"
            };
            files.insert(path.into(), manifest.to_string().into_bytes());
        }
        if let Some(config) = &self.config {
            files.insert("tsconfig.json".into(), config.to_string().into_bytes());
        }
        let mut spec = self.spec.as_deref().unwrap_or("./m");
        if star {
            let barrel = importer.replace("use.ts", "barrel.ts");
            files.insert(barrel, format!("export * from '{spec}';\n").into_bytes());
            spec = "./barrel";
        }
        files.insert(importer.into(), form.replace("SPEC", spec).into_bytes());
        let project = Project::new("ts-import", &files);
        project.update(&Scope::whole());
        project
    }
}

fn has_open_site(result: &zexplore::result::QueryResult) -> bool {
    let reasons = &result.completeness.as_ref().unwrap().reasons;
    result.status == Status::Partial
        && reasons
            .iter()
            .any(|reason| matches!(reason, Gap::UnresolvedSites { sites, .. } if !sites.is_empty()))
}

fn check_imports(package: bool) {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("support/typescript_imports.json")).unwrap();
    let mut failures = vec![];
    let cases: Vec<_> = cases.iter().filter(|c| c.package() == package).collect();
    assert!(cases.iter().any(|c| c.plain));
    assert!(cases.iter().any(|c| c.offered().len() > 1));
    for case in cases {
        let offered = case.offered();
        assert!(!offered.is_empty());
        for (label, form, star) in [
            ("named", NAMED, false),
            ("member", MEMBER, false),
            ("passed", PASS, false),
            ("dynamic", DYNAMIC, false),
            ("require", REQUIRE, false),
            ("star passed", PASS, true),
            ("star named", NAMED, true),
        ] {
            let project = case.project(form, star);
            let calls = form == NAMED || form == MEMBER;
            for path in offered.iter().copied().chain(case.beside.as_deref()) {
                let mut request = references("load");
                request["target"]["path"] = json!(path);
                let result = project.ask(&request);
                let Some(Answer::References { subjects, sites }) = &result.answer else {
                    panic!("expected references");
                };
                assert_eq!(subjects.len(), 1, "{} {path}", case.case);
                assert_eq!(subjects[0].citation.path, path);
                let linked = sites
                    .iter()
                    .any(|site| site.kind == EdgeKind::Calls && site.from == "go");
                let certain = sites
                    .iter()
                    .any(|site| site.evidence.class < EvidenceClass::Inferred);
                let open = has_open_site(&result);
                let possible = offered.contains(path);
                let ambiguous = offered.len() > 1;
                let ok = if !possible {
                    !certain
                } else if ambiguous {
                    open && sites
                        .iter()
                        .all(|s| s.evidence.class == EvidenceClass::Inferred)
                } else if !calls {
                    open
                } else if case.plain {
                    linked
                        && result.status == Status::Complete
                        && sites
                            .iter()
                            .all(|s| s.evidence.class == EvidenceClass::Syntactic)
                } else {
                    linked || open
                };
                if !ok {
                    failures.push(format!(
                        "{} / {label} / {path}: {:?}, linked={linked}, certain={certain}",
                        case.case, result.status
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn exp_cov_002_relative_imports_keep_every_possible_source_open() {
    check_imports(false);
}

#[test]
fn exp_cov_002_package_imports_keep_every_possible_source_open() {
    check_imports(true);
}
