//! EXP-FRESH-005 on answers, for three clauses of the verification method: what a path-limited
//! caller is shown, what a caller of the whole repository is shown, and when two tree IDs can be
//! compared (ZEXP-68). The digest rule and the content states are tested in
//! `zexplore-index/tests/worktree.rs`.
mod support;

use serde_json::{Value, json};
use support::*;
use zexplore::result::QueryResult;
use zexplore_index::snapshot::ContentState;
use zexplore_index::worktree::Scope;

/// `hidden/` uses what `visible/` defines, so an answer could differ with what is in it.
const FILES: [(&str, &str); 4] = [
    ("visible/config.py", "def load(x):\n    return x\n"),
    (
        "visible/app.py",
        "from visible.config import load\n\n\ndef run(x):\n    return load(x)\n",
    ),
    (
        "hidden/secret.py",
        "from visible.config import load\n\n\ndef only_hidden(x):\n    return load(x)\n",
    ),
    ("README.md", "load\n"),
];

fn project(name: &str) -> Project {
    let files = FILES.iter();
    let files = files.map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec()));
    Project::new(name, &files.collect())
}

fn requests() -> Vec<Value> {
    let mut narrowed = references("load");
    narrowed["scope"] = json!(["visible"]);
    vec![
        definitions("load"),
        references("load"),
        search("load"),
        narrowed,
    ]
}

/// Everything that a caller gets for each request, without the time that it took.
fn answers(project: &Project, grant: &Scope) -> Vec<Value> {
    let answer = |request: &Value| {
        let mut result = serde_json::to_value(project.ask_under(grant, request)).unwrap();
        result["usage"]["wall_ms"] = Value::Null;
        result
    };
    requests().iter().map(answer).collect()
}

/// An uncommitted edit of a withheld file, a new one beside it, and then their commit.
fn edit_withheld(project: &Project) {
    let mut text = project.read("hidden/secret.py");
    text.extend_from_slice(b"\n\ndef more(x):\n    return load(x)\n");
    project.write("hidden/secret.py", text);
    project.write(
        "hidden/new.py",
        "from visible.config import load\nload(1)\n",
    );
}

#[test]
fn exp_fresh_005_under_a_limited_grant_withheld_edits_and_commits_change_no_answer() {
    let grant = Scope::paths(&["visible"]).unwrap();
    let project = project("limited");
    scratch::wait_for_file_stamps();
    project.update(&grant);
    let before = answers(&project, &grant);
    let commit = project.git(&["rev-parse", "HEAD"]);

    let check = |when: &str| {
        // First from the index as it is, and then from one that is brought up to date.
        for updated in [false, true] {
            if updated {
                project.update(&grant);
            }
            let now = answers(&project, &grant);
            for ((request, now), before) in requests().iter().zip(&now).zip(&before) {
                assert_eq!(now, before, "{when}, updated {updated}: {request}");
            }
        }
    };
    edit_withheld(&project);
    check("after the edit");
    project.commit("only withheld files");
    check("after the commit");

    let new_commit = project.git(&["rev-parse", "HEAD"]);
    assert_ne!(commit, new_commit);
    for (request, result) in requests().iter().zip(&before) {
        let snapshot = result["snapshot"].as_object().unwrap();
        assert!(!snapshot.contains_key("base"), "{request}: {snapshot:?}");
        let text = result.to_string();
        for word in ["\"revision\"", "\"tree_id\"", "\"object_format\"", &commit] {
            assert!(!text.contains(word), "{request}: {word} in {text}");
        }
    }
    // The comparison does see a change that the caller may see.
    project.write("visible/config.py", "def load(x):\n    return [x]\n");
    project.update(&grant);
    let changed = answers(&project, &grant);
    assert!(changed.iter().zip(&before).all(|(now, then)| now != then));
}

/// The revision, tree ID and object format, as Git says them.
fn head(project: &Project) -> Value {
    json!({
        "revision": project.git(&["rev-parse", "HEAD"]),
        "tree_id": project.git(&["rev-parse", "HEAD^{tree}"]),
        "object_format": project.git(&["rev-parse", "--show-object-format"]),
    })
}

#[test]
fn exp_fresh_005_under_a_full_grant_the_base_is_given_and_a_commit_changes_it() {
    let grant = Scope::whole();
    let project = project("full");
    project.update(&grant);
    let has_base = |expected: &Value, when: &str| {
        for (request, result) in requests().iter().zip(answers(&project, &grant)) {
            assert_eq!(&result["snapshot"]["base"], expected, "{when}: {request}");
        }
    };
    let first = head(&project);
    has_base(&first, "clean");

    edit_withheld(&project);
    project.update(&grant);
    has_base(&first, "with an edit");

    // The commit touches nothing that the narrowed request covers. It gets the base too.
    project.commit("files outside the narrowed scope");
    let second = head(&project);
    for part in ["revision", "tree_id"] {
        assert_ne!(first[part], second[part], "{part}");
    }
    has_base(&second, "committed, index as it was");
    project.update(&grant);
    has_base(&second, "committed and updated");
}

/// A reader of two results that asks whether their committed trees are the same. It follows
/// "Comparing products" in docs/architecture.md: under a full grant, with one object format, and
/// only if both report `exact_commit` for the whole repository. A request that narrowed its scope
/// says nothing about the files outside it. `None` is a refusal: it cannot tell.
fn same_tree(first: (&Value, &QueryResult), second: (&Value, &QueryResult)) -> Option<bool> {
    let base = |(request, result): (&Value, &QueryResult)| {
        let snapshot = result.snapshot.as_ref()?;
        let is_whole = request.get("scope").is_none();
        let is_exact = snapshot.content_state == ContentState::ExactCommit;
        snapshot.base.clone().filter(|_| is_whole && is_exact)
    };
    let (first, second) = (base(first)?, base(second)?);
    (first.object_format == second.object_format).then(|| first.tree_id == second.tree_id)
}

#[test]
fn exp_fresh_005_tree_ids_are_not_compared_for_a_narrowed_scope() {
    let grant = Scope::whole();
    let (one, two) = (project("one"), project("two"));
    one.update(&grant);
    two.update(&grant);
    let whole = references("load");
    let mut narrowed = whole.clone();
    narrowed["scope"] = json!(["visible"]);

    // Two checkouts of the same bytes: the reader can tell that their trees are the same.
    let (a, b) = (one.ask(&whole), two.ask(&whole));
    assert_eq!(same_tree((&whole, &a), (&whole, &b)), Some(true));

    // A file outside the narrowed scope changes in one of them.
    two.write("hidden/secret.py", "def only_hidden(x):\n    return x\n");
    two.update(&grant);
    let (a, b) = (one.ask(&narrowed), two.ask(&narrowed));
    // Each result alone looks fit for the comparison, and the tree IDs are equal.
    for result in [&a, &b] {
        let snapshot = result.snapshot.as_ref().unwrap();
        assert_eq!(snapshot.content_state, ContentState::ExactCommit);
        assert!(snapshot.base.is_some());
    }
    assert_eq!(a.snapshot, b.snapshot);
    assert_eq!(same_tree((&narrowed, &a), (&narrowed, &b)), None);
    // Nor can one narrowed result be compared with a whole one.
    let all = one.ask(&whole);
    assert_eq!(same_tree((&whole, &all), (&narrowed, &b)), None);
    // Asked for the whole repository, the changed checkout says that it is not its commit.
    let changed = two.ask(&whole);
    assert_eq!(same_tree((&whole, &all), (&whole, &changed)), None);

    // A limited caller has no tree ID to compare.
    let part = Scope::paths(&["visible"]).unwrap();
    one.update(&part);
    let limited = one.ask_under(&part, &whole);
    assert_eq!(same_tree((&whole, &limited), (&whole, &limited)), None);
}
