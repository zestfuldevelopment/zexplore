//! The listing of a worktree against real files and real Git (EXP-FRESH-005, EXP-PLAT-002).
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use zexplore_index::snapshot::ContentState::{self, *};
use zexplore_index::worktree::{Change, Entry, Known, Listing, Scope, Why, Worktree, changes};

/// A new directory that is removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("zexplore worktree {} {n}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Dir(path)
    }

    /// A repository with one commit of `src/a.rs`, `docs/b.md` and `.gitignore`.
    fn repository() -> Dir {
        let dir = Dir::new();
        dir.git(&["init", "-q", "-b", "main"]);
        dir.git(&["config", "core.autocrlf", "false"]);
        dir.write("src/a.rs", "fn a() {}\n");
        dir.write("docs/b.md", "text\n");
        dir.write(".gitignore", "*.log\nout/\n");
        dir.commit();
        dir
    }

    fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(["-c", "protocol.file.allow=always"])
            .args(args)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "git {args:?}: {error}");
        String::from_utf8(out.stdout).unwrap().trim().into()
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "x"]);
    }

    fn worktree(&self, grant: Scope) -> Worktree {
        Worktree {
            root: self.0.clone(),
            grant,
            outer_ignore_rules: String::new(),
        }
    }

    fn list(&self) -> Listing {
        self.same_in_one_pass(Scope::whole());
        self.worktree(Scope::whole()).list(None).unwrap()
    }

    fn list_under(&self, grant: &[&str]) -> Listing {
        let grant = Scope::paths(grant).unwrap();
        self.same_in_one_pass(grant.clone());
        self.worktree(grant).list(None).unwrap()
    }

    /// Everything on disk without Git's own files, and a name that is not there.
    fn on_disk(&self) -> Vec<String> {
        let mut found = vec!["not-there".to_owned()];
        let mut next = vec![self.0.clone()];
        while let Some(directory) = next.pop() {
            let Ok(entries) = fs::read_dir(directory) else {
                continue;
            };
            for entry in entries.map(Result::unwrap) {
                let path = entry.path();
                let relative = path.strip_prefix(&self.0).unwrap().to_str();
                let Some(relative) = relative.filter(|_| entry.file_name() != ".git") else {
                    continue;
                };
                found.push(relative.replace('\\', "/"));
                if entry.file_type().unwrap().is_dir() {
                    next.push(path);
                }
            }
        }
        found
    }

    /// Checks for every path that one pass over the grant says the same about it as a pass of its
    /// own (EXP-FRESH-004). Returns the paths for which only a pass of its own can tell.
    fn same_in_one_pass(&self, grant: Scope) -> Vec<String> {
        let worktree = self.worktree(grant.clone());
        let mut alone = vec![];
        let on_disk = self.on_disk();
        // A request cannot name every file, such as one with a line break in its name.
        let on_disk = on_disk.iter().filter(|path| Scope::paths(&[path]).is_ok());
        for path in on_disk.filter(|path| grant.contains(path)) {
            if !tells_in_one_pass(&worktree, path) {
                alone.push(path.clone());
            }
        }
        alone.sort();
        alone
    }
}

/// Whether one pass over the grant tells about a path. Then it says the same as a pass of its own.
fn tells_in_one_pass(worktree: &Worktree, path: &str) -> bool {
    let part = [path.to_owned()];
    let all = worktree.list(None).unwrap();
    let once = worktree.check_with(&part, &mut Known::default());
    let (listing, in_part) = once.unwrap();
    assert_eq!(listing, all, "with {path}");
    if let Some(in_part) = &in_part {
        assert_eq!(in_part, &worktree.list(Some(&part)).unwrap(), "{path}");
    }
    in_part.is_some()
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn paths(listing: &Listing) -> Vec<&str> {
    listing.entries.keys().map(String::as_str).collect()
}

fn state(listing: &Listing) -> (Option<bool>, ContentState) {
    (listing.uncommitted_changes, listing.content_state)
}

#[cfg(unix)]
fn link(target: &str, at: &Path) -> bool {
    std::os::unix::fs::symlink(target, at).unwrap();
    true
}

/// Windows allows links only with a privilege that a runner may not have.
#[cfg(windows)]
fn link(target: &str, at: &Path) -> bool {
    let made = std::os::windows::fs::symlink_file(target.replace('/', "\\"), at).is_ok();
    if !made {
        eprintln!("NOT TESTED: this host does not allow symlinks");
    }
    made
}

#[test]
fn exp_fresh_005_the_digest_follows_its_published_rule() {
    // Computed with sha256sum from the rule's text, not with this crate.
    let dir = Dir::new();
    dir.write("b", "2\n");
    dir.write("a/c", "1\n");
    let listing = dir.list();
    let expected = "f2ebde1e9da640601fddd45258343ce4e15163fda3de47306c547bc3e841f962";
    assert_eq!(listing.digest.as_str(), expected);
    assert_eq!(state(&listing), (None, NotGit));
    assert!(listing.base.is_none());
}

#[test]
fn exp_fresh_005_a_clean_tree_is_exactly_its_commit() {
    let dir = Dir::repository();
    let listing = dir.list();
    assert_eq!(paths(&listing), [".gitignore", "docs/b.md", "src/a.rs"]);
    assert_eq!(state(&listing), (Some(false), ExactCommit));
    let base = listing.base.unwrap();
    assert_eq!(base.revision, dir.git(&["rev-parse", "HEAD"]));
    assert_eq!(base.tree_id, dir.git(&["rev-parse", "HEAD^{tree}"]));
    assert_eq!(base.object_format, "sha1");
}

#[test]
fn exp_fresh_005_every_kind_of_change_moves_the_digest() {
    let dir = Dir::repository();
    let clean = dir.list().digest;
    let mut seen = vec![clean.clone()];
    let mut changed = |what: &str| {
        let listing = dir.list();
        let after = (Some(true), CommitPlusChanges);
        assert_eq!(state(&listing), after, "{what}");
        assert!(!seen.contains(&listing.digest), "{what}");
        seen.push(listing.digest);
    };
    dir.write("src/a.rs", "fn b() {}\n");
    changed("one changed byte");
    dir.write("src/new.rs", "");
    changed("an untracked file");
    fs::remove_file(dir.0.join("docs/b.md")).unwrap();
    changed("a deleted file");
    dir.git(&["add", "-A"]);
    // Staging moves no byte on disk.
    assert_eq!(&dir.list().digest, seen.last().unwrap());

    dir.git(&["reset", "-q", "--hard"]);
    assert_eq!(dir.list().digest, clean);
}

#[test]
fn exp_fresh_005_an_ignored_file_is_left_out_and_rules_out_exact_commit() {
    let dir = Dir::repository();
    let clean = dir.list();
    for ignored in ["x.log", "out/deep/x"] {
        dir.write(ignored, "1");
        let listing = dir.list();
        assert_eq!(listing.digest, clean.digest);
        assert_eq!(state(&listing), (Some(false), CommitPlusChanges));
        fs::remove_file(dir.0.join(ignored)).unwrap();
    }
    // An empty ignored directory holds no file.
    assert_eq!(dir.list(), clean);

    // A tracked file counts even if a rule matches it.
    dir.write("out/kept", "1");
    dir.git(&["add", "-f", "out/kept"]);
    assert!(paths(&dir.list()).contains(&"out/kept"));
}

#[test]
fn exp_fresh_005_ignore_rules_match_git() {
    let dir = Dir::repository();
    dir.write(
        ".gitignore",
        "*.log\n/top\nbuild/\n!keep.log\na/**/z\n\\#x\n",
    );
    dir.write("sub/.gitignore", "!again.log\n/only\n*.tmp\n");
    let mut names = vec!["x.log", "keep.log", "top", "sub/top", "build/x", "#x"];
    names.extend(["sub/build/keep.log", "sub/again.log", "sub/other.log"]);
    names.extend(["sub/only", "sub/deep/only", "sub/x.tmp", "x.tmp"]);
    names.extend(["a/z", "a/b/c/z", "a/b/c/y", "excluded"]);
    names.iter().for_each(|name| dir.write(name, name));
    dir.write(".git/info/exclude", "excluded\n");
    let git = dir.git(&[
        "-c",
        "core.quotepath=off",
        "ls-files",
        "-co",
        "--exclude-standard",
    ]);
    let mut expected: Vec<&str> = git.lines().collect();
    expected.sort();
    assert_eq!(paths(&dir.list()), expected);
}

#[test]
fn exp_fresh_005_a_converted_checkout_is_not_exact() {
    let dir = Dir::repository();
    dir.write(".gitattributes", "*.rs text eol=crlf\n");
    dir.commit();
    dir.write("src/a.rs", "fn a() {}\r\n");
    assert_eq!(state(&dir.list()), (Some(false), CommitPlusChanges));
    dir.write("src/a.rs", "fn b() {}\r\n");
    assert_eq!(state(&dir.list()), (Some(true), CommitPlusChanges));

    // Without a rule that converts, the same bytes are an edit.
    dir.write(".gitattributes", "");
    dir.commit();
    dir.write("docs/b.md", "text\r\n");
    assert_eq!(state(&dir.list()), (Some(true), CommitPlusChanges));
}

/// EXP-FRESH-005: Git converts line endings always, never, or only if the file looks like text.
#[test]
fn exp_fresh_005_a_conversion_is_assumed_only_where_git_makes_it() {
    // `None` where Git's own guess would have to be repeated.
    type Case = (
        &'static str,
        &'static str,
        &'static [u8],
        &'static [u8],
        Option<bool>,
    );
    let cases: [Case; 12] = [
        ("* text=auto\n", "false", b"a\n", b"a\r\n", Some(false)),
        ("* text=auto\n", "false", b"a\0b\n", b"a\0b\r\n", Some(true)),
        ("* text=auto\n", "false", b"a\rb\n", b"a\rb\r\n", Some(true)),
        ("* text=auto\n", "false", b"a\x01\n", b"a\x01\r\n", None),
        ("* text\n", "false", b"a\0b\n", b"a\0b\r\n", Some(false)),
        ("* -text\n", "true", b"a\n", b"a\r\n", Some(true)),
        ("* eol=crlf\n", "false", b"a\n", b"a\r\n", Some(false)),
        ("* -text eol=crlf\n", "true", b"a\n", b"a\r\n", Some(true)),
        ("* crlf=input\n", "false", b"a\n", b"a\r\n", Some(false)),
        ("", "true", b"a\n", b"a\r\n", Some(false)),
        ("", "input", b"a\0b\n", b"a\0b\r\n", Some(true)),
        ("", "false", b"a\n", b"a\r\n", Some(true)),
    ];
    for (rules, setting, committed, on_disk, expected) in cases {
        let dir = Dir::repository();
        dir.write(".gitattributes", rules);
        dir.write("src/x.dat", committed);
        dir.commit();
        dir.git(&["config", "core.autocrlf", setting]);
        dir.write("src/x.dat", on_disk);
        let what = format!("{rules:?} autocrlf={setting} {on_disk:?}");
        let listing = dir.list();
        assert_eq!(state(&listing), (expected, CommitPlusChanges), "{what}");
        // The name that Git gives the file after its own conversion.
        let git = dir.git(&["hash-object", "--path=src/x.dat", "src/x.dat"]);
        let changed = git != dir.git(&["rev-parse", "HEAD:src/x.dat"]);
        assert_eq!(
            changed,
            expected.unwrap_or(changed),
            "Git disagrees: {what}"
        );
    }
}

#[test]
fn exp_fresh_005_a_file_in_place_of_a_link_is_a_change_where_git_makes_links() {
    let dir = Dir::repository();
    dir.write("target", "a.rs");
    let blob = dir.git(&["hash-object", "-w", "target"]);
    fs::remove_file(dir.0.join("target")).unwrap();
    let record = format!("120000,{blob},src/l");
    dir.git(&["update-index", "--add", "--cacheinfo", &record]);
    dir.git(&["commit", "-q", "-m", "link"]);
    dir.write("src/l", "a.rs");
    for (links, changed) in [("true", true), ("false", false)] {
        dir.git(&["config", "core.symlinks", links]);
        let status = dir.git(&["status", "--porcelain"]);
        assert_eq!(!status.is_empty(), changed, "{links}: {status}");
        let expected = (Some(changed), CommitPlusChanges);
        assert_eq!(state(&dir.list()), expected, "{links}");
    }
}

#[test]
fn exp_fresh_005_ignore_rules_follow_the_case_setting() {
    let dir = Dir::repository();
    dir.write("src/x.LOG", "1");
    dir.write("Out/y", "1");
    for (folds, listed) in [("true", false), ("false", true)] {
        dir.git(&["config", "core.ignorecase", folds]);
        let status = dir.git(&["status", "--porcelain"]);
        assert_eq!(!status.is_empty(), listed, "{folds}: {status}");
        let listing = dir.list();
        assert_eq!(paths(&listing).contains(&"src/x.LOG"), listed, "{folds}");
        assert_eq!(paths(&listing).contains(&"Out/y"), listed, "{folds}");
        assert_eq!(state(&listing), (Some(listed), CommitPlusChanges));
    }
}

/// EXP-FRESH-005: what could not be looked up is not absent.
#[cfg(unix)]
#[test]
fn exp_fresh_005_a_scope_that_cannot_be_looked_up_is_unknown() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::repository();
    dir.write("src/notes.rs", "1");
    let worktree = dir.worktree(Scope::whole());
    let list = |path: &str| worktree.list(Some(&[path.into()])).unwrap();
    // Really absent.
    let absent = list("src/none.rs");
    assert!(absent.entries.is_empty());
    assert_eq!(state(&absent), (Some(false), ExactCommit));

    let src = dir.0.join("src");
    fs::set_permissions(&src, fs::Permissions::from_mode(0o111)).unwrap();
    let locked = fs::read_dir(&src).is_err();
    let listings = ["src/notes.rs", "src/none.rs", "src"].map(|path| (path, list(path)));
    fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
    if !locked {
        eprintln!("NOT TESTED: this user can list every directory");
        return;
    }
    for (path, listing) in listings {
        assert_eq!(listing.entries[path], Entry::Unread);
        assert_eq!(state(&listing), (None, Unknown), "{path}");
    }
}

/// EXP-FRESH-005: a scope inside another repository is not an empty part of this one.
#[test]
fn exp_fresh_005_a_scope_inside_a_nested_repository_is_unknown() {
    let dir = Dir::repository();
    let inner = Dir(dir.0.join("vendored"));
    fs::create_dir(&inner.0).unwrap();
    inner.git(&["init", "-q"]);
    inner.write("x.rs", "1");
    let worktree = dir.worktree(Scope::whole());
    let listing = worktree.list(Some(&["vendored/x.rs".into()])).unwrap();
    assert!(listing.entries.is_empty());
    assert_eq!(listing.skipped[0].why, Why::NestedRepository);
    assert_eq!(state(&listing), (None, Unknown));
}

#[test]
fn exp_fresh_005_a_filter_is_never_run() {
    let dir = Dir::repository();
    dir.write(".gitattributes", "*.md filter=x\n");
    dir.commit();
    let marker = dir.0.join("marker.log");
    let hook = format!(
        "touch '{}'",
        marker.display().to_string().replace('\\', "/")
    );
    dir.git(&["config", "filter.x.clean", &hook]);
    dir.git(&["config", "core.fsmonitor", &hook]);
    dir.write("docs/b.md", "other\n");
    assert_eq!(state(&dir.list()), (None, CommitPlusChanges));
    assert!(!marker.exists());
    // The trap itself works.
    dir.git(&["status"]);
    assert!(marker.exists());
}

#[test]
fn exp_fresh_005_a_change_of_mode_alone_moves_the_tree_and_not_the_digest() {
    let dir = Dir::repository();
    let before = dir.list();
    dir.git(&["update-index", "--chmod=+x", "src/a.rs"]);
    dir.git(&["commit", "-q", "-m", "mode"]);
    let after = dir.list();
    assert_eq!(after.digest, before.digest);
    assert_eq!(after.content_state, ExactCommit);
    assert_ne!(after.base.unwrap().tree_id, before.base.unwrap().tree_id);
}

#[test]
fn exp_fresh_005_a_link_counts_by_its_target_and_is_not_followed() {
    let (dir, outside) = (Dir::repository(), Dir::new());
    outside.write("secret", "1");
    if !link("a.rs", &dir.0.join("src/link")) {
        return;
    }
    dir.commit();
    let before = dir.list();
    assert!(matches!(before.entries["src/link"], Entry::Link { .. }));
    if cfg!(unix) {
        assert_eq!(state(&before), (Some(false), ExactCommit));
    }
    fs::remove_file(dir.0.join("src/link")).unwrap();
    link(
        outside.0.join("secret").to_str().unwrap(),
        &dir.0.join("src/link"),
    );
    let after = dir.list();
    assert_ne!(after.digest, before.digest);
    outside.write("secret", "2");
    assert_eq!(dir.list(), after);
}

/// EXP-PLAT-002. On Windows a junction needs no privilege.
#[test]
fn exp_plat_002_a_linked_directory_adds_no_outside_content() {
    let (dir, outside) = (Dir::repository(), Dir::new());
    outside.write("secret.rs", "fn secret() {}\n");
    let at = dir.0.join("src/away");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside.0, &at).unwrap();
    #[cfg(windows)]
    assert!(
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&at, &outside.0])
            .status()
            .unwrap()
            .success()
    );
    let listing = dir.list();
    assert!(matches!(listing.entries["src/away"], Entry::Link { .. }));
    assert!(!paths(&listing).iter().any(|path| path.contains("secret")));
    // Nor through a scope that names something behind the link.
    for grant in ["src/away/secret.rs", "src/away"] {
        let listing = dir.list_under(&[grant]);
        assert!(!paths(&listing).iter().any(|path| path.contains("secret")));
    }
    #[cfg(windows)]
    fs::remove_dir(at).unwrap();
}

#[test]
fn exp_plat_002_spellings_stay_apart_or_collide_visibly() {
    let dir = Dir::repository();
    // Git records both, whatever this filesystem can hold. On macOS it would join the second pair.
    dir.git(&["config", "core.precomposeunicode", "false"]);
    let blob = dir.git(&["rev-parse", "HEAD:src/a.rs"]);
    let pairs = [("Case.rs", "case.rs"), ("caf\u{e9}.rs", "cafe\u{301}.rs")];
    for name in pairs.iter().flat_map(|(a, b)| [a, b]) {
        let record = format!("100644,{blob},src/{name}");
        dir.git(&["update-index", "--add", "--cacheinfo", &record]);
    }
    dir.git(&["commit", "-q", "-m", "pairs"]);
    dir.git(&["reset", "-q", "--hard"]);
    let listing = dir.list();
    let mut missing = 0;
    for (a, b) in pairs.map(|(a, b)| (format!("src/{a}"), format!("src/{b}"))) {
        let present = [&a, &b].map(|path| listing.entries.contains_key(path));
        if present == [true, true] {
            continue;
        }
        missing += 1;
        assert!(present[0] || present[1], "{a} was lost");
        let reported =
            |c: &&zexplore_index::worktree::Collision| c.recorded == a || c.recorded == b;
        let collision = listing.collisions.iter().find(reported).expect(&a);
        assert!(listing.entries.contains_key(&collision.on_disk));
    }
    assert_eq!(listing.collisions.len(), missing);
    let expected = if missing == 0 { ExactCommit } else { Unknown };
    assert_eq!(listing.content_state, expected);
    println!("{missing} of 2 pairs collide on this filesystem");
}

#[test]
fn exp_plat_002_a_path_with_spaces_and_unicode_keeps_its_name() {
    let dir = Dir::repository();
    dir.write("sp ace/\u{65e5}\u{672c} \u{1f980}.rs", "x");
    dir.commit();
    let listing = dir.list();
    assert!(paths(&listing).contains(&"sp ace/\u{65e5}\u{672c} \u{1f980}.rs"));
    assert_eq!(listing.content_state, ExactCommit);
}

#[test]
fn exp_fresh_005_a_submodule_counts_by_its_commit() {
    let (dir, inner) = (Dir::repository(), Dir::repository());
    let url = inner.0.display().to_string();
    dir.git(&["submodule", "--quiet", "add", &url, "sub"]);
    dir.commit();
    let before = dir.list();
    let commit = inner.git(&["rev-parse", "HEAD"]);
    let entry = Entry::Submodule {
        commit: Some(commit),
    };
    assert_eq!(before.entries["sub"], entry);
    assert!(!paths(&before).iter().any(|path| path.starts_with("sub/")));
    assert_eq!(state(&before), (None, Unknown));

    let sub = Dir(dir.0.join("sub"));
    sub.commit();
    let after = dir.list();
    assert_ne!(after.digest, before.digest);
    assert_eq!(state(&after), (Some(true), Unknown));
}

#[test]
fn exp_fresh_005_a_limited_grant_shows_no_trace_of_withheld_files() {
    let dir = Dir::repository();
    dir.write("src/x.log", "1");
    let before = dir.list_under(&["src"]);
    // The rule that ignores `x.log` lies outside the grant, so it is not applied.
    assert_eq!(paths(&before), ["src/a.rs", "src/x.log"]);
    assert!(before.base.is_none());
    dir.write("docs/b.md", "edited\n");
    assert_eq!(dir.list_under(&["src"]), before);
    dir.write(".gitignore", "src/\n");
    assert_eq!(dir.list_under(&["src"]), before);
    dir.git(&["add", "docs", ".gitignore"]);
    dir.git(&["commit", "-q", "-m", "withheld"]);
    assert_eq!(dir.list_under(&["src"]), before);

    // A request that narrows a full grant still gets the base.
    let narrowed = dir.worktree(Scope::whole());
    let listing = narrowed.list(Some(&["docs".into()])).unwrap();
    assert_eq!(paths(&listing), ["docs/b.md"]);
    assert!(listing.base.is_some());
    assert_eq!(state(&listing), (Some(false), ExactCommit));
}

#[test]
fn exp_fresh_005_a_sparse_checkout_differs_without_uncommitted_changes() {
    let dir = Dir::repository();
    dir.git(&["sparse-checkout", "set", "--no-cone", "/src/"]);
    let listing = dir.list();
    assert_eq!(paths(&listing), ["src/a.rs"]);
    assert_eq!(dir.git(&["status", "--porcelain"]), "");
    assert_eq!(state(&listing), (Some(false), CommitPlusChanges));
    // A missing file that Git did not leave out is a change.
    fs::remove_file(dir.0.join("src/a.rs")).unwrap();
    assert_eq!(state(&dir.list()), (Some(true), CommitPlusChanges));
}

#[test]
fn exp_fresh_005_a_linked_worktree_has_its_own_commit_and_files() {
    let (dir, parent) = (Dir::repository(), Dir::new());
    let linked = Dir(parent.0.join("linked"));
    let at = linked.0.to_str().unwrap();
    dir.git(&["worktree", "add", "-q", "-b", "other", at]);
    linked.write("src/a.rs", "fn b() {}\n");
    assert_eq!(state(&linked.list()), (Some(true), CommitPlusChanges));
    linked.commit();
    let listing = linked.list();
    assert_eq!(state(&listing), (Some(false), ExactCommit));
    assert_ne!(listing.base, dir.list().base);
    assert_eq!(state(&dir.list()), (Some(false), ExactCommit));
}

#[test]
fn exp_fresh_005_before_the_first_commit_there_is_no_base() {
    let dir = Dir::new();
    dir.git(&["init", "-q"]);
    dir.write("a", "1");
    let listing = dir.list();
    assert_eq!(state(&listing), (Some(true), CommitPlusChanges));
    assert!(listing.base.is_none() && listing.git_error.is_none());
}

#[test]
fn exp_fresh_005_a_broken_repository_is_unknown_and_not_an_error_free_answer() {
    let dir = Dir::repository();
    fs::write(dir.0.join(".git/HEAD"), "nonsense").unwrap();
    let listing = dir.list();
    assert_eq!(state(&listing), (None, Unknown));
    assert!(listing.git_error.is_some());
    assert!(paths(&listing).contains(&"src/a.rs"));
}

#[test]
fn a_nested_repository_is_reported_and_not_read() {
    let dir = Dir::repository();
    let inner = Dir(dir.0.join("vendored"));
    fs::create_dir(&inner.0).unwrap();
    inner.git(&["init", "-q"]);
    inner.write("x.rs", "1");
    let listing = dir.list();
    assert!(!paths(&listing).contains(&"vendored/x.rs"));
    assert_eq!(listing.skipped[0].path, "vendored");
    assert_eq!(listing.skipped[0].why, Why::NestedRepository);
    assert_eq!(listing.content_state, Unknown);
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_listed_as_unread() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::repository();
    let path = dir.0.join("src/a.rs");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&path).is_ok() {
        eprintln!("NOT TESTED: this user can read every file");
        return;
    }
    let listing = dir.list();
    assert_eq!(listing.entries["src/a.rs"], Entry::Unread);
    assert_eq!(state(&listing), (None, Unknown));
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_utf_8_is_reported() {
    use std::os::unix::ffi::OsStrExt;
    let dir = Dir::repository();
    let clean = dir.list().digest;
    for name in [&b"bad\xff"[..], b"line\nbreak"] {
        fs::write(dir.0.join(std::ffi::OsStr::from_bytes(name)), "1").unwrap();
    }
    let listing = dir.list();
    assert_eq!(listing.digest, clean);
    assert_eq!(listing.skipped.len(), 2);
    let unsupported = |s: &zexplore_index::worktree::Skipped| s.why == Why::UnsupportedName;
    assert!(listing.skipped.iter().all(unsupported));
    assert_eq!(listing.content_state, Unknown);
    // The same once Git has recorded them.
    dir.commit();
    assert_eq!(dir.list().skipped, listing.skipped);
}

/// Longer than the time in which two edits can look the same.
fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(2_300));
}

/// Checks with `known`, and requires what reading every byte gives.
fn check(dir: &Dir, known: &mut Known) -> Listing {
    let worktree = dir.worktree(Scope::whole());
    let quick = worktree.check(None, known).unwrap();
    assert_eq!(quick, worktree.list(None).unwrap());
    quick
}

#[test]
fn exp_fresh_004_only_files_that_may_have_changed_are_read_again() {
    let dir = Dir::repository();
    let mut known = Known::default();
    let first = check(&dir, &mut known);
    assert_eq!(known.files_read, 3);
    // Just written, so a later edit could still have the same time.
    check(&dir, &mut known);
    assert_eq!(known.files_read, 3);
    settle();
    check(&dir, &mut known);
    check(&dir, &mut known);
    let reuses = known.files_read == 0;
    println!("files are reused on this filesystem: {reuses}");
    assert!(reuses || known.files_read == 3);
    if cfg!(not(target_os = "linux")) {
        assert!(!reuses);
    }

    dir.write("src/a.rs", "fn b() {}\n");
    dir.write("src/new.rs", "");
    fs::remove_file(dir.0.join("docs/b.md")).unwrap();
    let edited = check(&dir, &mut known);
    if reuses {
        assert_eq!(known.files_read, 2);
    }
    let found = changes(&first.entries, &edited.entries);
    let expected = [
        ("docs/b.md", Change::Deleted),
        ("src/a.rs", Change::Changed),
        ("src/new.rs", Change::Added),
    ];
    assert!(
        found
            .iter()
            .map(|(path, c)| (path.as_str(), *c))
            .eq(expected)
    );

    // Git's own records move without any file.
    dir.git(&["add", "-A"]);
    check(&dir, &mut known);
    dir.commit();
    let committed = check(&dir, &mut known);
    assert_eq!(committed.digest, edited.digest);
    assert_eq!(state(&committed), (Some(false), ExactCommit));

    // Other scopes share nothing with it.
    let narrowed = dir.worktree(Scope::whole());
    let listing = narrowed.check(Some(&["src".into()]), &mut known).unwrap();
    assert_eq!(paths(&listing), ["src/a.rs", "src/new.rs"]);
}

/// EXP-FRESH-004: what one process found is of use to the next, and never hides a change.
#[test]
fn exp_fresh_004_a_saved_pass_can_be_restored() {
    let dir = Dir::repository();
    let mut known = Known::default();
    settle();
    let first = check(&dir, &mut known);
    let own = |(path, entry, record): (&str, &Entry, String)| (path.into(), entry.clone(), record);
    let records: Vec<(String, Entry, String)> = known.records().map(own).collect();
    assert!(records.iter().map(|r| (&r.0, &r.1)).eq(&first.entries));
    let Some(context) = known.context() else {
        assert_ne!(std::env::consts::OS, "linux");
        return;
    };
    let restore = |context: &str, records: &[(String, Entry, String)]| {
        let mut known = Known::restore(Scope::whole(), context, records.to_vec());
        check(&dir, &mut known);
        known.files_read
    };
    // 0 on ext4, and 3 where nothing is reused.
    let reused = 3 - restore(&context, &records);
    assert!(reused == 3 || reused == 0);
    let damaged: Vec<_> = records
        .iter()
        .map(|(path, entry, record)| (path.clone(), entry.clone(), record.replace(' ', "")))
        .collect();
    assert_eq!(restore(&context, &damaged), 3);
    assert_eq!(restore(&context, &[]), 3);
    // Another start of the machine, object format or version of the records.
    let another = [
        format!("{context}0"),
        context.replace("sha1", "sha256"),
        context.replace("known-1", "known-2"),
        String::new(),
    ];
    for context in another {
        assert_eq!(restore(&context, &records), 3, "{context}");
    }
    dir.write("src/a.rs", "fn b() {}\n");
    assert_eq!(
        restore(&context, &records),
        3 - reused + usize::from(reused == 3)
    );
}

#[test]
fn the_bytes_of_a_file_are_the_ones_that_were_listed() {
    let dir = Dir::repository();
    let worktree = dir.worktree(Scope::paths(&["src"]).unwrap());
    let listing = worktree.list(None).unwrap();
    let Entry::File { sha256 } = &listing.entries["src/a.rs"] else {
        panic!("not a file");
    };
    let bytes = worktree.bytes("src/a.rs", sha256);
    assert_eq!(bytes.as_deref(), Some(&b"fn a() {}\n"[..]));
    dir.write("docs/b.md", "fn a() {}\n");
    assert_eq!(
        worktree.bytes("docs/b.md", sha256),
        None,
        "outside the grant"
    );
    dir.write("src/a.rs", "fn b() {}\n");
    assert_eq!(worktree.bytes("src/a.rs", sha256), None);
}

/// Changes the second byte through a memory mapping whose page is dirty already.
struct Mapped {
    at: *mut u8,
    _file: fs::File,
}

impl Mapped {
    fn new(path: &Path) -> Mapped {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        #[cfg(unix)]
        let at = {
            use std::os::fd::AsRawFd;
            let access = libc::PROT_READ | libc::PROT_WRITE;
            let (none, fd) = (std::ptr::null_mut(), file.as_raw_fd());
            // SAFETY: the file is open and holds more than two bytes.
            let at = unsafe { libc::mmap(none, 2, access, libc::MAP_SHARED, fd, 0) };
            assert_ne!(at, libc::MAP_FAILED);
            at.cast::<u8>()
        };
        #[cfg(windows)]
        let at = {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::Memory as memory;
            let (none, handle) = (std::ptr::null(), file.as_raw_handle());
            // SAFETY: the file is open and holds more than two bytes.
            let at = unsafe {
                let access = memory::PAGE_READWRITE;
                let mapping = memory::CreateFileMappingW(handle, none, access, 0, 0, none.cast());
                assert!(!mapping.is_null());
                memory::MapViewOfFile(mapping, memory::FILE_MAP_WRITE, 0, 0, 0).Value
            };
            assert!(!at.is_null());
            at.cast::<u8>()
        };
        Mapped { at, _file: file }
    }

    fn write(&self, at: usize, byte: u8) {
        // SAFETY: the mapping covers the first two bytes and stays until the process ends.
        unsafe { self.at.add(at).write_volatile(byte) };
    }
}

/// EXP-FRESH-004: an edit that keeps size, time and file ID must not pass as current. `check`
/// compares each answer with a reading of every byte.
fn require_found(dir: &Dir, edit: impl FnOnce(&Path)) {
    let mut known = Known::default();
    settle();
    let before = check(dir, &mut known);
    edit(&dir.0.join("src/a.rs"));
    assert_ne!(check(dir, &mut known).digest, before.digest);
}

/// Writes text of the same length and puts the time of the last write back to `time`.
fn write_as_of(path: &Path, text: &str, time: std::time::SystemTime) {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    let mut file = options.write(true).create(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
    file.set_modified(time).unwrap();
}

#[test]
fn exp_fresh_004_an_edit_that_puts_the_time_back_is_found() {
    require_found(&Dir::repository(), |path| {
        let time = fs::metadata(path).unwrap().modified().unwrap();
        write_as_of(path, "fn b() {}\n", time);
    });
}

#[test]
fn exp_fresh_004_another_file_in_the_same_place_is_found() {
    require_found(&Dir::repository(), |path| {
        let time = fs::metadata(path).unwrap().modified().unwrap();
        let other = path.with_extension("log");
        write_as_of(&other, "fn c() {}\n", time);
        fs::rename(&other, path).unwrap();
    });
}

#[test]
fn exp_fresh_004_a_second_write_through_a_mapping_is_found() {
    let dir = Dir::repository();
    let mapped = Mapped::new(&dir.0.join("src/a.rs"));
    mapped.write(0, b'F');
    require_found(&dir, |_| mapped.write(1, b'N'));
}

/// Where a mapped write leaves no trace, every file is read each time.
#[cfg(target_os = "linux")]
#[test]
fn exp_fresh_004_nothing_is_reused_on_tmpfs() {
    let dir = Dir(PathBuf::from(format!(
        "/dev/shm/zexplore-{}",
        std::process::id()
    )));
    if fs::create_dir(&dir.0).is_err() {
        eprintln!("NOT TESTED: no tmpfs at /dev/shm");
        return;
    }
    dir.write("a", "123");
    let mapped = Mapped::new(&dir.0.join("a"));
    mapped.write(0, b'x');
    settle();
    let mut known = Known::default();
    let before = check(&dir, &mut known);
    mapped.write(1, b'x');
    assert_ne!(check(&dir, &mut known).digest, before.digest);
    assert_eq!(known.files_read, 1);
}

/// What lies above a folder can decide what is in it. Then one pass over the grant does not enter
/// it, and only a pass of its own can tell.
#[test]
fn exp_fresh_004_one_pass_tells_about_a_folder_unless_something_above_it_decides() {
    let dir = Dir::repository();
    dir.write("src/deep/c.rs", "fn c() {}\n");
    dir.write("src/deep/note.log", "ignored\n");
    dir.write("out/kept/d.rs", "fn d() {}\n");
    assert_eq!(
        dir.same_in_one_pass(Scope::whole()),
        ["out/kept", "out/kept/d.rs"]
    );

    let nested = Dir::repository();
    nested.write("inner/src/e.rs", "fn e() {}\n");
    nested.git(&["init", "-q", "inner"]);
    assert_eq!(
        nested.same_in_one_pass(Scope::whole()),
        ["inner/src", "inner/src/e.rs"]
    );
}

/// Two folders at once, and a change in one of them.
#[test]
fn exp_fresh_004_one_pass_takes_several_folders_and_what_is_known() {
    let dir = Dir::repository();
    dir.write("web/c.ts", "let c;\n");
    dir.write("webs/d.ts", "let d;\n");
    dir.commit();
    settle();
    let worktree = dir.worktree(Scope::whole());
    let parts = ["src".to_owned(), "web".to_owned()];
    let mut known = Known::default();
    let (_, first) = worktree.check_with(&parts, &mut known).unwrap();
    assert_eq!(paths(&first.unwrap()), ["src/a.rs", "web/c.ts"]);
    dir.write("web/c.ts", "let changed;\n");
    dir.write("webs/d.ts", "let changed;\n");
    let (all, second) = worktree.check_with(&parts, &mut known).unwrap();
    assert_eq!(all, worktree.list(None).unwrap());
    assert_eq!(second.unwrap(), worktree.list(Some(&parts)).unwrap());
    assert_eq!(known.files_read, 2);
}

/// A conflict, or a record that is no file, a link or a submodule, says something about its own
/// folder only.
#[test]
fn exp_fresh_004_one_pass_keeps_what_git_recorded_apart() {
    let dir = Dir::repository();
    dir.git(&["checkout", "-q", "-b", "other"]);
    dir.write("docs/b.md", "one\n");
    dir.commit();
    dir.git(&["checkout", "-q", "main"]);
    dir.write("docs/b.md", "two\n");
    dir.commit();
    let merge = [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.invalid",
        "merge",
        "-q",
        "other",
    ];
    let merged = Command::new("git").current_dir(&dir.0).args(merge).output();
    assert!(!merged.unwrap().status.success());
    assert_eq!(state(&dir.list()).0, Some(true));
    let src = ["src".to_owned()];
    let part = dir
        .worktree(Scope::whole())
        .check_with(&src, &mut Known::default());
    let part = part.unwrap().1.unwrap();
    assert_eq!(state(&part), (Some(false), ExactCommit));
}

/// An ignored directory with a tracked file is entered, so nothing above decides about its files.
#[test]
fn exp_fresh_004_one_pass_enters_an_ignored_directory_with_tracked_files() {
    let dir = Dir::repository();
    dir.write("out/kept.rs", "fn k() {}\n");
    dir.git(&["add", "-f", "out/kept.rs"]);
    dir.commit();
    dir.write("out/new.rs", "fn n() {}\n");
    dir.write("out/more/m.rs", "fn m() {}\n");
    fs::create_dir_all(dir.0.join("out/empty")).unwrap();
    assert_eq!(dir.same_in_one_pass(Scope::whole()), ["out/more/m.rs"]);
}

#[cfg(unix)]
#[test]
fn exp_fresh_004_one_pass_cannot_tell_what_lies_below_a_link_or_a_closed_directory() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::repository();
    dir.write("src/deep/c.rs", "fn c() {}\n");
    dir.commit();
    link("src", &dir.0.join("linked"));
    let worktree = dir.worktree(Scope::whole());
    assert!(tells_in_one_pass(&worktree, "linked"));
    assert!(!tells_in_one_pass(&worktree, "linked/deep"));
    assert!(tells_in_one_pass(&worktree, "src/deep"));

    let src = dir.0.join("src");
    for mode in [0o111, 0o000] {
        fs::set_permissions(&src, fs::Permissions::from_mode(mode)).unwrap();
        let locked = fs::read_dir(&src).is_err();
        let below = locked.then(|| tells_in_one_pass(&worktree, "src/deep"));
        let beside = tells_in_one_pass(&worktree, "docs");
        fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
        match below {
            Some(below) => assert!(!below, "{mode:o}"),
            None => eprintln!("NOT TESTED: this user can list every directory"),
        }
        assert!(beside);
    }
}

/// Enough ignored directories for several threads. Only one of them has a file.
#[test]
fn exp_fresh_005_a_file_in_one_of_many_ignored_directories_is_found() {
    let dir = Dir::repository();
    dir.write(".gitignore", "cache*/\n");
    dir.commit();
    for n in 0..200 {
        fs::create_dir_all(dir.0.join(format!("cache{n}/empty"))).unwrap();
    }
    let worktree = dir.worktree(Scope::whole());
    let state = || worktree.list(None).unwrap().content_state;
    assert_eq!(state(), ExactCommit);
    dir.write("cache137/empty/f", "1");
    assert_ne!(state(), ExactCommit);
}
