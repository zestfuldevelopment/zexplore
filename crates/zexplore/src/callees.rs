//! EXP-ACC-003, EXP-COV-002. Only calls owned by expanded symbols can
//! introduce unresolved sites. A use as a value is not an outgoing call.
use super::*;

impl Walk {
    pub(super) fn outgoing(&mut self, work: &Work<'_>, id: &Target) -> Result<Vec<Step>, Stop> {
        let subject = definition(work, id)?;
        let mut steps = vec![];
        let grant = &work.engine.worktree.grant;
        // A missing import and one withheld by the grant look alike.
        // In a restricted index external calls cannot prove emptiness.
        for (call, target) in work.view.outgoing_calls(&subject, !grant.is_whole())? {
            if work.is_late() {
                break;
            }
            let Some(target) = target.filter(|t| grant.contains(&t.path)) else {
                self.open.push(call.site);
                continue;
            };
            if call.open || call.site.class >= EvidenceClass::Inferred {
                self.open.push(call.site.clone());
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
        Ok(steps)
    }
}
