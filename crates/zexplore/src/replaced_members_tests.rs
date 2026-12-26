//! ZEXP-198 (PR 1): replaced members of modules and classes.
//! EXP-ACC-003, EXP-ACC-005, EXP-COV-002, EXP-ISO-001.
use super::callees::outgoing;
use super::*;
use records::resolved_in_grant;

fn refs(p: &Project, req: Value) -> QueryResult {
    let result = p.engine.answer("r1".into(), p.accepted(req));
    assert!(
        matches!(result.status, Status::Complete | Status::Partial),
        "{result:?}"
    );
    result
}

fn has_unresolved_site(result: &QueryResult, path: &str, line: u32) -> bool {
    gaps(result).iter().any(|g| {
        matches!(
            g,
            Gap::UnresolvedSites { sites, .. }
                if sites.iter().any(|s| s.citation.path == path && s.at.line == line)
        )
    })
}

fn assert_empty_complete(p: &Project, name: &str) {
    let r = refs(p, references(name));
    assert_eq!(
        r.status,
        Status::Complete,
        "references({name}): {:?}",
        gaps(&r)
    );
    let c = ask(p, references(name), 2);
    assert_eq!(
        c.status,
        Status::Complete,
        "callers({name}): {:?}",
        gaps(&c)
    );
    assert!(hits(&c).is_empty(), "callers({name}) hits: {:?}", hits(&c));
}

/// Checks the standard replaced-member expectations:
/// - `references(g)`, `callers(g, 1)`, `callers(helper, 2)` are partial with the call site unresolved
/// - `callees(make, 2)` is partial with the call site unresolved and the original `f` possible/inferred
/// - `references(f)` still records the call site on `f` (not dropped)
/// - similarly named `f_line` and `helper_line` stay complete and empty.
fn check_replaced_case(
    p: &Project,
    f_path: &str,
    call_path: &str,
    call_line: u32,
    make_path: &str,
    mod_escapes: bool,
) {
    // 1. references(g) must be partial and cite the replaced call site.
    let r_g = refs(p, references("g"));
    assert_eq!(
        r_g.status,
        Status::Partial,
        "references(g) should be partial"
    );
    assert!(
        has_unresolved_site(&r_g, call_path, call_line),
        "references(g) missing unresolved site {call_path}:{call_line}, got {:?}",
        gaps(&r_g)
    );

    // 2. callers(g, 1) must be partial and cite the replaced call site.
    let c_g = ask(p, references("g"), 1);
    assert_eq!(
        c_g.status,
        Status::Partial,
        "callers(g, 1) should be partial"
    );
    assert!(
        has_unresolved_site(&c_g, call_path, call_line),
        "callers(g, 1) missing unresolved site {call_path}:{call_line}, got {:?}",
        gaps(&c_g)
    );

    // 3. callers(helper, 2) must be partial, include g at depth 1, and cite the replaced call site.
    let c_h = ask(p, references("helper"), 2);
    assert_eq!(
        c_h.status,
        Status::Partial,
        "callers(helper, 2) should be partial"
    );
    assert!(
        hits(&c_h).iter().any(|h| h.symbol.qualified_name == "g"
            && h.depth == 1
            && h.certainty == Certainty::Certain),
        "callers(helper, 2) should contain certain caller g at depth 1: {:?}",
        hits(&c_h)
    );
    assert!(
        has_unresolved_site(&c_h, call_path, call_line),
        "callers(helper, 2) missing unresolved site {call_path}:{call_line}, got {:?}",
        gaps(&c_h)
    );

    // 4. callees(make, 2) must be partial, cite the call site, and mark original f as Possible/Inferred.
    let cal = outgoing(p, in_file("make", make_path), 2);
    assert_eq!(
        cal.status,
        Status::Partial,
        "callees(make, 2) should be partial"
    );
    assert!(
        hits(&cal).iter().any(|h| {
            (h.symbol.qualified_name == "f" || h.symbol.qualified_name.ends_with(".f"))
                && h.certainty == Certainty::Possible
                && h.class == EvidenceClass::Inferred
        }),
        "callees(make, 2) should list f as possible/inferred: {:?}",
        hits(&cal)
    );
    assert!(
        has_unresolved_site(&cal, call_path, call_line),
        "callees(make, 2) missing unresolved site {call_path}:{call_line}, got {:?}",
        gaps(&cal)
    );

    // 5. references(f) still records the call site on old f (not dropped).
    let r_f = refs(p, in_file("f", f_path));
    let ref_sites = match r_f.answer.as_ref().unwrap() {
        Answer::References { sites, .. } => sites,
        other => panic!("expected references answer, got {other:?}"),
    };
    assert!(
        ref_sites
            .iter()
            .any(|s| s.citation.path == call_path && s.at.line == call_line),
        "references(f) should still list {call_path}:{call_line}, got {ref_sites:?}",
    );

    // 6. Similarly named symbols that never escape stay complete and empty.
    if !mod_escapes {
        assert_empty_complete(p, "f_line");
    }
    assert_empty_complete(p, "helper_line");
}

#[test]
fn exp_cov_002_python_module_member_replaced() {
    // Labelled fixture: mod.py defines f and f_line; a.py replaces mod.f = g and calls mod.f().
    // Python truth: make() invokes g() which invokes helper().
    let p = resolved(
        "py-mod-replaced",
        &[
            (
                "mod.py",
                "def f():\n    return 1\ndef f_line():\n    return 2\n",
            ),
            (
                "a.py",
                "import mod\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g():\n    return helper()\nmod.f = g\ndef make():\n    return mod.f()\n",
            ),
        ],
    );
    check_replaced_case(&p, "mod.py", "a.py", 10, "a.py", false);
}

#[test]
fn exp_cov_002_python_class_member_replaced() {
    // Labelled fixture: Shape defines f and f_line; Shape.f = g; called via Shape.f(None), Shape().f(), self.f().
    let p = resolved(
        "py-class-replaced",
        &[
            (
                "shape.py",
                "class Shape:\n    def f(self):\n        return 1\n    def f_line(self):\n        return 2\n    def run_self(self):\n        return self.f()\n",
            ),
            (
                "a.py",
                "from shape import Shape\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g(self):\n    return helper()\nShape.f = g\ndef make():\n    return Shape().f()\ndef make_cls():\n    return Shape.f(None)\n",
            ),
        ],
    );
    check_replaced_case(&p, "shape.py", "a.py", 10, "a.py", false);

    // Also verify Shape.f(None) (a.py:12) and self.f() (shape.py:7) are unresolved for g and callees.
    let r_g = refs(&p, references("g"));
    assert!(
        has_unresolved_site(&r_g, "a.py", 12),
        "Shape.f(None): {:?}",
        gaps(&r_g)
    );
    assert!(
        has_unresolved_site(&r_g, "shape.py", 7),
        "self.f(): {:?}",
        gaps(&r_g)
    );

    let cal_cls = outgoing(&p, in_file("make_cls", "a.py"), 2);
    assert_eq!(cal_cls.status, Status::Partial);
    assert!(has_unresolved_site(&cal_cls, "a.py", 12));

    let cal_self = outgoing(&p, in_file("run_self", "shape.py"), 2);
    assert_eq!(cal_self.status, Status::Partial);
    assert!(has_unresolved_site(&cal_self, "shape.py", 7));
}

#[test]
fn exp_cov_002_python_setattr_constant_name() {
    // Labelled fixture: setattr(mod, "f", g) and setattr(Shape, "f", g).
    let p_mod = resolved(
        "py-setattr-mod",
        &[
            (
                "mod.py",
                "def f():\n    return 1\ndef f_line():\n    return 2\n",
            ),
            (
                "a.py",
                "import mod\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g():\n    return helper()\nsetattr(mod, \"f\", g)\ndef make():\n    return mod.f()\n",
            ),
        ],
    );
    check_replaced_case(&p_mod, "mod.py", "a.py", 10, "a.py", true);

    let p_cls = resolved(
        "py-setattr-cls",
        &[
            (
                "shape.py",
                "class Shape:\n    def f(self):\n        return 1\n    def f_line(self):\n        return 2\n",
            ),
            (
                "a.py",
                "from shape import Shape\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g(self):\n    return helper()\nsetattr(Shape, \"f\", g)\ndef make():\n    return Shape().f()\n",
            ),
        ],
    );
    check_replaced_case(&p_cls, "shape.py", "a.py", 10, "a.py", false);
}

#[test]
fn exp_cov_002_python_mock_patch_object() {
    // Labelled fixture: unittest.mock.patch.object(Shape, "f", g) and patch.object(mod, "f", g).
    let p_cls = resolved(
        "py-patch-object-cls",
        &[
            (
                "shape.py",
                "class Shape:\n    def f(self):\n        return 1\n    def f_line(self):\n        return 2\n",
            ),
            (
                "a.py",
                "from unittest import mock\nfrom shape import Shape\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g(self):\n    return helper()\ndef make():\n    with mock.patch.object(Shape, \"f\", g):\n        return Shape().f()\n",
            ),
        ],
    );
    check_replaced_case(&p_cls, "shape.py", "a.py", 11, "a.py", false);
    // Shape().f() (open_for_escaped = 4) must not appear as an unrecorded place on old Shape.f.
    let r_f = refs(&p_cls, in_file("f", "shape.py"));
    assert!(
        !has_unresolved_site(&r_f, "a.py", 11),
        "old Shape.f should not get an unrecorded place at a.py:11: {:?}",
        gaps(&r_f)
    );

    let p_mod = resolved(
        "py-patch-object-mod",
        &[
            (
                "mod.py",
                "def f():\n    return 1\ndef f_line():\n    return 2\n",
            ),
            (
                "a.py",
                "from unittest import mock\nimport mod\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g():\n    return helper()\ndef make():\n    with mock.patch.object(mod, \"f\", g):\n        return mod.f()\n",
            ),
        ],
    );
    check_replaced_case(&p_mod, "mod.py", "a.py", 11, "a.py", true);
}

#[test]
fn exp_cov_002_python_base_replaced_called_through_subclass() {
    // Labelled fixture: Base.f = g; called through Sub().f().
    let p = resolved(
        "py-base-sub-replaced",
        &[
            (
                "shape.py",
                "class Base:\n    def f(self):\n        return 1\n    def f_line(self):\n        return 2\nclass Sub(Base):\n    pass\n",
            ),
            (
                "a.py",
                "from shape import Base, Sub\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g(self):\n    return helper()\nBase.f = g\ndef make():\n    return Sub().f()\n",
            ),
        ],
    );
    check_replaced_case(&p, "shape.py", "a.py", 10, "a.py", false);
}

#[test]
fn exp_cov_002_python_alias_of_module_or_class() {
    // Labelled fixture: m = mod; m.f = g; and S = Shape; S.f = g.
    let p_mod = resolved(
        "py-alias-mod",
        &[
            (
                "mod.py",
                "def f():\n    return 1\ndef f_line():\n    return 2\n",
            ),
            (
                "a.py",
                "import mod\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g():\n    return helper()\nm = mod\nm.f = g\ndef make():\n    return mod.f()\n",
            ),
        ],
    );
    check_replaced_case(&p_mod, "mod.py", "a.py", 11, "a.py", true);

    let p_cls = resolved(
        "py-alias-cls",
        &[
            (
                "shape.py",
                "class Shape:\n    def f(self):\n        return 1\n    def f_line(self):\n        return 2\n",
            ),
            (
                "a.py",
                "from shape import Shape\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g(self):\n    return helper()\nS = Shape\nS.f = g\ndef make():\n    return Shape().f()\n",
            ),
        ],
    );
    check_replaced_case(&p_cls, "shape.py", "a.py", 11, "a.py", false);
    // Shape().f() (open_for_escaped = 4) must not appear as an unrecorded place on old Shape.f.
    let r_f = refs(&p_cls, in_file("f", "shape.py"));
    assert!(
        !has_unresolved_site(&r_f, "a.py", 11),
        "old Shape.f should not get an unrecorded place at a.py:11: {:?}",
        gaps(&r_f)
    );
}

#[test]
fn exp_cov_002_typescript_namespace_member_replaced() {
    // Labelled fixture: TS namespace Mod { export function f() {} }; Mod.f = g; Mod.f().
    let p = resolved(
        "ts-namespace-replaced",
        &[
            (
                "mod.ts",
                "export namespace Mod {\n  export function f() { return 1; }\n  export function f_line() { return 2; }\n}\n",
            ),
            (
                "a.ts",
                "import { Mod } from './mod';\nfunction helper() { return 3; }\nfunction helper_line() { return 4; }\nfunction g() { return helper(); }\n(Mod as any).f = g;\nfunction make() {\n  return Mod.f();\n}\n",
            ),
        ],
    );
    check_replaced_case(&p, "mod.ts", "a.ts", 7, "a.ts", true);
}

#[test]
fn exp_cov_002_typescript_prototype_member_replaced() {
    // Labelled fixture: Shape.prototype.f = g; called via new Shape().f() and this.f().
    let p = resolved(
        "ts-prototype-replaced",
        &[
            (
                "shape.ts",
                "export class Shape {\n  f() { return 1; }\n  f_line() { return 2; }\n  runSelf() { return this.f(); }\n}\n",
            ),
            (
                "a.ts",
                "import { Shape } from './shape';\nfunction helper() { return 3; }\nfunction helper_line() { return 4; }\nfunction g() { return helper(); }\nShape.prototype.f = g;\nfunction make() {\n  return new Shape().f();\n}\n",
            ),
        ],
    );
    check_replaced_case(&p, "shape.ts", "a.ts", 7, "a.ts", false);
    // new Shape().f() (open_for_escaped = 4) must not appear as an unrecorded place on old Shape.f.
    let r_f = refs(&p, in_file("f", "shape.ts"));
    assert!(
        !has_unresolved_site(&r_f, "a.ts", 7),
        "old Shape.f should not get an unrecorded place at a.ts:7: {:?}",
        gaps(&r_f)
    );

    let r_g = refs(&p, references("g"));
    assert!(
        has_unresolved_site(&r_g, "shape.ts", 4),
        "this.f(): {:?}",
        gaps(&r_g)
    );

    let cal_self = outgoing(&p, in_file("runSelf", "shape.ts"), 2);
    assert_eq!(cal_self.status, Status::Partial);
    assert!(has_unresolved_site(&cal_self, "shape.ts", 4));
}

#[test]
fn exp_cov_002_typescript_esm_own_call_stays_certain() {
    // Labelled fixture: ES module exports f and f_line; a.ts calls f() directly (Qualifier::None),
    // while another file assigns (Mod as any).f = g on a namespace member of the same name.
    // The ES module's own f() must stay certain (Syntactic) and closed.
    let p = resolved(
        "ts-esm-certain",
        &[
            (
                "esm.ts",
                "export function f() { return 1; }\nexport function f_line() { return 2; }\nexport function callOwn() { return f(); }\n",
            ),
            (
                "ns.ts",
                "export namespace Mod {\n  export function f() { return 10; }\n}\nfunction helper() { return 3; }\nfunction helper_line() { return 4; }\nfunction g() { return helper(); }\n(Mod as any).f = g;\nfunction callNs() { return Mod.f(); }\n",
            ),
            (
                "caller.ts",
                "import { f } from './esm';\nexport function callImported() { return f(); }\n",
            ),
        ],
    );
    // ES module's own f() and imported f() stay certain and complete in callees.
    for (func, path) in [("callOwn", "esm.ts"), ("callImported", "caller.ts")] {
        let cal = outgoing(&p, in_file(func, path), 1);
        assert_eq!(
            cal.status,
            Status::Complete,
            "callees({func}): {:?}",
            gaps(&cal)
        );
        assert!(
            hits(&cal).iter().any(|h| {
                h.symbol.qualified_name == "f"
                    && h.certainty == Certainty::Certain
                    && h.class == EvidenceClass::Syntactic
            }),
            "callees({func}) should keep f certain/syntactic: {:?}",
            hits(&cal)
        );
    }

    // callers(esm.ts#f, 1) lists both callOwn and callImported as Certain.
    let c_f = ask(&p, in_file("f", "esm.ts"), 1);
    for expected in ["callOwn", "callImported"] {
        assert!(
            hits(&c_f)
                .iter()
                .any(|h| h.symbol.qualified_name == expected && h.certainty == Certainty::Certain),
            "callers(esm.ts#f) should keep {expected} certain: {:?}",
            hits(&c_f)
        );
    }

    // references(g) cites ns.ts:8 (Mod.f()) as unresolved, and does NOT cite esm.ts:3 or caller.ts:2.
    let r_g = refs(&p, references("g"));
    assert_eq!(r_g.status, Status::Partial);
    assert!(has_unresolved_site(&r_g, "ns.ts", 8));
    assert!(!has_unresolved_site(&r_g, "esm.ts", 3));
    assert!(!has_unresolved_site(&r_g, "caller.ts", 2));

    assert_empty_complete(&p, "f_line");
    assert_empty_complete(&p, "helper_line");
}

#[test]
fn exp_iso_001_patch_outside_grant_changes_nothing_visible() {
    // EXP-ISO-001: patch.py outside the grant replaces mod.f = g.
    // Under a grant excluding patch.py, every visible answer must match a repo without patch.py.
    let mod_py = "def f():\n    return 1\ndef f_line():\n    return 2\n";
    let app_py = "import mod\ndef helper():\n    return 3\ndef helper_line():\n    return 4\ndef g():\n    return helper()\nkept = g\ndef make():\n    return mod.f()\n";
    let patch_py = "import mod\nfrom app import g\nmod.f = g\n";

    // Full grant sees the patch: references(g), callers(g, 1), callees(make, 1) are partial.
    let full = resolved(
        "iso-patch-full",
        &[
            ("mod.py", mod_py),
            ("app.py", app_py),
            ("patch.py", patch_py),
        ],
    );
    assert_eq!(refs(&full, references("g")).status, Status::Partial);
    assert_eq!(ask(&full, references("g"), 1).status, Status::Partial);
    assert_eq!(
        outgoing(&full, in_file("make", "app.py"), 1).status,
        Status::Partial
    );

    // Grant excluding patch.py: mod.f() stays certain and closed; references(g) and callers(g) stay complete.
    let grant = Scope::paths(&["mod.py", "app.py"]).unwrap();
    let granted = resolved_in_grant(
        "iso-patch-granted",
        &[
            ("mod.py", mod_py),
            ("app.py", app_py),
            ("patch.py", patch_py),
        ],
        grant,
    );
    let r_g = refs(&granted, references("g"));
    assert_eq!(
        r_g.status,
        Status::Complete,
        "references(g) under grant: {:?}",
        gaps(&r_g)
    );
    assert!(!serde_json::to_string(&r_g).unwrap().contains("patch.py"));

    let c_g = ask(&granted, references("g"), 1);
    assert_eq!(
        c_g.status,
        Status::Complete,
        "callers(g, 1) under grant: {:?}",
        gaps(&c_g)
    );
    assert!(!serde_json::to_string(&c_g).unwrap().contains("patch.py"));

    let cal = outgoing(&granted, in_file("make", "app.py"), 1);
    assert_eq!(
        cal.status,
        Status::Complete,
        "callees(make, 1) under grant: {:?}",
        gaps(&cal)
    );
    assert!(hits(&cal).iter().any(|h| {
        h.symbol.qualified_name == "f"
            && h.certainty == Certainty::Certain
            && h.class == EvidenceClass::Syntactic
    }));
}
