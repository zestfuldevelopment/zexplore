//! EXP-ACC-003, EXP-COV-002. Check written calls and implicit construction
//! only at expanded symbols. A use as a value is not an outgoing call.
use super::*;

impl Walk {
    pub(super) fn outgoing(&mut self, work: &mut Work<'_>, id: &Target) -> Result<Vec<Step>, Stop> {
        let subject = definition(work, id)?;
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
