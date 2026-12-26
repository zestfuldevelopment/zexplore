//! EXP-ACC-003, EXP-COV-002. Check calls, decorators and construction
//! only at expanded symbols. A use as a value is not an outgoing call.
use super::*;

impl Walk {
    pub(super) fn outgoing(&mut self, work: &mut Work<'_>, id: &Target) -> Result<Vec<Step>, Stop> {
        let subject = definition(work, id)?;
        // TypeScript permits decorators on methods and accessors, not on
        // standalone functions (whose overloads can contain @doc comments).
        let language = grammar(&subject.path)?.language();
        if matches!(
            (language, subject.kind),
            (Language::Python, SymbolKind::Function | SymbolKind::Method)
                | (Language::TypeScript, SymbolKind::Method)
        ) {
            self.check_decorators(work, &subject)?;
            if subject.kind == SymbolKind::Method
                && let Some((owner, _)) = subject.qualified_name.rsplit_once('.')
                && let Some(class) = work.view.definition(&subject.path, owner)?
                && class.kind == SymbolKind::Class
            {
                self.check_decorators(work, &class)?;
            }
        }
        if subject.kind == SymbolKind::Class
            && (self.may_replace_constructor(work, &subject)? || !plain_class(work, &subject)?)
        {
            self.mark_open(&subject.path, subject.name.at);
        }
        work.check_budget()?;
        let mut steps = vec![];
        let grant = &work.engine.worktree.grant;
        // A missing import and one withheld by the grant look alike.
        // In a restricted index external calls cannot prove emptiness.
        for (call, target) in work.view.outgoing_calls(&subject, !grant.is_whole())? {
            work.check_budget()?;
            let Some(target) = target.filter(|t| grant.contains(&t.path)) else {
                self.mark_open(&call.site.path, call.site.name.at);
                continue;
            };
            if call.open || call.site.class >= EvidenceClass::Inferred {
                self.mark_open(&call.site.path, call.site.name.at);
            }
            if work.elsewhere.indexed.contains_key(&target.path) {
                self.outside.insert((call.site.path, call.site.name.at));
                continue;
            }
            if !work.is_current(&target.path) {
                continue;
            }
            let Some(step) = self.record(work, target.clone(), target, call)? else {
                break;
            };
            steps.push(step);
        }
        work.check_budget()?;
        Ok(steps)
    }

    // A decorator is evaluated in the enclosing scope. The call it wraps can
    // nevertheless run another body, even for an otherwise empty method.
    fn check_decorators(&mut self, work: &mut Work<'_>, d: &StoredDefinition) -> Result<(), Stop> {
        let python = grammar(&d.path)?.language() == Language::Python;
        let headers = std::iter::once((d.extent.first, d.name.at))
            .chain(d.declarations.iter().map(|a| (a.extent.first, a.at)));
        let view = work.view;
        let budget = work.budget;
        let whole = work.engine.worktree.grant.is_whole()
            && work.changed.is_empty()
            && !work.elsewhere.changed
            && work.elsewhere.skipped.is_empty();
        let mut property = false;
        for (first, end) in headers {
            if python && first == end.line {
                continue;
            }
            work.check_budget()?;
            let bytes = work.bytes(&d.path)?;
            let lines = self
                .decorator_lines
                .entry(d.path.clone())
                .or_insert_with(|| {
                    let mut start = 0;
                    (1..)
                        .zip(bytes.split(|&b| b == b'\n'))
                        .filter_map(|(line, text)| {
                            let range = start..start + text.len();
                            start = range.end + 1;
                            text.contains(&b'@').then_some((line, range))
                        })
                        .collect()
                });
            for (&line, range) in lines.range(first..=end.line) {
                let mut text = &bytes[range.clone()];
                if line == end.line {
                    text = &text[..text.len().min(end.column as usize - 1)];
                }
                for (i, _) in text.iter().enumerate().filter(|(_, b)| **b == b'@') {
                    if budget.stop().is_some() {
                        return Err(Stop::Budget);
                    }
                    let at = Position {
                        line,
                        column: i as u32 + 1,
                    };
                    let rest = text[i + 1..].trim_ascii_start();
                    let expr = if python {
                        rest.split(|&b| b == b'#').next().unwrap_or_default()
                    } else {
                        rest
                    }
                    .trim_ascii();
                    if python && d.kind == SymbolKind::Method {
                        if matches!(expr, b"staticmethod" | b"classmethod")
                            && view.builtin_method_wrappers(&d.path)?.contains(&line)
                        {
                            continue;
                        }
                        // Only the indexed continuation of this property can
                        // borrow the proof for the original getter.
                        if property
                            && end != d.name.at
                            && expr
                                .strip_prefix(d.name.text.as_bytes())
                                .is_some_and(|s| matches!(s, b".setter" | b".getter" | b".deleter"))
                        {
                            continue;
                        }
                    }
                    if whole
                        && let Some(offset) = external_name(expr)
                        && view.external_call(
                            &d.path,
                            Position {
                                line,
                                column: (text.len() - rest.len() + offset + 1) as u32,
                            },
                        )?
                    {
                        property |= python && end == d.name.at && expr == b"property";
                        continue;
                    }
                    self.open.push(TextMatch {
                        at,
                        citation: super::line(d.path.clone(), at),
                    });
                }
            }
        }
        work.check_budget()
    }

    fn may_replace_constructor(
        &mut self,
        work: &Work<'_>,
        class: &StoredDefinition,
    ) -> Result<bool, Stop> {
        work.check_budget()?;
        // A write can come from outside the question, via an alias or a
        // subclass. Look once per language across the grant. Only the local
        // class name is cited, never the file that may have changed the hook.
        let language = grammar(&class.path)?.language();
        let writes = match self.constructor_writes.entry(language) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => *e.insert(work.view.writes_constructor(|path| {
                work.engine.worktree.grant.contains(path)
                    && Grammar::from_path(path).is_some_and(|g| g.language() == language)
            })?),
        };
        work.check_budget()?;
        Ok(writes)
    }
}

// Accept a bare or dotted name, optionally called with simple literal arguments.
// In particular, the external factory in @retry(on_error=helper) could run
// repository code. An unfamiliar argument or compound expression stays open.
fn external_name(expr: &[u8]) -> Option<usize> {
    let name = if let Some(open) = expr.iter().position(|&b| b == b'(') {
        let args = expr[open + 1..].strip_suffix(b")")?.trim_ascii();
        if !args.is_empty() && !args.split(|&b| b == b',').all(literal_argument) {
            return None;
        }
        expr[..open].trim_ascii_end()
    } else {
        expr
    };
    if name.split(|&b| b == b'.').any(|part| {
        part.is_empty() || !part.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    }) {
        return None;
    }
    Some(name.iter().rposition(|&b| b == b'.').map_or(0, |i| i + 1))
}

fn literal_argument(arg: &[u8]) -> bool {
    let arg = arg.trim_ascii();
    let value = match arg.iter().position(|&b| b == b'=') {
        Some(i)
            if arg[..i]
                .trim_ascii_end()
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_') =>
        {
            arg[i + 1..].trim_ascii()
        }
        Some(_) => return false,
        None => arg,
    };
    !value.is_empty()
        && (value.iter().all(u8::is_ascii_digit)
            || value.len() >= 2
                && matches!(value[0], b'\'' | b'"')
                && value.last() == value.first()
                && !value[1..value.len() - 1]
                    .iter()
                    .any(|&b| b == value[0] || b == b'\\'))
}

// A class has no call edge to its constructor. Prove only simple declarations
// from the indexed extent and its checked bytes. In particular an empty list
// of outgoing calls says nothing about inheritance or field initialisers.
fn plain_class(work: &mut Work<'_>, class: &StoredDefinition) -> Result<bool, Stop> {
    work.check_budget()?;
    if !class.declarations.is_empty()
        || work.elsewhere.changed
        || !work.elsewhere.skipped.is_empty()
    {
        return Ok(false);
    }
    let python = grammar(&class.path)?.language() == Language::Python;
    let header = class.name.at.line;
    let decorated = class.extent.first != header;
    if decorated
        && !(python
            && class.extent.first + 1 == header
            && work.engine.worktree.grant.is_whole()
            && work.changed.is_empty()
            && work.view.external_dataclass(class)?)
    {
        return Ok(false);
    }
    #[cfg(test)]
    CHECKING_CLASS.set(true);
    let methods = if python {
        work.check_budget()?;
        work.view.methods_in(class, work.budget)?
    } else {
        vec![]
    };
    work.check_budget()?;
    let budget = work.budget;
    let Ok(source) = std::str::from_utf8(work.bytes(&class.path)?) else {
        return Ok(false);
    };
    let check = || budget.stop().map_or(Ok(()), |_| Err(Stop::Budget));
    check()?;
    let mut lines = source.lines().take(class.extent.last as usize);
    // External alone is insufficient. Another outside binding could
    // also resolve externally. Only accept a single bare import.
    let mut imported = false;
    for line in lines.by_ref().take(class.extent.first as usize - 1) {
        check()?;
        if decorated && (line.contains("dataclass") || line.contains('*')) {
            if imported || line != "from dataclasses import dataclass" {
                return Ok(false);
            }
            imported = true;
        }
    }
    if decorated && (!imported || lines.next() != Some("@dataclass")) {
        return Ok(false);
    }
    let Some(head) = lines.next().map(str::trim) else {
        return Ok(false);
    };
    let prefix = format!("class {}", class.name.text);
    if !python {
        // Decorators can precede export. A field can share a line with
        // either end of a TS method, so only prove simple field lists.
        let head = head.strip_prefix("export ").unwrap_or(head);
        if source.contains('@')
            || !matches!(
                head.strip_prefix(&prefix).map(str::trim),
                Some("{" | "{}" | "{ }")
            )
        {
            return Ok(false);
        }
        for line in lines.map(str::trim) {
            check()?;
            if !matches!(line, "" | "}") && !simple_field(line) {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if !matches!(
        head.strip_prefix(&prefix).map(str::trim),
        Some(":" | ": pass")
    ) {
        return Ok(false);
    }
    // An ordinary method body can call arbitrary functions without running
    // them at construction. A dataclass may also assign through __setattr__
    // or a descriptor installed by a method decorator.
    for m in &methods {
        check()?;
        if m.extent.first != m.name.at.line
            || matches!(
                m.name.text.as_str(),
                "__init__" | "__new__" | "__post_init__" | "__setattr__"
            )
        {
            return Ok(false);
        }
    }
    let mut methods = methods.iter().peekable();
    for (number, line) in (header + 1..).zip(lines) {
        check()?;
        while methods.next_if(|m| m.extent.last < number).is_some() {}
        if methods.peek().is_some_and(|m| m.extent.first <= number) {
            continue;
        }
        let line = line.trim();
        if !matches!(line, "" | "pass") && !simple_field(line) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn simple_field(line: &str) -> bool {
    let ident =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let line = line.trim_end_matches(';');
    let field = match line.split_once('=') {
        Some((field, value)) if value.trim().parse::<i64>().is_ok() => field.trim(),
        Some(_) => return false,
        None => line,
    };
    let name = match field.split_once(':') {
        Some((name, ty)) if ident(ty.trim()) => name.trim(),
        Some(_) => return false,
        None => field,
    };
    ident(name) && !name.starts_with("__")
}
