//! What a Python name means that more than one statement binds: the bindings that can hold when
//! the use runs (EXP-ACC-001, `docs/design/graph-semantics.md`).

use super::lookup::{Found, Trail, Want};
use super::modules::Module;
use super::{Item, Key, World, builtins};
use crate::facts::{Bound, Language, Means, Position, Rebound, ScopeId, ScopeKind, Span};

/// When a use runs, against the statements of the file or class body that binds the name.
#[derive(Clone, Copy)]
pub(super) enum When {
    /// With them, at this position.
    At(Position),
    /// In a function that stands here: when it is made, or at any time after.
    In(Position),
    /// After all of them, from another file or through an object.
    After,
}

/// What the bindings that were gone through bring in.
#[derive(Default)]
struct Meant {
    items: Vec<Item>,
    external: bool,
    missing: bool,
    /// Something that is no symbol.
    open: bool,
}

impl World<'_> {
    /// What the file or class body `scope` binds as `name`, if it binds it more than once.
    /// `Some(None)`: nothing has bound it yet when the use runs.
    pub(super) fn rebound(
        &self,
        file: usize,
        scope: ScopeId,
        name: &str,
        when: When,
        trail: &mut Trail,
    ) -> Option<Option<Found>> {
        let all = &self.files[file].facts.rebound;
        let of = &all[all.binary_search_by_key(&scope, |r| r.scope).ok()?];
        let bindings = of.names.get(name)?;
        self.note(Key::Name {
            path: self.files[file].path.clone(),
            name: name.to_string(),
        });
        let reaching = self.reaching(file, of, name, bindings, when, trail);
        // Beside a star import that is not seen to bring the name, a name that is only ever
        // assigned is a variable, unless that import can have run last. In a class it is one
        // unless it may be left out.
        let here = &self.files[file].facts.scopes[scope];
        let is_doubtful = |b: &Option<&Bound>| match b {
            Some(b) => matches!(b.means, Means::Star(_)),
            None => here.kind == ScopeKind::Type,
        };
        let is_variable = here.names.contains_key(name)
            && bindings.iter().all(|b| match b.means {
                Means::Other => true,
                Means::Star(id) => {
                    let module = self.import(file, id, trail).one();
                    !matches!(module, Some(Item::File(_))) || !self.can_bring(file, name, b, trail)
                }
                _ => false,
            });
        if is_variable && !reaching.iter().any(is_doubtful) {
            return None;
        }
        let mut meant = Meant::default();
        for bound in reaching {
            self.brings(file, name, bound, &mut meant, trail);
        }
        Some(meant.found())
    }

    /// The bindings that can hold when the use runs.
    fn reaching<'b>(
        &self,
        file: usize,
        of: &Rebound,
        name: &str,
        bindings: &'b [Bound],
        when: When,
        trail: &mut Trail,
    ) -> Vec<Option<&'b Bound>> {
        let (at, in_function) = match when {
            When::At(at) => (Some(at), false),
            When::In(at) => (Some(at), true),
            When::After => (None, false),
        };
        // A file that is imported before it has run to its end shows any of its bindings.
        if at.is_none() && of.scope == 0 && self.in_a_cycle(file) {
            let can = |b: &&Bound| self.can_bring(file, name, b, trail);
            return bindings.iter().filter(can).map(Some).collect();
        }
        let start = |b: &Bound| if in_function { b.inside } else { b.from };
        let before = |b: &Bound| at.is_none_or(|at| start(b) <= at);
        let around: Vec<_> = { of.loops.iter() }
            .filter(|l| at.is_some_and(|at| l.contains(at)))
            .collect();

        let mut reach = Vec::new();
        let mut last = None;
        let own = bindings.iter().filter(|b| !b.through_global);
        for bound in own.clone().rev().filter(|b| before(b)) {
            let sure = match bound.means {
                Means::Star(_) => match self.star(file, name, bound, trail) {
                    Some(sure) => sure,
                    None => continue,
                },
                _ => true,
            };
            reach.push(Some(bound));
            // It ran before the use does, whatever came before it.
            let runs = match bound.block {
                None => true,
                Some(block) => at.is_some_and(|at| block.contains(at)),
            };
            if sure && runs {
                last = Some(bound);
                break;
            }
        }
        // An earlier round of a loop may have bound it further down.
        // A loop's last statement ends where the loop does.
        let holds = |l: &Span, b: &Bound| l.from <= start(b) && start(b) <= l.to;
        let from_a_loop = |b: &Bound| {
            around
                .iter()
                .any(|l| holds(l, b) && !last.is_some_and(|last| holds(l, last)))
        };
        reach.extend(
            own.filter(|b| !before(b) && (in_function || from_a_loop(b)))
                .filter(|b| self.can_bring(file, name, b, trail))
                .map(Some),
        );
        // What a function binds through `global` can come at any time after it is made.
        let through = bindings.iter().filter(|b| b.through_global);
        reach.extend(
            through
                .filter(|b| in_function || before(b) || around.iter().any(|l| holds(l, b)))
                .map(Some),
        );
        // Nobody can tell whether that function has run by then.
        if reach.iter().flatten().any(|b| b.through_global) {
            reach.push(None);
        }
        // Every one of them may have been left out. Then the name is one from further out, or
        // what another binding leaves there. With only one, the use reaches that or fails.
        if last.is_none()
            && !reach.is_empty()
            && (self.hides(file, of.scope, name, at.is_some())
                || self.is_bound_again(file, name, bindings, trail))
        {
            reach.push(None);
        }
        reach
    }

    /// Whether the name means something else as long as the scope has not bound it. `inside`
    /// says that the use stands in the scope and not behind an object of the class.
    fn hides(&self, file: usize, scope: ScopeId, name: &str, inside: bool) -> bool {
        let here = &self.files[file].facts.scopes[scope];
        let inherits = !here.bases.is_empty();
        match here.kind {
            ScopeKind::Type => inside || inherits,
            _ => builtins::is_builtin(Language::Python, name),
        }
    }

    /// Whether the bindings of a name are more than one thing. Overloads and the accessors of a
    /// property are one, and so are assignments. A star import counts if it can bring the name.
    fn is_bound_again(
        &self,
        file: usize,
        name: &str,
        bindings: &[Bound],
        trail: &mut Trail,
    ) -> bool {
        let mut can = { bindings.iter() }.filter(|b| self.can_bring(file, name, b, trail));
        let first = can.next();
        can.any(|b| Some(b.means) != first.map(|f| f.means))
    }

    /// Whether this can bind the name: a star import may lead to a module without it.
    fn can_bring(&self, file: usize, name: &str, bound: &Bound, trail: &mut Trail) -> bool {
        !matches!(bound.means, Means::Star(_)) || self.star(file, name, bound, trail).is_some()
    }

    /// Whether this is a star import that brings the name, or one of a module that is not read.
    pub(super) fn may_come_by_star(
        &self,
        file: usize,
        name: &str,
        bound: &Bound,
        trail: &mut Trail,
    ) -> bool {
        matches!(bound.means, Means::Star(_)) && self.can_bring(file, name, bound, trail)
    }

    /// Whether a star import brings `name`: `None` if the module has no such name, and
    /// otherwise whether that is sure.
    fn star(&self, file: usize, name: &str, bound: &Bound, trail: &mut Trail) -> Option<bool> {
        let Means::Star(id) = bound.means else {
            return None;
        };
        let module = match self.import(file, id, trail) {
            Found::Items(items) => match items[..] {
                [Item::File(module)] => module,
                _ => return Some(false),
            },
            // What it has is not known.
            _ => return Some(false),
        };
        match self.member(Item::File(module), name, Want::Value, trail) {
            Found::Missing => None,
            // `__all__` may leave it out.
            _ => Some(
                !self.files[module].facts.scopes[0]
                    .names
                    .contains_key("__all__"),
            ),
        }
    }

    fn brings(
        &self,
        file: usize,
        name: &str,
        bound: Option<&Bound>,
        meant: &mut Meant,
        trail: &mut Trail,
    ) {
        let Some(bound) = bound else {
            meant.open = true;
            return;
        };
        let found = match bound.means {
            Means::Other => {
                meant.open = true;
                return;
            }
            Means::Definition(d) => Found::Items(vec![Item::Def(file, d)]),
            Means::Import(id) => self.import(file, id, trail),
            Means::Star(id) => match self.import(file, id, trail).one() {
                Some(module) => self.member(module, name, Want::Value, trail),
                None => Found::External,
            },
        };
        match found {
            Found::Items(items) => meant.items.extend(items),
            Found::External => meant.external = true,
            Found::Missing => meant.missing = true,
            Found::Local { .. } => meant.open = true,
        }
    }

    /// The member `name` that a Python class has once its body has run, if the body binds it
    /// more than once.
    pub(super) fn last_member(&self, class: Item, name: &str) -> Option<Vec<Item>> {
        let Item::Def(f, d) = class else { return None };
        if self.files[f].facts.rebound.is_empty() {
            return None;
        }
        let body = self.files[f].facts.definitions[d].body?;
        let trail = &mut Trail::new();
        let found = self.rebound(f, body, name, When::After, trail);
        if trail.limited {
            // What was cut off may be what the name means.
            let mut items = match found {
                Some(Some(Found::Items(items))) => items,
                _ => Vec::new(),
            };
            items.push(Item::Open);
            return Some(items);
        }
        match found? {
            Some(Found::Items(items)) => Some(items),
            None => None,
            Some(_) => Some(vec![Item::Open]),
        }
    }

    /// Whether a chain of imports leads from this Python file back to it. A file on such a
    /// chain can be read before all of it has run.
    fn in_a_cycle(&self, file: usize) -> bool {
        self.note(Key::Cycle(self.files[file].path.clone()));
        self.cycles.get_or_init(|| self.find_cycles())[file]
    }

    /// Which files are on a chain of imports that leads back to them: Tarjan's strongly
    /// connected components, without recursion, since a chain can be long.
    fn find_cycles(&self) -> Vec<bool> {
        const NEW: usize = usize::MAX;
        let count = self.files.len();
        let (mut order, mut low) = (vec![NEW; count], vec![NEW; count]);
        let mut cyclic = vec![false; count];
        let mut open = vec![false; count];
        let mut stack = Vec::new();
        let mut next = 0;
        for root in 0..count {
            let python = self.files[root].facts.language == Language::Python;
            if !python || order[root] != NEW {
                continue;
            }
            let mut path = vec![(root, Vec::new(), true)];
            while let Some((file, mut targets, first)) = path.pop() {
                if first {
                    (order[file], low[file]) = (next, next);
                    next += 1;
                    open[file] = true;
                    stack.push(file);
                    targets = self.imported(file);
                    cyclic[file] = targets.contains(&file);
                }
                match targets.pop() {
                    Some(target) if order[target] == NEW => {
                        // Seen again after it, for what it reaches.
                        targets.push(target);
                        path.push((file, targets, false));
                        path.push((target, Vec::new(), true));
                    }
                    Some(target) => {
                        if open[target] {
                            low[file] = low[file].min(low[target]);
                        }
                        path.push((file, targets, false));
                    }
                    None if low[file] == order[file] => {
                        let start = stack.iter().rposition(|f| *f == file).unwrap_or(0);
                        let ring = stack.split_off(start);
                        for member in &ring {
                            open[*member] = false;
                            cyclic[*member] |= ring.len() > 1;
                        }
                    }
                    None => {}
                }
            }
        }
        cyclic
    }

    /// The files that the imports of a Python file run: each module and the packages around it.
    fn imported(&self, file: usize) -> Vec<usize> {
        // What is looked at here stands under `Key::Cycle`.
        let noted = self.keys.borrow().len();
        let mut files = Vec::new();
        for import in &self.files[file].facts.imports {
            let module = import.module.as_str();
            let dots = module.len() - module.trim_start_matches('.').len();
            let ends = module.match_indices('.').map(|(i, _)| i);
            let ends = ends.filter(|i| *i > dots).chain([module.len()]);
            for end in ends {
                let Module::Found { item, .. } = self.python_module(file, &module[..end]) else {
                    continue;
                };
                files.extend(self.as_file(item));
                if let (true, Some(member)) = (end == module.len(), &import.member) {
                    let dir = match item {
                        Item::Dir(d) => Some(self.python_dirs[d].as_str()),
                        Item::File(f) => { self.files[f].path.strip_suffix("__init__.py") }
                            .map(|d| d.trim_end_matches('/')),
                        _ => None,
                    };
                    let inner = dir.and_then(|dir| self.submodule(dir, &member.text).one());
                    files.extend(inner.and_then(|item| self.as_file(item)));
                }
            }
        }
        self.keys.borrow_mut().truncate(noted);
        files.sort();
        files.dedup();
        files
    }

    fn as_file(&self, item: Item) -> Option<usize> {
        match item {
            Item::File(f) => Some(f),
            _ => None,
        }
    }
}

impl Meant {
    fn found(mut self) -> Option<Found> {
        let kinds = [!self.items.is_empty(), self.external, self.missing];
        if self.open || kinds.iter().filter(|k| **k).count() > 1 {
            self.items.push(Item::Open);
        }
        match (self.items.is_empty(), self.external, self.missing) {
            (false, ..) => Some(Found::items(self.items)),
            (true, true, _) => Some(Found::External),
            (true, false, true) => Some(Found::Missing),
            (true, false, false) => None,
        }
    }
}
