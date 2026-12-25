//! What a change check found goes through the store to another process, or here to another check.
use std::collections::BTreeSet;
use std::fs;
use std::time::Duration;
use zexplore_index::snapshot::{Sha256, Snapshot, WORKTREE_RULE};
use zexplore_index::store::{Content, OpenError, Reader, StoredFile, Writer};
use zexplore_index::worktree::{Entry, Known, Scope, Worktree};

#[path = "../src/scratch.rs"]
mod scratch;

#[test]
fn exp_fresh_004_a_check_goes_on_from_what_the_store_kept() {
    let dir = scratch::dir().join(format!("zx-kept-{}", std::process::id()));
    let (files, index) = (dir.join("files"), dir.join("index"));
    fs::create_dir_all(&files).unwrap();
    fs::create_dir(&index).unwrap();
    for name in ["config.py", "legacy.py"] {
        fs::write(
            files.join(name),
            "def parse_config(text):\n    return text\n",
        )
        .unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("config.py", files.join("link.py")).unwrap();
    // A file that was written just now is always read again.
    std::thread::sleep(Duration::from_millis(2200));

    let worktree = Worktree {
        root: files.clone(),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    };
    let mut known = Known::default();
    let first = worktree.check(None, &mut known).unwrap();
    let configuration = Sha256::try_from("c".repeat(64)).unwrap();
    let snapshot = Snapshot {
        rule: WORKTREE_RULE.into(),
        digest: first.digest.clone(),
        configuration_digest: configuration.clone(),
        uncommitted_changes: first.uncommitted_changes,
        content_state: first.content_state,
        base: None,
    };
    // Entries that this directory cannot have on every system.
    let commit = Some("a".repeat(40));
    let others = [
        ("sub", Entry::Submodule { commit }),
        ("sub-empty", Entry::Submodule { commit: None }),
        ("unread.py", Entry::Unread),
    ];
    let none = BTreeSet::new();
    let data = Content::Data {
        names: &none,
        decoded: true,
    };
    let mut writer = Writer::open(&index, &configuration).unwrap();
    writer
        .publish(&snapshot, known.context().as_deref(), |update| {
            for (path, entry, check_record) in known.records() {
                let (path, entry) = (path.into(), entry.clone());
                let file = StoredFile {
                    path,
                    entry,
                    check_record,
                };
                update.put_file(&file, data)?;
            }
            for (path, entry) in &others {
                let (path, entry) = (path.to_string(), entry.clone());
                let check_record = String::new();
                let file = StoredFile {
                    path,
                    entry,
                    check_record,
                };
                update.put_file(&file, Content::Unread)?;
            }
            Ok::<_, OpenError>(())
        })
        .unwrap();

    let mut reader = Reader::open(&index, &configuration).unwrap();
    let view = reader.view().unwrap();
    let mut kept = view.files().unwrap();
    let last = kept.split_off(first.entries.len());
    assert!(
        last.iter()
            .map(|f| (f.path.as_str(), &f.entry))
            .eq(others.iter().map(|o| (o.0, &o.1)))
    );
    assert!(kept.iter().map(|f| (&f.path, &f.entry)).eq(&first.entries));
    assert_eq!(view.check_context().unwrap(), known.context());

    let restored = || {
        let records = kept.iter().map(|f| {
            let f = f.clone();
            (f.path, f.entry, f.check_record)
        });
        let context = view.check_context().unwrap().unwrap_or_default();
        Known::restore(Scope::whole(), &context, records)
    };
    let mut again = restored();
    assert_eq!(worktree.check(None, &mut again).unwrap(), first);
    worktree.check(None, &mut known).unwrap();
    // None where files are reused, and otherwise as many as in the process that did not end.
    assert_eq!(again.files_read, known.files_read);

    fs::write(
        files.join("legacy.py"),
        "def parse_config(line):\n    return line\n",
    )
    .unwrap();
    let edited = worktree.check(None, &mut restored()).unwrap();
    assert_ne!(edited.entries["legacy.py"], first.entries["legacy.py"]);
    assert_eq!(edited.entries["config.py"], first.entries["config.py"]);
    drop(view);
    drop((reader, writer));
    fs::remove_dir_all(&dir).unwrap();
}
