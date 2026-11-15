use super::*;
use crate::v1::{
    deployment::OwnedRange,
    diagnostic::TagKind,
    execution::{MailboxEntry, RequestKey},
    verify::inputs::ControlIntent,
};

#[derive(Clone)]
pub(super) struct Object {
    pub range: OwnedRange,
    pub holder: Option<ContextId>,
    pub handoff: Option<Handoff>,
}

#[derive(Clone, Copy)]
pub(super) struct Handoff {
    pub key: RequestKey,
    pub receiver: ContextId,
    pub phase: HandoffPhase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HandoffPhase {
    PendingWait,
    Consumed,
    Released,
    Acquired,
}

impl Object {
    pub fn new(range: OwnedRange) -> Self {
        Self {
            holder: Some(range.context),
            handoff: None,
            range,
        }
    }

    pub fn space(&self) -> AddressSpace {
        AddressSpace::Local(self.range.context.core)
    }

    pub fn snapshot(&self) -> OwnershipSnapshot {
        let pending = self
            .handoff
            .filter(|h| h.phase != HandoffPhase::Acquired)
            .map(|h| (h.key.context, h.receiver, h.key));
        OwnershipSnapshot {
            holder: self.holder,
            pending,
            location: Lease {
                space: self.space(),
                base: self.range.base,
                bytes: self.range.bytes,
                write: true,
            },
        }
    }

    pub fn busy(&self) -> bool {
        self.handoff
            .is_some_and(|h| h.phase != HandoffPhase::Acquired)
    }

    fn pointer(&self, receiver: ContextId) -> u64 {
        (2 << 60)
            | (u64::from(self.range.context.core) << 48)
            | (u64::from(receiver.thread) << 46)
            | self.range.base
    }
}

pub(super) fn apply_sites(m: &mut Machine, selected: &[ContextId]) -> Result<()> {
    let approval = m.installed.approval();
    let proposals = approval.control_proposals();
    let ready: Vec<_> = proposals
        .iter()
        .enumerate()
        .filter(|(n, p)| {
            !m.ownership_sites.contains(n)
                && selected.contains(&p.context)
                && m.contexts[&p.context].saved.is_none()
                && m.contexts[&p.context].pc == p.at_pc
        })
        .collect();
    if ready.is_empty() {
        return Ok(());
    }
    let mut updated = m.objects.clone();
    for (_, proposal) in &ready {
        let actor = proposal.context;
        let base = match proposal.intent {
            ControlIntent::BeginOwnership { base, .. }
            | ControlIntent::PublishOwnership { base }
            | ControlIntent::ForgetOwnership { base } => base,
        };
        let object = updated
            .iter_mut()
            .find(|o| {
                o.range.kind == RangeKind::Owned
                    && o.range.context.core == actor.core
                    && o.range.base == base
            })
            .ok_or("ownership site names no declared object")?;
        match proposal.intent {
            ControlIntent::ForgetOwnership { .. } => {
                object.holder = None;
                object.handoff = None;
            }
            ControlIntent::BeginOwnership {
                target,
                tag,
                dma: true,
                ..
            } => {
                let request = m.contexts[&actor]
                    .port
                    .requests
                    .get(&(16 + tag))
                    .ok_or("ownership producer has no original DMA allocation")?;
                if object.holder != Some(actor)
                    || request.state.key.tag.bank != TagKind::Dma
                    || !approval
                        .evidence()
                        .producer_evidence
                        .sites()
                        .iter()
                        .any(|site| {
                            site.context() == actor
                                && site.wait_pc() == proposal.at_pc
                                && site.target() == target
                                && site.tag() == tag
                                && site.object_base() == base
                                && site.object_bytes() == object.range.bytes
                                && site.allocation_pc() == request.state.issue_pc
                                && site.operation() == request.state.opcode
                        })
                    || !request.state.leases.iter().any(|l| {
                        l.space == object.space()
                            && l.base <= base
                            && l.base + l.bytes >= base + object.range.bytes
                            && l.write == (request.state.opcode == Opcode::DmaGet)
                    })
                {
                    return Err(
                        "ownership producer does not match the checked object and allocation"
                            .into(),
                    );
                }
                object.holder = None;
                object.handoff = Some(Handoff {
                    key: request.state.key,
                    receiver: target,
                    phase: HandoffPhase::PendingWait,
                });
            }
            ControlIntent::PublishOwnership { .. } => {
                let handoff = object
                    .handoff
                    .as_mut()
                    .filter(|h| h.phase == HandoffPhase::Consumed && h.key.context == actor)
                    .ok_or("ownership release needs the original consuming DMA wait")?;
                if handoff.receiver == actor {
                    object.holder = Some(actor);
                    object.handoff = None;
                } else {
                    handoff.phase = HandoffPhase::Released;
                }
            }
            _ => return Err("invalid installed ownership transition".into()),
        }
    }
    m.objects = updated;
    m.ownership_sites.extend(ready.into_iter().map(|(n, _)| n));
    Ok(())
}

pub(super) fn consumed(m: &mut Machine, key: RequestKey) {
    for h in m.objects.iter_mut().filter_map(|o| o.handoff.as_mut()) {
        if h.key == key && h.phase == HandoffPhase::PendingWait {
            h.phase = HandoffPhase::Consumed;
        }
    }
}

pub(super) fn release(
    m: &Machine,
    from: ContextId,
    receiver: ContextId,
    value: u64,
) -> Option<RequestKey> {
    m.objects.iter().find_map(|o| {
        let h = o.handoff?;
        (h.phase == HandoffPhase::Released
            && h.key.context == from
            && h.receiver == receiver
            && o.pointer(receiver) == value)
            .then_some(h.key)
    })
}

pub(super) fn acquire(m: &mut Machine, message: &MailboxEntry) {
    let Some(key) = message.ownership_release else {
        return;
    };
    if let Some(o) = m.objects.iter_mut().find(|o| {
        o.handoff.is_some_and(|h| {
            h.key == key
                && h.phase == HandoffPhase::Released
                && h.key.context == message.sender
                && h.receiver == message.recipient
                && o.pointer(h.receiver) == message.value
        })
    }) {
        o.holder = Some(message.recipient);
        o.handoff.as_mut().unwrap().phase = HandoffPhase::Acquired;
        if let Some(cache) = &mut m.contexts.get_mut(&message.recipient).unwrap().cache {
            cache.invalidate_freshness(message.value, o.range.bytes);
        }
        for sent in m
            .contexts
            .get_mut(&message.sender)
            .unwrap()
            .user_mut()
            .port
            .requests
            .values_mut()
        {
            if let fabric::Target::Message(sent) = &mut sent.target
                && sent.sequence == message.sequence
                && sent.ownership_release == Some(key)
            {
                sent.ownership_release = None;
            }
        }
    }
}
