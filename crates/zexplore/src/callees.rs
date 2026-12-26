//! EXP-ACC-003, EXP-COV-002. Only calls owned by expanded symbols can
//! introduce unresolved sites. A use as a value is not an outgoing call.
use super::*;

impl Walk {
    pub(super) fn outgoing(&mut self, work: &Work<'_>, id: &Target) -> Result<Vec<Step>, Stop> {
        let subject = definition(work, id)?;
        let mut steps = vec![];
        for (call, target) in work.view.outgoing_calls(&subject)? {
            if work.is_late() {
                break;
            }
            // A missing or out-of-scope candidate cannot discharge a gap
            // in the caller. Only cite the in-scope site.
            if call.open || call.site.class >= EvidenceClass::Inferred {
                self.open.push(call.site.clone());
            }
            let Some(target) = target.filter(|t| work.is_current(&t.path)) else {
                continue;
            };
            let Some(step) = self.record(work, target.clone(), target, call)? else {
                break;
            };
            steps.push(step);
        }
        Ok(steps)
    }
}
