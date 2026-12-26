//! What comes from outside the snapshot and may be an object of it all the same (ZEXP-148,
//! EXP-COV-002): a value that a library holds under a name, and what the snapshot itself writes onto
//! something from outside. Nothing here answers external. It only takes such an answer back.

use std::collections::HashSet;

use super::builtins::is_builtin;
use super::lookup::Trail;
use super::modules::Module;
use super::{Item, Key, World};
use crate::facts::{Binding, Import, Language, Qualifier, ScopeId, Site};
use crate::passed_on::{is_global_object, may_be_global_object};

/// What a Python name that nothing binds is read from. The dot tells it from the module as a file
/// imports it: another module in its place in `sys.modules` changes no such name.
const PYTHON_BUILTINS: &str = "builtins.";

/// In [`World::rewritten`]: whatever comes from outside, since the snapshot does not say what it
/// writes onto.
const ANYTHING: &str = "*";

/// How many files of the snapshot may pass a module on to each other.
const MAX_DEPTH: u32 = 8;

/// The modules that come with Python and with Node. What they hold is no object of the snapshot,
/// unless the snapshot puts one there.
const PYTHON_LIBRARY: &str = "__future__ _thread abc aifc antigravity argparse array ast asyncio \
    atexit audioop base64 bdb binascii bisect builtins bz2 cProfile calendar cgi cgitb chunk \
    cmath cmd code codecs codeop collections colorsys compileall concurrent configparser \
    contextlib contextvars copy copyreg crypt csv ctypes curses dataclasses datetime dbm decimal \
    difflib dis doctest email encodings ensurepip enum errno faulthandler fcntl filecmp \
    fileinput fnmatch fractions ftplib functools gc genericpath getopt getpass gettext glob \
    graphlib grp gzip hashlib heapq hmac html http idlelib imaplib imghdr importlib inspect io \
    ipaddress itertools json keyword lib2to3 linecache locale logging lzma mailbox mailcap \
    marshal math mimetypes mmap modulefinder msilib msvcrt multiprocessing netrc nis nntplib nt \
    ntpath nturl2path numbers opcode operator optparse os ossaudiodev pathlib pdb pickle \
    pickletools pipes pkgutil platform plistlib poplib posix posixpath pprint profile pstats pty \
    pwd py_compile pyclbr pydoc pydoc_data pyexpat queue quopri random re readline reprlib \
    resource rlcompleter runpy sched secrets select selectors shelve shlex shutil signal site \
    smtplib sndhdr socket socketserver spwd sqlite3 sre_compile sre_constants sre_parse ssl stat \
    statistics string stringprep struct subprocess sunau symtable sys sysconfig syslog tabnanny \
    tarfile telnetlib tempfile termios textwrap this threading time timeit tkinter token \
    tokenize tomllib trace traceback tracemalloc tty turtle turtledemo types typing unicodedata \
    unittest urllib uu uuid venv warnings wave weakref webbrowser winreg winsound wsgiref xdrlib \
    xml xmlrpc zipapp zipfile zipimport zlib zoneinfo";
const NODE_LIBRARY: &str = "assert async_hooks buffer child_process cluster console constants \
    crypto dgram diagnostics_channel dns domain events fs http http2 https inspector module net os \
    path perf_hooks process punycode querystring readline repl stream string_decoder sys timers \
    tls trace_events tty url util v8 vm wasi worker_threads zlib";

/// The names of the TypeScript language and its hosts through which one has what a project made:
/// an element of its own, or what a module of it exports.
const TYPESCRIPT_HOLDERS: &str = "document exports module require React";

fn listed(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|n| n == name)
}

impl<'a> World<'a> {
    /// Whether the snapshot itself writes a member of this name onto something that is of no class
    /// known by name: a module, a library's object or the global object, as `lib.load = f`,
    /// `setattr(lib, "load", f)` and `patch("lib.load", f)` do. A use of the name is then none of
    /// something outside, whatever it is used on. Only the name is compared, so what is
    /// written onto one library counts for every other.
    pub(super) fn is_put_outside(&self, language: Language, name: &str) -> bool {
        if language == Language::Rust {
            return false;
        }
        self.note(Key::Replaced(name.to_owned()));
        self.assigned_outside.contains(&(language, name))
            || self.patched.contains(&(language, name))
    }

    /// Whether the snapshot puts something else in the place of one of the names in `written`, a
    /// type or what is called to make a value: after `builtins.open = made`, `open(p)` gives
    /// what `made` does.
    pub(super) fn is_of_ours(&self, file: usize, scope: ScopeId, written: &str) -> bool {
        let language = self.files[file].facts.language;
        let in_a_chain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.');
        let chains = written.split(|c| !in_a_chain(c));
        let mut chains = chains.filter(|chain| !chain.is_empty() && *chain != "new");
        chains.any(|chain| {
            let (before, name) = match chain.rsplit_once('.') {
                Some((before, name)) => (Some(before), name),
                None => (None, chain),
            };
            chain
                .split('.')
                .any(|part| self.is_put_outside(language, part))
                || self.is_rewritten(file, scope, before, name)
                // The class itself: `setattr(lib.Box, name, f)`, `Map.prototype[name] = f`.
                || self.is_below_rewritten(file, &self.paths_of(file, scope, chain))
        })
    }

    /// What [`World::rewritten`] holds.
    pub(super) fn rewritten_outside(&self) -> (HashSet<(Language, String)>, HashSet<usize>) {
        let (mut outside, mut files) = (HashSet::new(), HashSet::new());
        for (f, file) in self.files.iter().enumerate() {
            let language = file.facts.language;
            for path in &file.facts.replaced_modules {
                files.extend(self.own_file(f, path));
                outside.insert((language, path.clone()));
            }
            for (scope, chain) in &file.facts.rewritten {
                for path in self.paths_of(f, *scope, chain) {
                    let path = match path.strip_suffix(".prototype") {
                        // Every object has the members of these.
                        Some("globalThis.Object" | "globalThis.Function") => ANYTHING.to_owned(),
                        Some(class) if language == Language::TypeScript => class.to_owned(),
                        _ => path,
                    };
                    match self.own_file(f, &path) {
                        Some(of) => _ = files.insert(of),
                        None => _ = outside.insert((language, path)),
                    }
                }
            }
        }
        (outside, files)
    }

    /// The file of the snapshot that the path of a Python module names.
    fn own_file(&self, from: usize, path: &str) -> Option<usize> {
        if self.files[from].facts.language != Language::Python {
            return None;
        }
        match self.python_module(from, path) {
            Module::Found {
                item: Item::File(file),
                ..
            } => Some(file),
            _ => None,
        }
    }

    /// The paths that `chain` may stand for in the file, by the imports of its first name: that of
    /// a module and what follows. What a TypeScript name of the language gives is below
    /// `globalThis`.
    fn paths_of(&self, file: usize, scope: ScopeId, chain: &str) -> Vec<String> {
        let language = self.files[file].facts.language;
        let (head, rest) = chain.split_once('.').unwrap_or((chain, ""));
        let below = |path: &str, name: &str| match (path.ends_with('.'), name) {
            (_, "") => path.to_string(),
            (true, name) => format!("{path}{name}"),
            (false, name) => format!("{path}.{name}"),
        };
        let imports = self.imports_of(file, scope, head);
        if imports.is_empty() && language == Language::TypeScript {
            // `self` is no builtin name, since it is a common one of a local: `const self = this`.
            let is_global =
                may_be_global_object(head.as_bytes()) && !self.is_bound_in_reach(file, scope, head);
            if !is_global && !self.builtin(file, scope, head) {
                return Vec::new();
            }
            let held = chain.split('.');
            let held = held.skip_while(|part| may_be_global_object(part.as_bytes()));
            return vec![held.fold("globalThis".into(), |path, part| below(&path, part))];
        }
        let paths = imports.into_iter().map(|import| match &import.member {
            // Node's modules offer the whole as `default` too.
            _ if language == Language::TypeScript => {
                let module = &import.module;
                let module = module.strip_prefix("node:").unwrap_or(module);
                let member = import.member.as_ref().map(|m| m.text.as_str());
                let member = member.filter(|name| *name != "default");
                below(&below(module, member.unwrap_or_default()), rest)
            }
            Some(member) => below(&below(&import.module, &member.text), rest),
            // `import a.b` gives the name `a`.
            None if import.module.split('.').next() == Some(head) => chain.to_string(),
            None => below(&import.module, rest),
        });
        paths.collect()
    }

    /// Whether the use of a name that begins outside the snapshot is one of something that may have
    /// any member, or stands in a file that may.
    pub(super) fn is_of_something_rewritten(&self, file: usize, site: &Site) -> bool {
        let before = match &site.qualifier {
            Qualifier::None => None,
            Qualifier::Name(chain) if chain != "super" => Some(chain.as_str()),
            _ => return false,
        };
        self.is_rewritten(file, site.scope, before, &site.name.text)
    }

    /// The same for `name`, read from the chain of names `before` it or used alone.
    fn is_rewritten(&self, file: usize, scope: ScopeId, before: Option<&str>, name: &str) -> bool {
        let (outside, files) = &self.rewritten;
        let language = self.files[file].facts.language;
        if language == Language::Rust {
            return false;
        }
        self.note(Key::Rewritten);
        if outside.is_empty() && files.is_empty() {
            return false;
        }
        if outside.contains(&(language, ANYTHING.to_owned())) {
            return true;
        }
        let paths = match before {
            // `load` of `from lib import load` is a member of `lib`. A module is none of itself.
            None => {
                let imports = self.imports_of(file, scope, name);
                match imports.is_empty() {
                    true if language == Language::Python => match self.builtin(file, scope, name) {
                        true => vec![PYTHON_BUILTINS.to_owned()],
                        false => Vec::new(),
                    },
                    // A global name is a member of the global object, which is none of itself.
                    true if is_global_object(name.as_bytes()) => Vec::new(),
                    true => vec!["globalThis".to_owned()],
                    false => {
                        let taken = imports.iter().filter(|i| i.member.is_some());
                        let modules = taken.map(|import| import.module.as_str());
                        let modules = modules.map(|m| m.strip_prefix("node:").unwrap_or(m));
                        modules.map(str::to_owned).collect()
                    }
                }
            }
            Some(chain) => self.paths_of(file, scope, chain),
        };
        self.is_below_rewritten(file, &paths) || files.contains(&file) && !paths.is_empty()
    }

    /// Whether one of the paths, or what it is below, may have any member.
    fn is_below_rewritten(&self, file: usize, paths: &[String]) -> bool {
        let (outside, files) = &self.rewritten;
        let language = self.files[file].facts.language;
        self.note(Key::Rewritten);
        paths.iter().any(|path| {
            let ends = path.match_indices('.').map(|(at, _)| at);
            let has = |end: usize| outside.contains(&(language, path[..end].to_owned()));
            has(0) && language == Language::Python && path != PYTHON_BUILTINS
                || ends.chain([path.len()]).any(has)
                || self
                    .own_file(file, path)
                    .is_some_and(|own| files.contains(&own))
        })
    }

    /// Whether `chain`, which begins outside the snapshot, may be an object of it all the same: a
    /// library may have been given one, and holds it under a name. A module itself is no object.
    /// What a library of the language holds is one only where the snapshot puts it there.
    pub(super) fn may_hold_ours(&self, file: usize, scope: ScopeId, chain: &str) -> bool {
        let language = self.files[file].facts.language;
        let is_put = |part: &str| self.is_put_outside(language, part);
        let mut parts = chain.split('.');
        let head = parts.next().unwrap_or_default();
        if language == Language::Rust {
            return false;
        }
        let imports = self.imports_of(file, scope, head);
        if imports.is_empty() {
            if !self.builtin(file, scope, head) {
                // From a `*`, whose module is not looked for again.
                return true;
            }
            let is_global =
                |part: &&str| language == Language::TypeScript && is_global_object(part.as_bytes());
            let mut held = chain.split('.').skip_while(is_global);
            let Some(first) = held.next() else {
                return false;
            };
            let more: Vec<&str> = held.collect();
            return !is_builtin(language, first)
                || listed(TYPESCRIPT_HOLDERS, first) && !more.is_empty()
                || is_put(first)
                || more.into_iter().any(is_put);
        }
        let held: Vec<&str> = parts.collect();
        self.bring_ours(file, &imports, &held, 0)
    }

    /// The same for what these imports of one name bring into the file, and the names `held` that
    /// are read from it. Files of the snapshot can pass on a module, and it stays one.
    fn bring_ours(&self, file: usize, imports: &[&Import], held: &[&str], depth: u32) -> bool {
        let language = self.files[file].facts.language;
        let is_put = |part: &str| self.is_put_outside(language, part);
        imports.iter().any(|import| {
            let mut trail = Trail::unreported();
            let module = match language {
                Language::Python => self.python_module(file, &import.module),
                _ => self.typescript_module(file, &import.module, &mut trail),
            };
            let member = import.member.as_ref().map(|member| member.text.as_str());
            if let Module::Found { item, .. } = module {
                let names: Vec<&str> = member.into_iter().chain(held.iter().copied()).collect();
                let ([name, rest @ ..], Item::File(from)) = (&names[..], item) else {
                    return true;
                };
                let passed = self.passed_on_as(from, name);
                return !trail.alternatives.is_empty()
                    || depth == MAX_DEPTH
                    || passed.is_empty()
                    || is_put(name)
                    || self.bring_ours(from, &passed, rest, depth + 1);
            }
            let own = self.is_of_the_language(file, &import.module);
            match member {
                Some(member) => !own || is_put(member) || held.iter().any(|p| is_put(p)),
                None if own => held.iter().any(|p| is_put(p)),
                // A dot in the name of a package, as in "socket.io", names no module below it.
                None if language == Language::TypeScript => !held.is_empty(),
                None => !imports.iter().any(|import| is_module_of(import, held)),
            }
        })
    }

    /// The imports of the file that give others `name`.
    fn passed_on_as(&self, file: usize, name: &str) -> Vec<&'a Import> {
        let facts = self.files[file].facts;
        let exports = facts
            .exports
            .iter()
            .filter(|export| export.exported.text == name);
        let mut locals: Vec<&str> = exports.map(|export| export.local.text.as_str()).collect();
        locals.push(name);
        let gives = |import: &&Import| {
            let local = import.local_name.as_ref();
            import.scope == 0 && local.is_some_and(|local| locals.contains(&local.text.as_str()))
        };
        facts.imports.iter().filter(gives).collect()
    }

    /// The imports that give `name` its meaning in `scope`, in the innermost scope that has any.
    fn imports_of(&self, file: usize, scope: ScopeId, name: &str) -> Vec<&'a Import> {
        let facts = self.files[file].facts;
        let mut at = Some(scope);
        while let Some(s) = at {
            let bound = facts.scopes[s].names.get(name).into_iter().flatten();
            let imports: Vec<&Import> = bound
                .filter_map(|b| match b {
                    Binding::Import(i) => Some(&facts.imports[*i]),
                    _ => None,
                })
                .collect();
            if !imports.is_empty() && !self.members_only(file, s, scope, name) {
                return imports;
            }
            at = facts.scopes[s].parent;
        }
        Vec::new()
    }

    /// Whether the file binds `name` where `scope` can see it, as a local too.
    fn is_bound_in_reach(&self, file: usize, scope: ScopeId, name: &str) -> bool {
        let scopes = &self.files[file].facts.scopes;
        let mut around = std::iter::successors(Some(scope), |s| scopes[*s].parent);
        around.any(|s| scopes[s].names.get(name).is_some_and(|b| !b.is_empty()))
    }

    /// Whether `module` comes with Python or Node, and no file of the snapshot has its name.
    fn is_of_the_language(&self, file: usize, module: &str) -> bool {
        match self.files[file].facts.language {
            Language::Python => {
                let top = module.split('.').next().unwrap_or_default();
                listed(PYTHON_LIBRARY, top)
                    && matches!(self.python_module(file, module), Module::External)
            }
            Language::TypeScript => {
                let name = module.strip_prefix("node:");
                let top = name.unwrap_or(module).split('/').next().unwrap_or_default();
                (name.is_some() || listed(NODE_LIBRARY, top))
                    && matches!(
                        self.typescript_module(file, module, &mut Trail::unreported()),
                        Module::External
                    )
            }
            Language::Rust => false,
        }
    }
}

/// Whether the names `held` below what the Python import binds are a module that it names, as `a`
/// and `a.b` are after `import a.b`.
fn is_module_of(import: &Import, held: &[&str]) -> bool {
    let mut path = import.module.split('.');
    let head = path.next();
    let binds_the_head = import.local_name.as_ref().map(|local| local.text.as_str()) == head;
    import.member.is_none()
        && (held.is_empty() || binds_the_head && held.iter().all(|part| path.next() == Some(part)))
}
