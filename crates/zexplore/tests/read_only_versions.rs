//! EXP-RES-008 without write access, the whole clause (ZEXP-68): indexes of a newer, an older, a
//! missing and an unrecognised version, through the store and through a question. Each is reported
//! as unusable with the version found, an answer from it is never a verified empty one, and no byte
//! changes.
//!
//! Only public names are used, so that the same file also builds on the frozen ZE-M1 engine.
mod support;

#[path = "../../zexplore-index/src/store/no_write.rs"]
mod no_write;

use no_write::NoWrite;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use support::*;
use zexplore::result::{Empty, Gap, Status};
use zexplore_index::snapshot::Sha256;
use zexplore_index::store::{FORMAT, OpenError, Reader, Writer};
use zexplore_index::worktree::Scope;

/// Where an SQLite file keeps its `user_version`, which holds the format, and its `application_id`.
const VERSION_AT: usize = 60;
const APPLICATION_AT: usize = 68;

/// What can stand at the name of this caller's index, and the version that is to be reported for it.
struct Other {
    name: &'static str,
    bytes: Vec<u8>,
    found: Option<u32>,
}

/// An index that the updater built, and where it stands.
struct Built {
    project: Project,
    dir: PathBuf,
    index: PathBuf,
    configuration: Sha256,
}

fn built(name: &str) -> Built {
    let files = [
        ("config.py", "def parse_config(text):\n    return text\n"),
        ("legacy.py", "def parse_config(text):\n    return None\n"),
        (
            "main.py",
            "from config import parse_config\n\n\nparse_config(\"\")\n",
        ),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()));
    let project = Project::new(name, &files.into_iter().collect());
    project.update(&Scope::whole());
    // Where `Project` puts the index for a grant of the whole repository.
    let dir = project.root().with_file_name("index-of-all");
    let mut indexes = files_of(&dir).into_keys().filter(|f| f.ends_with(".db"));
    let file = indexes.next().expect("an index was built");
    assert_eq!(indexes.next(), None);
    let digest = file.strip_prefix(&format!("index-v{FORMAT}-")).unwrap();
    let configuration = Sha256::try_from(digest.strip_suffix(".db").unwrap().to_owned()).unwrap();
    Built {
        project,
        index: dir.join(file),
        dir,
        configuration,
    }
}

/// The newer, the older, the missing and the unrecognised version, made from a real index.
fn others(index: &Path) -> Vec<Other> {
    let ours = fs::read(index).unwrap();
    // Without these the changes below would change nothing that is looked at.
    assert_eq!(ours[VERSION_AT..VERSION_AT + 4], FORMAT.to_be_bytes());
    assert_eq!(&ours[APPLICATION_AT..APPLICATION_AT + 4], b"zxpl");
    let with = |at: usize, number: u32| {
        let mut bytes = ours.clone();
        bytes[at..at + 4].copy_from_slice(&number.to_be_bytes());
        bytes
    };
    let other = |name, bytes, found| Other { name, bytes, found };
    vec![
        other("newer", with(VERSION_AT, FORMAT + 1), Some(FORMAT + 1)),
        other("older", with(VERSION_AT, FORMAT - 1), Some(FORMAT - 1)),
        other("missing", with(VERSION_AT, 0), None),
        other("no database", b"not a database".to_vec(), None),
        other("another application's", with(APPLICATION_AT, 0), None),
    ]
}

/// An index file with the two files that SQLite keeps beside a database that is in use.
fn put(index: &Path, bytes: &[u8]) {
    fs::write(index, bytes).unwrap();
    for suffix in ["-wal", "-shm"] {
        let mut companion = index.as_os_str().to_owned();
        companion.push(suffix);
        fs::write(companion, "a companion").unwrap();
    }
}

fn files_of(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let files = fs::read_dir(dir).unwrap().map(|entry| {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        (name, fs::read(entry.path()).unwrap())
    });
    files.collect()
}

/// What the store says when it is asked to read, and when it is asked to build.
fn store(built: &Built) -> [Result<(), OpenError>; 2] {
    [
        Reader::open(&built.dir, &built.configuration).map(drop),
        Writer::open(&built.dir, &built.configuration).map(drop),
    ]
}

/// Asks all three questions, requires each answer to be an empty one that says it is not verified,
/// and returns the reasons.
fn questions(project: &Project, case: &str) -> Vec<Vec<Gap>> {
    let requests: [Value; 3] = [
        definitions("parse_config"),
        references("parse_config"),
        search("parse_config"),
    ];
    let ask = |request: &Value| {
        let result = project.ask(request);
        assert_eq!(result.status, Status::Partial, "{case}: {request}");
        assert_eq!(result.snapshot, None, "{case}: {request}");
        assert!(citations(&result).is_empty(), "{case}: {request}");
        let completeness = result.completeness.unwrap();
        assert_eq!(
            completeness.empty,
            Some(Empty::Unknown),
            "{case}: {request}"
        );
        completeness.reasons
    };
    requests.iter().map(ask).collect()
}

/// The control: what follows is due to the version, not to the missing write access.
#[test]
fn exp_res_008_without_write_access_an_index_of_this_version_still_answers() {
    let built = built("own");
    let Some(_read_only) = NoWrite::of(&built.dir, true) else {
        return;
    };
    assert!(Reader::open(&built.dir, &built.configuration).is_ok());
    let result = built.project.ask(&definitions("parse_config"));
    assert!(result.snapshot.is_some());
    assert_eq!(citations(&result).len(), 2);
}

#[test]
fn exp_res_008_without_write_access_each_version_is_reported() {
    let built = built("each");
    for Other { name, bytes, found } in others(&built.index) {
        put(&built.index, &bytes);
        let Some(read_only) = NoWrite::of(&built.dir, true) else {
            return;
        };
        let before = files_of(&built.dir);
        for said in store(&built) {
            let right = matches!(said, Err(OpenError::Unusable { version }) if version == found);
            assert!(right, "{name}: {said:?}");
        }
        for reasons in questions(&built.project, name) {
            assert_eq!(reasons, [Gap::UnusableIndex { version: found }], "{name}");
        }
        assert_eq!(files_of(&built.dir), before, "{name}");
        drop(read_only);
    }
}

/// The four in one directory, as the method puts them: the caller's own name holds one, the next
/// names that it would try hold the others, and the newer and the older also stand under the names
/// that they give their own indexes. One version is reported, one of those that are there.
#[test]
fn exp_res_008_without_write_access_four_versions_in_one_directory_are_reported() {
    let built = built("four");
    let digest = built.configuration.as_str();
    let four = &others(&built.index)[..4];
    for (n, other) in four.iter().enumerate() {
        let more = match n {
            0 => String::new(),
            n => format!("-{}", n + 1),
        };
        put(
            &built.dir.join(format!("index-v{FORMAT}-{digest}{more}.db")),
            &other.bytes,
        );
        if let Some(version) = other.found {
            put(
                &built.dir.join(format!("index-v{version}-{digest}.db")),
                &other.bytes,
            );
        }
    }
    let Some(_read_only) = NoWrite::of(&built.dir, true) else {
        return;
    };
    let before = files_of(&built.dir);
    // Six indexes with two companions each, and the lock file of the index that was built.
    assert_eq!(before.len(), 6 * 3 + 1, "{:?}", before.keys());
    let there = [Some(FORMAT + 1), Some(FORMAT - 1)];
    for said in store(&built) {
        let right =
            matches!(said, Err(OpenError::Unusable { version }) if there.contains(&version));
        assert!(right, "{said:?}");
    }
    for reasons in questions(&built.project, "four") {
        let [Gap::UnusableIndex { version }] = reasons[..] else {
            panic!("{reasons:?}");
        };
        assert!(there.contains(&version), "{version:?}");
    }
    assert_eq!(files_of(&built.dir), before);
}
