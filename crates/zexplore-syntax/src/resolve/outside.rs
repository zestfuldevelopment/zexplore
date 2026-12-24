//! When a receiver is certainly none of the snapshot's objects (EXP-COV-002). Only then is a use
//! of a member through it no use of any symbol. A type from outside says what a value offers, not
//! that no class of the snapshot offers it.

use std::collections::{HashMap, HashSet};

use super::builtins::is_builtin;
use super::lookup::Want;
use super::modules::Module;
use super::{Found, Item, Key, Trail, World};
use crate::facts::{
    Binding, FileFacts, Import, Language, Position, Qualifier, ScopeId, Site, SymbolKind,
};
use crate::passed_on::is_global_object;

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

/// What is below a class whose base is not read: any type of the language, for all we know.
const ANY_KIND: &str = "*";

/// The types that Python gives itself, and what `typing` calls them.
const PYTHON_CONCRETE: &str = "str bytes bytearray int float complex bool list dict set frozenset \
    tuple memoryview range slice List Dict Set FrozenSet Tuple DefaultDict Deque";

/// The builtins of Python whose call gives a value of a type of the language, whatever it is
/// given. Its exceptions do too.
const PYTHON_MAKES: &str = "str bytes bytearray int float complex bool list dict set frozenset \
    tuple memoryview range slice object enumerate zip map filter sorted len repr hex oct bin chr \
    ascii ord hash id input open print isinstance issubclass callable hasattr all any";

const TYPESCRIPT_CONCRETE: &str = "Array ReadonlyArray Map ReadonlyMap Set ReadonlySet WeakMap \
    WeakSet WeakRef Promise Date RegExp String Number Boolean BigInt Symbol ArrayBuffer Error \
    EvalError RangeError ReferenceError SyntaxError TypeError URIError \
    SharedArrayBuffer DataView Float32Array Float64Array Int16Array Int32Array Int8Array \
    Uint16Array Uint32Array Uint8Array Uint8ClampedArray";

/// Holders of the standard library whose values also have the methods of what they hold, so a use
/// on one stays open. This list only ever makes an answer more careful: what is held is not read,
/// and no link is made from it.
const RUST_OPEN_HOLDERS: [&str; 11] = [
    "Box",
    "Rc",
    "Arc",
    "Ref",
    "RefMut",
    "MutexGuard",
    "RwLockReadGuard",
    "RwLockWriteGuard",
    "Cow",
    "Pin",
    "ManuallyDrop",
];

fn listed(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|n| n == name)
}

/// The builtin that a base of this name is, or derives from.
fn builtin_below(language: Language, base: &str) -> Option<&str> {
    let base = match (language, base) {
        (Language::Python, "List") => "list",
        (Language::Python, "Set") => "set",
        (Language::Python, "FrozenSet") => "frozenset",
        (Language::Python, "Tuple" | "NamedTuple") => "tuple",
        (
            Language::Python,
            "Dict" | "OrderedDict" | "defaultdict" | "DefaultDict" | "Counter" | "TypedDict",
        ) => "dict",
        (Language::Python, "StrEnum") => "str",
        (Language::Python, "IntEnum" | "IntFlag") => "int",
        // What derives from one of these is an `Error`.
        (
            Language::TypeScript,
            "EvalError" | "RangeError" | "ReferenceError" | "SyntaxError" | "TypeError"
            | "URIError",
        ) => "Error",
        _ => base,
    };
    let concrete = match language {
        Language::Python => PYTHON_CONCRETE,
        _ => TYPESCRIPT_CONCRETE,
    };
    listed(concrete, base).then_some(base)
}

/// The other types of the language whose values can be given where `name` is written.
fn fits_too(language: Language, name: &str) -> &'static [&'static str] {
    match (language, name) {
        (Language::TypeScript, "ReadonlyMap") => &["Map"],
        (Language::TypeScript, "ReadonlySet") => &["Set"],
        (Language::TypeScript, "ReadonlyArray") => &["Array"],
        // Type checkers take an `int` for a `float`, and so on.
        (Language::Python, "float") => &["int"],
        (Language::Python, "complex") => &["int", "float"],
        (Language::Python, "bytes") => &["bytearray"],
        _ => &[],
    }
}

/// `written` cut at each `separator` that stands in no brackets.
fn outside_brackets(written: &str, separator: char) -> Vec<&str> {
    let (mut depth, mut from, mut parts) = (0i32, 0, Vec::new());
    for (at, c) in written.char_indices() {
        match c {
            '[' | '(' | '<' => depth += 1,
            ']' | ')' | '>' => depth -= 1,
            c if c == separator && depth == 0 => {
                parts.push(written[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(written[from..].trim());
    parts.retain(|part| !part.is_empty());
    parts
}

/// With one of these, written by itself, a Python file can give any of its names another meaning.
const PYTHON_BINDERS: [&str; 6] = [
    "__builtins__",
    "builtins",
    "exec",
    "globals",
    "locals",
    "vars",
];

/// These do so only on a module, and these names give one.
const PYTHON_WRITES_MEMBERS: [&str; 2] = ["__dict__", "setattr"];
const PYTHON_GIVES_MODULES: [&str; 4] = ["__import__", "getmodule", "import_module", "modules"];

/// Whether the source of the Python file does not show all that binds its names.
pub(super) fn binds_unseen(facts: &FileFacts) -> bool {
    // `cursor.exec()` is a member of its own.
    let is_binder = |site: &Site| {
        site.qualifier == Qualifier::None && PYTHON_BINDERS.contains(&site.name.text.as_str())
    };
    let is_named = |names: &[&str]| {
        let mut sites = facts.sites.iter().map(|site| &site.name);
        let mut imported = facts.imports.iter().filter_map(|i| i.member.as_ref());
        sites.any(|name| names.contains(&name.text.as_str()))
            || imported.any(|name| names.contains(&name.text.as_str()))
    };
    facts.sites.iter().any(is_binder)
        || facts
            .imports
            .iter()
            .any(|import| import.module == "builtins")
        || is_named(&PYTHON_WRITES_MEMBERS) && is_named(&PYTHON_GIVES_MODULES)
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

    /// What [`World::rewritten`] holds.
    pub(super) fn rewritten_outside(&self) -> (HashSet<(Language, String)>, HashSet<usize>) {
        let (mut outside, mut files) = (HashSet::new(), HashSet::new());
        for (f, file) in self.files.iter().enumerate() {
            let language = file.facts.language;
            let replaced = file.facts.replaced_modules.iter().cloned();
            outside.extend(replaced.map(|path| (language, path)));
            for (scope, chain) in &file.facts.rewritten {
                for path in self.paths_of(f, *scope, chain) {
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
            if !self.builtin(file, scope, head) {
                return Vec::new();
            }
            let held = chain.split('.');
            let held = held.skip_while(|part| is_global_object(part.as_bytes()));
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
        let (outside, files) = &self.rewritten;
        let language = self.files[file].facts.language;
        if language == Language::Rust {
            return false;
        }
        self.note(Key::Rewritten);
        if outside.is_empty() && files.is_empty() {
            return false;
        }
        let name = &site.name.text;
        let paths = match &site.qualifier {
            // `load` of `from lib import load` is a member of `lib`. A module is none of itself.
            Qualifier::None => {
                let imports = self.imports_of(file, site.scope, name);
                match imports.is_empty() {
                    true if language == Language::Python => Vec::new(),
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
            Qualifier::Name(chain) if chain != "super" => self.paths_of(file, site.scope, chain),
            _ => return false,
        };
        let is_there = |path: &String| {
            let ends = path.match_indices('.').map(|(at, _)| at);
            let has = |end: usize| outside.contains(&(language, path[..end].to_owned()));
            has(0) && language == Language::Python
                || ends.chain([path.len()]).any(has)
                || self
                    .own_file(file, path)
                    .is_some_and(|own| files.contains(&own))
        };
        paths.iter().any(is_there) || files.contains(&file) && !paths.is_empty()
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
            let module = match language {
                Language::Python => self.python_module(file, &import.module),
                _ => self.typescript_module(file, &import.module),
            };
            let member = import.member.as_ref().map(|member| member.text.as_str());
            if let Module::Found { item, .. } = module {
                let names: Vec<&str> = member.into_iter().chain(held.iter().copied()).collect();
                let ([name, rest @ ..], Item::File(from)) = (&names[..], item) else {
                    return true;
                };
                let passed = self.passed_on_as(from, name);
                return depth == MAX_DEPTH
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
                    && matches!(self.typescript_module(file, module), Module::External)
            }
            Language::Rust => false,
        }
    }

    /// Whether the Python `file` may have a `name` of its own at run time though its source
    /// declares none: by what it, or a module that it takes `*` from, does, or because
    /// something assigns a member of this name, as `builtins.str = A` does.
    pub(super) fn may_be_rebound(&self, file: usize, name: &str) -> bool {
        if self.files[file].facts.language != Language::Python {
            return false;
        }
        if self.is_put_outside(Language::Python, name) {
            return true;
        }
        let mut reached = vec![file];
        let mut next = 0;
        while let Some(&f) = reached.get(next) {
            next += 1;
            if self.binding_unseen.contains(&f) {
                return true;
            }
            for &i in self.globs.get(&(f, 0)).into_iter().flatten() {
                let module = &self.files[f].facts.imports[i].module;
                if let Module::Found {
                    item: Item::File(of),
                    ..
                } = self.python_module(f, module)
                    && !reached.contains(&of)
                {
                    reached.push(of);
                }
            }
        }
        false
    }

    /// What a receiver of the written type is. `Found::External` only where no object of the
    /// snapshot that has `member` can be one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn receiver_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
    ) -> Found {
        let language = self.files[file].facts.language;
        let found = match language {
            Language::TypeScript => {
                match self.lexical(file, scope, written, at, Want::Type, trail) {
                    Found::External => Found::Missing,
                    Found::Missing => {
                        let is_concrete = listed(TYPESCRIPT_CONCRETE, written)
                            && self.builtin(file, scope, written);
                        self.proven(is_concrete, Language::TypeScript, written, member)
                    }
                    found => found,
                }
            }
            Language::Python => self.python_type(file, scope, written, member, at, trail, 0),
            Language::Rust => self.rust_type(file, scope, written, member, at, trail),
        };
        if found != Found::External {
            return found;
        }
        // What is above only takes `external` away. A type as a whole, without the generic
        // arguments that the Rust extractor keeps here, has to name something outside by itself
        // too: `str | None`, `'str'` and `list[int]` do not.
        let whole = match language {
            Language::Rust if !written.contains("::<") => {
                written.split_once('<').map_or(written, |(name, _)| name)
            }
            _ => written,
        };
        match self.named_type(file, scope, whole, at, trail) {
            Found::External => Found::External,
            Found::Missing if self.builtin(file, scope, whole) => Found::External,
            _ => Found::Missing,
        }
    }

    /// Whether what a call or `new` of `written` gives, which the snapshot does not declare, can
    /// be no object of the snapshot that has `member`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn makes_outside(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
    ) -> bool {
        let language = self.files[file].facts.language;
        match language {
            // `new` makes what it names. A `Proxy` has the members of what it stands before.
            Language::TypeScript => {
                let mut names = written.split('.');
                written != "Proxy" && !names.any(|name| self.is_put_outside(language, name))
            }
            Language::Python => {
                let exception = written.starts_with(char::is_uppercase)
                    && !matches!(written, "True" | "False" | "None" | "NotImplemented");
                (listed(PYTHON_MAKES, written) || exception)
                    && self.builtin(file, scope, written)
                    && !self.may_be_rebound(file, written)
            }
            Language::Rust => {
                self.rust_type(file, scope, written, member, at, trail) == Found::External
            }
        }
    }

    /// `Found::External` for a type of the language that no class of the snapshot with `member`
    /// is below.
    fn proven(&self, is_concrete: bool, language: Language, name: &str, member: &str) -> Found {
        if !is_concrete {
            return Found::Missing;
        }
        self.note(Key::AnywhereBelow(member.to_owned()));
        let kinds = self
            .below_builtins
            .get(&(language == Language::Python, member));
        let base = builtin_below(language, name);
        let is_below = |kinds: &HashSet<&str>| {
            let mut fits = base.iter().chain(fits_too(language, name));
            kinds.contains(ANY_KIND) || fits.any(|kind| kinds.contains(kind))
        };
        match kinds.is_some_and(is_below) {
            true => Found::Missing,
            false => Found::External,
        }
    }

    /// `Any`, `object` or a type from outside may hold an object of the snapshot, as `Optional`
    /// does, wrap one or be a base of one.
    #[allow(clippy::too_many_arguments)]
    fn python_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
        depth: u32,
    ) -> Found {
        if depth > MAX_DEPTH {
            return Found::Missing;
        }
        let written = written.trim().trim_matches(['"', '\'']);
        let mut either = outside_brackets(written, '|');
        either.retain(|part| *part != "None");
        let written = match either[..] {
            [] => return Found::External,
            [one] => one,
            _ => {
                // None of them may be an object of the snapshot.
                let outside = either.iter().all(|one| {
                    let found = self.python_type(file, scope, one, member, at, trail, depth + 1);
                    found == Found::External
                });
                return match outside {
                    true => Found::External,
                    false => Found::Missing,
                };
            }
        };
        let base = written
            .split_once('[')
            .map_or(written, |(base, _)| base.trim());
        let found = self.named_type(file, scope, base, at, trail);
        if !matches!(found, Found::External | Found::Missing) {
            return found;
        }
        let last = base.rsplit('.').next().unwrap_or_default();
        // `typing.List` is imported, and `list` is not.
        let is_concrete = listed(PYTHON_CONCRETE, last)
            && (found == Found::External || self.builtin(file, scope, base))
            && !self.may_be_rebound(file, last);
        self.proven(is_concrete, Language::Python, last, member)
    }

    /// A trait of the snapshot may give any type from outside a method, and a type from outside
    /// that is given one of the snapshot's types may have its methods, as through `Deref`.
    fn rust_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
    ) -> Found {
        let found = self.named_type(file, scope, written, at, trail);
        if !matches!(found, Found::External | Found::Missing) {
            return found;
        }
        let (path, arguments) = written.split_once('<').unwrap_or((written, ""));
        let name = path.trim_end_matches(':');
        let last = name.rsplit("::").next().unwrap_or_default().trim();
        if RUST_OPEN_HOLDERS.contains(&last) {
            return Found::Missing;
        }
        let in_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | ':' | '\'');
        let mut given = arguments.split(|c| !in_name(c)).filter(|name| {
            let is_word = matches!(*name, "" | "dyn" | "mut" | "const" | "impl" | "for" | "as");
            !is_word && !name.starts_with('\'')
        });
        if given.any(|name| {
            matches!(
                self.named_type(file, scope, name.trim_matches(':'), at, trail),
                Found::Items(_)
            )
        }) {
            return Found::Missing;
        }
        // A path that cannot be followed may lead to a type of the snapshot, whatever it ends in.
        // `Vec::<u8>` is a path too: a macro or glob of the file may bring in a `Vec` of its own.
        let is_prelude = !path.contains("::") && self.builtin(file, scope, last);
        let is_outside = found == Found::External || is_prelude;
        self.note(Key::Declared(member.to_owned()));
        match is_outside && !self.trait_methods.contains(member) {
            true => Found::External,
            false => Found::Missing,
        }
    }

    /// The members of the classes below each type of the language, by name and by whether the
    /// classes are Python ones.
    pub(super) fn classes_below_builtins(&self) -> HashMap<(bool, &'a str), HashSet<&'a str>> {
        let mut all: HashMap<(bool, &'a str), HashSet<&'a str>> = HashMap::new();
        for (f, file) in self.files.iter().enumerate() {
            let language = file.facts.language;
            if language == Language::Rust {
                continue;
            }
            for (d, definition) in file.facts.definitions.iter().enumerate() {
                // `interface String { .. }` adds to the type of the language itself.
                if definition.kind == SymbolKind::Interface
                    && language == Language::TypeScript
                    && let Some(kind) = builtin_below(language, &definition.name.text)
                    && let Some(body) = definition.body
                {
                    for name in file.facts.scopes[body].names.keys() {
                        all.entry((false, name.as_str())).or_default().insert(kind);
                    }
                }
                if definition.kind != SymbolKind::Class {
                    continue;
                }
                // The class and what is above it, and the types of the language above those.
                let mut chain = vec![Item::Def(f, d)];
                let mut kinds = HashSet::new();
                let mut next = 0;
                while let Some(&Item::Def(f, d)) = chain.get(next) {
                    next += 1;
                    for body in self.bodies(f, d) {
                        // TypeScript has one base, and its extractor also records the type
                        // arguments of a base that it names as one that it cannot read.
                        let scope = &self.files[f].facts.scopes[body];
                        let is_read = language == Language::TypeScript && !scope.bases.is_empty();
                        if !scope.unknown_bases.is_empty() && !is_read {
                            kinds.insert(ANY_KIND);
                        }
                        for &site in self.bases.get(&(f, body)).into_iter().flatten() {
                            let declared = |b: &Item| {
                                self.is_class(*b) || self.kind_of(*b) == Some(SymbolKind::Interface)
                            };
                            let base = self.base(f, site, &mut Trail::new());
                            match base.one().filter(declared) {
                                Some(base) if !chain.contains(&base) => chain.push(base),
                                Some(_) => {}
                                None => kinds.extend(self.kind_of_base(f, site)),
                            }
                        }
                    }
                }
                if kinds.is_empty() {
                    continue;
                }
                for &item in &chain {
                    let Item::Def(f, d) = item else { continue };
                    for body in self.bodies(f, d) {
                        let names = self.files[f].facts.scopes[body].names.keys();
                        for name in names {
                            let key = (language == Language::Python, name.as_str());
                            all.entry(key).or_default().extend(kinds.iter().copied());
                        }
                    }
                }
            }
        }
        all
    }

    /// The type of the language that a base which the snapshot does not declare is, or
    /// [`ANY_KIND`] where the source does not show what it derives from.
    fn kind_of_base(&self, file: usize, site: usize) -> Option<&'a str> {
        let facts = self.files[file].facts;
        let site = &facts.sites[site];
        let written = site.name.text.as_str();
        if let Some(kind) = builtin_below(facts.language, written) {
            return Some(kind);
        }
        // Seen from outside the class. `Exception` or `HTMLElement` is none of the others.
        let outside = facts.scopes[site.scope].parent.unwrap_or(site.scope);
        let is_other = matches!(written, "ABC" | "Generic" | "Protocol" | "Enum")
            || self.builtin(file, outside, written);
        (!is_other).then_some(ANY_KIND)
    }

    /// The names of the methods that traits declare.
    pub(super) fn methods_of_traits(&self) -> HashSet<&'a str> {
        let mut names = HashSet::new();
        for file in &self.files {
            if file.facts.language != Language::Rust {
                continue;
            }
            for definition in &file.facts.definitions {
                let scope = &file.facts.scopes[definition.scope];
                let in_trait = scope
                    .definition
                    .is_some_and(|d| file.facts.definitions[d].kind == SymbolKind::Interface);
                if in_trait {
                    names.insert(definition.name.text.as_str());
                }
            }
        }
        names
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
