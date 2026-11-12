//! Joint-state deployment obligations. No sum of unrelated thread maxima grants
//! or denies resource safety; all reservations come from checked reachable states.
use super::*;
type Peaks = Vec<[[u16; 4]; 7]>;
#[derive(Clone, Copy, PartialEq, Eq)]
struct Scope(ContextId, bool);
fn banks(s: &AnalysisState) -> Vec<(Scope, &BankFacts)> {
    s.contexts
        .iter()
        .flat_map(|(id, c)| {
            std::iter::once((Scope(*id, false), &c.bank))
                .chain(c.suspended.iter().map(|u| (Scope(*id, true), &u.bank)))
        })
        .collect()
}
fn conflicts(a: &Footprint, b: &Footprint, same_bank: bool) -> bool {
    if same_bank {
        return a.conflicts(b);
    }
    // Affine symbols are bank-local names, not cross-context equalities.
    let mut a = a.clone();
    let mut b = b.clone();
    a.affine = None;
    b.affine = None;
    a.conflicts(&b)
}
fn held(b: &BankFacts) -> impl Iterator<Item = (&Footprint, bool)> {
    b.resources
        .tags
        .iter()
        .chain(&b.resources.dma)
        .flatten()
        .flat_map(|q| q.leases.iter())
        .map(|f| (f, false))
        .chain(b.resources.commit.iter().map(|f| (f, true)))
}
pub(super) fn state(
    s: &AnalysisState,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
    peaks: &mut Peaks,
) -> Result<()> {
    let banks = banks(s);
    budget.charge(1 + banks.len() * 17)?;
    let mut calendars = vec![[[0u16; 17]; 7]; input.profile().cores() as usize];
    for (scope, b) in &banks {
        for (sum, count) in calendars[scope.0.core as usize]
            .iter_mut()
            .flatten()
            .zip(b.registers.ports.iter().flatten())
        {
            *sum += *count as u16;
        }
    }
    let w = input.profile().writeback();
    let limits = [
        w.scalar,
        w.vector,
        w.predicate_bits,
        w.branch,
        w.lc,
        w.ec,
        w.rrb,
    ];
    // Phase has advanced at Stage::Fixed, but its calendars have not ticked yet.
    let phase = if s.stage == Stage::Fixed {
        (s.phase + 3) % 4
    } else {
        s.phase
    };
    for (core, calendars) in calendars.iter().enumerate() {
        for (bank, calendar) in calendars.iter().enumerate() {
            for (distance, count) in calendar.iter().enumerate() {
                if *count > limits[bank] as u16 {
                    return Err(error(
                        "whole-core writeback",
                        &format!(
                            "checked core {core} bank {bank} distance {distance} reserves {count} writes but capacity is {}",
                            limits[bank]
                        ),
                        "reschedule writes across contexts; wait results use their separate per-context path",
                    ));
                }
                let p = (phase as usize + distance) % 4;
                peaks[core][bank][p] = peaks[core][bank][p].max(*count);
            }
        }
    }
    let leases: Vec<_> = banks
        .iter()
        .flat_map(|(scope, b)| held(b).map(move |(f, commit)| (*scope, f, commit)))
        .collect();
    for (n, (scope, a, a_commit)) in leases.iter().enumerate() {
        for (other, b, b_commit) in &leases[n + 1..] {
            budget.charge(1)?;
            // One epoch owns its union of ranges. Its entries publish in
            // order, including when a later entry overwrites an earlier one.
            if scope == other && *a_commit && *b_commit {
                continue;
            }
            if conflicts(a, b, scope == other) {
                return Err(error(
                    "joint lease reservation",
                    "simultaneously live request/commit ranges can conflict",
                    "consume the owning tag, complete commit publication or establish disjoint owned byte ranges",
                ));
            }
        }
    }
    Ok(())
}
pub(super) fn issue(
    s: &AnalysisState,
    actor: ContextId,
    e: &Evidence,
    budget: &mut Budget,
) -> Result<()> {
    for (scope, bank) in banks(s) {
        if scope == Scope(actor, false) {
            continue;
        }
        for (_, _, access) in &e.accesses {
            for (lease, _) in held(bank) {
                budget.charge(1)?;
                if conflicts(access, lease, false) {
                    return Err(error(
                        "joint lease access",
                        &format!(
                            "issue by {actor:?} can conflict with retained resources of {:?}",
                            scope.0
                        ),
                        "consume or transfer resources through a checked protocol before accessing the object",
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bank_local_affine_names_cannot_establish_cross_bank_disjointness() {
        let a = Footprint {
            space: Space::Local(0),
            starts: super::super::super::domain::WordRange::new(0, 32, 1).unwrap(),
            bytes: 8,
            write: true,
            affine: Some(Affine {
                scale: 1,
                symbol: 7,
                offset: 0,
            }),
        };
        let mut b = a.clone();
        b.affine = Some(Affine {
            scale: 1,
            symbol: 7,
            offset: 16,
        });
        b.write = false;
        assert!(!conflicts(&a, &b, true));
        assert!(conflicts(&a, &b, false));
    }
}
