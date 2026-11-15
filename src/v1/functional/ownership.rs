//! Concrete local-store permissions and generation-bound mailbox handoff.
use super::*;
use crate::v1::{
    deployment::{OwnedRange, RangeKind},
    execution::{MailboxEntry, RequestKey},
    verify::inputs::ControlIntent,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owner {
    Held(ContextId),
    Unknown,
    Acquired {
        from: ContextId,
        to: ContextId,
        key: RequestKey,
    },
    Transferring {
        from: ContextId,
        to: ContextId,
        key: RequestKey,
        consumed: bool,
    },
    Released {
        from: ContextId,
        to: ContextId,
        key: RequestKey,
    },
}

#[derive(Clone, Debug)]
pub(super) struct Object {
    pub range: OwnedRange,
    pub owner: Owner,
}

impl Owner {
    pub fn holder(self) -> Option<ContextId> {
        match self {
            Self::Held(id) | Self::Acquired { to: id, .. } => Some(id),
            _ => None,
        }
    }
}

impl Object {
    pub fn snapshot(&self) -> OwnershipSnapshot {
        let (holder, pending) = match self.owner {
            Owner::Held(holder) | Owner::Acquired { to: holder, .. } => (Some(holder), None),
            Owner::Unknown => (None, None),
            Owner::Transferring { from, to, key, .. } | Owner::Released { from, to, key } => {
                (None, Some((from, to, key)))
            }
        };
        OwnershipSnapshot {
            location: Lease {
                space: AddressSpace::Local(self.range.context.core),
                base: self.range.base,
                bytes: self.range.bytes,
                write: true,
            },
            holder,
            pending,
        }
    }
}

pub(super) fn pointer(object: &Object, to: ContextId) -> u64 {
    (2 << 60)
        | (u64::from(object.range.context.core) << 48)
        | (u64::from(to.thread) << 46)
        | object.range.base
}

pub(super) fn permit(
    machine: &Machine,
    id: ContextId,
    access: &Lease,
    remote: bool,
    cache: bool,
) -> Issued<()> {
    if access.bytes == 0 {
        return Ok(());
    }
    if let AddressSpace::Local(core) = access.space {
        let bounds = access.base as usize..(access.base + access.bytes) as usize;
        if access.write
            && machine.cores[usize::from(core)]
                .read_only
                .iter()
                .any(|&(a, b)| bounds.start < b && a < bounds.end)
        {
            return Err(Problem::at(
                Cause::Data,
                access.base,
                "write to read-only image data",
            ));
        }
        if !machine.objects.iter().any(|o| {
            o.range.context.core == core
                && o.owner.holder() == Some(id)
                && (o.range.kind == RangeKind::Trap) == machine.contexts[&id].suspended.is_some()
                && (!remote || o.range.kind == RangeKind::Owned)
                && (cache
                    || o.range.kind != RangeKind::Cache
                    || !machine.contexts[&id]
                        .cache
                        .overlaps(access.base, access.bytes))
                && o.range.base <= access.base
                && access.base + access.bytes <= o.range.base + o.range.bytes
        }) {
            return Err(Problem::at(
                Cause::Resource,
                access.base,
                "local access lacks current ownership or uses reserved cache data",
            ));
        }
    }
    for (owner, c) in &machine.contexts {
        let c = c.user();
        if c.asynchronous
            .requests
            .values()
            .any(|r| r.state.leases.iter().any(|l| conflict(l, access)))
        {
            return Err(Problem::at(
                Cause::Resource,
                access.base,
                "access conflicts with an outstanding request lease",
            ));
        }
        if access.space == AddressSpace::Local(owner.core)
            && c.memory.commit.as_ref().is_some_and(|(_, stores)| {
                stores.iter().any(|s| {
                    let r = s.range();
                    access.base < r.end as u64 && (r.start as u64) < access.base + access.bytes
                })
            })
        {
            return Err(Problem::at(
                Cause::Resource,
                access.base,
                "access overlaps a protected commit range",
            ));
        }
    }
    Ok(())
}

pub(super) fn conflict(a: &Lease, b: &Lease) -> bool {
    a.bytes != 0
        && b.bytes != 0
        && a.space == b.space
        && (a.write || b.write)
        && a.base < b.base + b.bytes
        && b.base < a.base + a.bytes
}

pub(super) fn apply_sites(machine: &mut Machine, selected: &[ContextId]) -> Issued<()> {
    let approval = machine.installed.approval();
    for (n, p) in approval.control_proposals().iter().enumerate() {
        let c = &machine.contexts[&p.context];
        if machine.applied_sites.contains(&n)
            || c.pc != p.at_pc
            || c.suspended.is_some()
            || !selected.contains(&p.context)
        {
            continue;
        }
        let base = match p.intent {
            ControlIntent::BeginOwnership { base, .. }
            | ControlIntent::PublishOwnership { base }
            | ControlIntent::ForgetOwnership { base } => base,
        };
        let object = machine
            .objects
            .iter_mut()
            .find(|o| {
                o.range.context.core == p.context.core
                    && o.range.kind == RangeKind::Owned
                    && o.range.base == base
            })
            .expect("verified object");
        let fail = || {
            Problem::at(
                Cause::Resource,
                base,
                "checked ownership site lacks the original allocation or consuming receipt",
            )
        };
        object.owner = match p.intent {
            ControlIntent::ForgetOwnership { .. } => Owner::Unknown,
            ControlIntent::BeginOwnership {
                target,
                tag,
                dma: true,
                ..
            } => {
                let r = c
                    .asynchronous
                    .requests
                    .get(&fabric::slot_index(
                        crate::v1::diagnostic::TagKind::Dma,
                        tag,
                    ))
                    .ok_or_else(fail)?;
                if object.owner.holder() != Some(p.context)
                    || !approval
                        .evidence()
                        .producer_evidence
                        .sites()
                        .iter()
                        .any(|site| {
                            site.context() == p.context
                                && site.wait_pc() == p.at_pc
                                && site.target() == target
                                && site.tag() == tag
                                && site.object_base() == base
                                && site.object_bytes() == object.range.bytes
                                && site.allocation_pc() == r.state.issue_pc
                                && site.operation() == r.state.opcode
                        })
                    || !r.state.leases.iter().any(|l| {
                        l.space == AddressSpace::Local(p.context.core)
                            && l.write == (r.state.opcode == Opcode::DmaGet)
                            && l.base <= base
                            && l.base + l.bytes >= base + object.range.bytes
                    })
                {
                    return Err(fail());
                }
                Owner::Transferring {
                    from: p.context,
                    to: target,
                    key: r.state.key,
                    consumed: false,
                }
            }
            ControlIntent::PublishOwnership { .. } => {
                let Owner::Transferring {
                    from,
                    to,
                    key,
                    consumed: true,
                } = object.owner
                else {
                    return Err(fail());
                };
                if from != p.context {
                    return Err(fail());
                }
                if from == to {
                    Owner::Held(to)
                } else {
                    Owner::Released { from, to, key }
                }
            }
            _ => return Err(fail()),
        };
        machine.applied_sites.insert(n);
    }
    Ok(())
}

pub(super) fn release(
    machine: &Machine,
    from: ContextId,
    to: ContextId,
    value: u64,
) -> Option<RequestKey> {
    machine.objects.iter().find_map(|o| match o.owner {
        Owner::Released {
            from: sender,
            to: receiver,
            key,
        } if from == sender && to == receiver && value == pointer(o, to) => Some(key),
        _ => None,
    })
}

pub(super) fn consume(machine: &mut Machine, key: RequestKey) {
    for object in &mut machine.objects {
        if let Owner::Transferring {
            from,
            to,
            key: expected,
            consumed: false,
        } = object.owner
            && key == expected
        {
            object.owner = Owner::Transferring {
                from,
                to,
                key,
                consumed: true,
            };
        }
    }
}

pub(super) fn acquire(machine: &mut Machine, message: &MailboxEntry) {
    let Some(receipt) = message.ownership_release else {
        return;
    };
    for object in &mut machine.objects {
        if let Owner::Released { from, to, key } = object.owner
            && from == message.sender
            && to == message.recipient
            && key == receipt
            && message.value == pointer(object, to)
        {
            object.owner = Owner::Acquired { from, to, key };
            machine
                .contexts
                .get_mut(&to)
                .unwrap()
                .cache
                .forget_fresh(message.value, object.range.bytes);
            for r in machine
                .contexts
                .get_mut(&from)
                .unwrap()
                .user_async_mut()
                .requests
                .values_mut()
            {
                if let fabric::Work::Send(sent) = &mut r.work
                    && sent.sequence == message.sequence
                    && sent.ownership_release == Some(key)
                {
                    sent.ownership_release = None;
                }
            }
            return;
        }
    }
}
