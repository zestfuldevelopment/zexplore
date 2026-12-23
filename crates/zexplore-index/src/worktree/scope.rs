//! Which paths a caller may see. Paths are relative to the repository and use `/`.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScopeError {
    /// Not a plain relative path, such as `../a`, `/a` or an empty one.
    Malformed(String),
    /// Outside what was granted. It says nothing about whether the path exists.
    Denied(String),
}

/// The whole repository, or some files and directories in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope(Option<Vec<String>>);

fn is_plain(path: &str) -> bool {
    // On Windows a backslash separates and a colon names a drive or a stream.
    let foreign = |c: char| c == '\n' || c == '\0' || cfg!(windows) && (c == '\\' || c == ':');
    !path.contains(foreign)
        && path
            .split('/')
            .all(|part| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git"))
}

/// Whether `path` is `parent` or lies below it.
pub(crate) fn is_within(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Scope {
    pub fn whole() -> Scope {
        Scope(None)
    }

    /// An empty list is refused, because it could be read as "everything".
    pub fn paths<P: AsRef<str>>(paths: &[P]) -> Result<Scope, ScopeError> {
        if paths.is_empty() {
            return Err(ScopeError::Malformed(String::new()));
        }
        let mut sorted: Vec<&str> = paths.iter().map(AsRef::as_ref).collect();
        if let Some(bad) = sorted.iter().find(|path| !is_plain(path)) {
            return Err(ScopeError::Malformed((*bad).into()));
        }
        // Shortest first, so that a parent is kept and what lies below it is not listed twice.
        sorted.sort_by_key(|path| (path.len(), *path));
        let mut kept: Vec<String> = Vec::new();
        for path in sorted {
            if !kept.iter().any(|parent| is_within(path, parent)) {
                kept.push(path.into());
            }
        }
        kept.sort();
        Ok(Scope(Some(kept)))
    }

    /// A request can narrow what was granted and never widen it.
    pub fn narrow<P: AsRef<str>>(&self, paths: &[P]) -> Result<Scope, ScopeError> {
        let narrowed = Scope::paths(paths)?;
        match paths.iter().find(|path| !self.contains(path.as_ref())) {
            Some(path) => Err(ScopeError::Denied(path.as_ref().into())),
            None => Ok(narrowed),
        }
    }

    pub fn contains(&self, path: &str) -> bool {
        match &self.0 {
            None => true,
            Some(paths) => paths.iter().any(|parent| is_within(path, parent)),
        }
    }

    pub fn is_whole(&self) -> bool {
        self.0.is_none()
    }

    /// Where to start reading. `None` is the root of the repository.
    pub(crate) fn starts(&self) -> Option<&[String]> {
        self.0.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_iso_001_a_request_cannot_widen_the_grant() {
        let grant = Scope::paths(&["src", "docs/a.md"]).unwrap();
        for inside in ["src", "src/a.rs", "src/deep/b.rs", "docs/a.md"] {
            assert!(grant.contains(inside), "{inside}");
            assert!(grant.narrow(&[inside]).is_ok(), "{inside}");
        }
        for outside in ["srcs", "src2/a.rs", "docs", "docs/b.md", "SRC"] {
            assert!(!grant.contains(outside), "{outside}");
            assert_eq!(
                grant.narrow(&["src/a.rs", outside]),
                Err(ScopeError::Denied(outside.into()))
            );
        }
    }

    #[test]
    fn exp_iso_001_paths_that_escape_are_refused() {
        let mut bad = vec!["", "/", "/etc", "..", "a/../b", "./a", "a/", "a//b", "a\nb"];
        bad.extend([".git", "a/.GIT/config"]);
        if cfg!(windows) {
            bad.extend(["a\\..\\..\\b", "C:", "a:stream"]);
        }
        for path in bad {
            let refused = Err(ScopeError::Malformed(path.into()));
            assert_eq!(Scope::paths(&[path]), refused, "{path:?}");
            assert_eq!(Scope::whole().narrow(&[path]), refused, "{path:?}");
        }
        assert!(Scope::paths::<&str>(&[]).is_err());
    }

    #[test]
    fn nested_paths_are_listed_once() {
        let scope = Scope::paths(&["a/b", "a", "a-b", "a/b/c", "a"]).unwrap();
        assert_eq!(scope.starts().unwrap(), ["a", "a-b"]);
    }
}
