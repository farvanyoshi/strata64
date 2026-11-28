//! Match instruction DMA allocations and consuming waits against the two
//! installed reference engines. Private SRAM beats are a separate observation.
use super::{Outcome, hex_vector};
use std::collections::BTreeMap;
use strata64::v1::{
    Opcode,
    execution::{AddressSpace, ExecutionStop, RequestState, Snapshot, TraceKind, WaitState},
};

const STAGING: AddressSpace = AddressSpace::InstructionStaging(0);

#[derive(Debug, PartialEq, Eq)]
struct Receipt {
    cycle: u128,
    tag: u128,
    generation: u128,
    source: u64,
    base: u64,
    bytes: u64,
}

#[derive(Default)]
pub(super) struct Trace {
    requests: BTreeMap<u128, RequestState>,
    waits: BTreeMap<u128, WaitState>,
}

impl Trace {
    pub(super) fn observe(&mut self, snapshot: &Snapshot) {
        let context = &snapshot.contexts[0];
        let (bank, wait) = context
            .suspended
            .as_ref()
            .map_or((&context.bank, context.wait.as_ref()), |saved| {
                (&saved.bank, saved.wait.as_ref())
            });
        for request in &bank.requests {
            if request.opcode == Opcode::Ifetch {
                self.requests
                    .entry(request.key.sequence)
                    .or_insert_with(|| request.clone());
            }
        }
        if let Some(wait) = wait
            && let [key] = wait.requests.as_slice()
            && self
                .requests
                .get(&key.sequence)
                .is_some_and(|r| r.key == *key)
        {
            self.waits
                .entry(wait.sequence)
                .or_insert_with(|| wait.clone());
        }
    }

    pub(super) fn check(&self, name: &str, out: &Outcome, text: &str) {
        let requests = self
            .requests
            .values()
            .filter(|request| request.captured[2] != 0)
            .map(|request| {
                (
                    request.issued,
                    u128::from(request.key.tag.index),
                    request.key.tag.generation,
                )
            })
            .collect::<Vec<_>>();
        let expected = out
            .trace
            .iter()
            .enumerate()
            .filter_map(|(index, record)| {
                let TraceKind::Publication(data) = &record.event else {
                    return None;
                };
                if data.space != STAGING {
                    return None;
                }
                let sequence = out.trace[index + 1..]
                    .iter()
                    .take_while(|next| next.cycle == record.cycle)
                    .find_map(|next| match next.event {
                        TraceKind::WaitPublication { sequence } => Some(sequence),
                        _ => None,
                    })
                    .expect("instruction staging must publish with a consuming wait");
                let wait = &self.waits[&sequence];
                let key = wait.requests[0];
                let request = &self.requests[&key.sequence];
                assert_eq!(request.key, key, "{name} wait allocation");
                let [base, source, bytes, ..] = request.captured[..] else {
                    panic!("{name} incomplete instruction DMA operands");
                };
                assert_eq!((base, bytes), (data.base, data.bytes.len() as u64));
                Some((
                    Receipt {
                        cycle: record.cycle,
                        tag: u128::from(key.tag.index),
                        generation: key.tag.generation,
                        source,
                        base,
                        bytes,
                    },
                    wait.start,
                    data.bytes.as_slice(),
                ))
            })
            .collect::<Vec<_>>();

        let mut actual_requests = vec![];
        let mut publications = 0;
        let mut beats = vec![];
        for line in text
            .lines()
            .filter(|line| line.starts_with("DMA_IFETCH ") || line.starts_with("IFETCH_"))
        {
            let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
            let number = |i: usize| fields[i].parse::<u128>().unwrap();
            match fields[0] {
                "DMA_IFETCH" => actual_requests.push((number(1), number(2), number(3))),
                "IFETCH_BEAT" => {
                    let count = number(3) as usize;
                    assert!(
                        count > 0 && count <= 32 && count.is_multiple_of(4),
                        "{name}"
                    );
                    let data = hex_vector(fields[4])
                        .into_iter()
                        .flat_map(u64::to_le_bytes)
                        .take(count)
                        .collect::<Vec<_>>();
                    beats.push((number(1), number(2) as u64, data));
                }
                "IFETCH_PUBLISH" => {
                    let actual = Receipt {
                        cycle: number(1),
                        tag: number(2),
                        generation: number(3),
                        source: number(4) as u64,
                        base: number(5) as u64,
                        bytes: number(6) as u64,
                    };
                    let (receipt, start, bytes) = expected.get(publications).unwrap_or_else(|| {
                        panic!("{name} unexpected executable staging publication {actual:?}")
                    });
                    assert_eq!(&actual, receipt, "{name} consuming wait receipt");
                    let mut data = vec![];
                    let mut previous = *start;
                    for (cycle, address, beat) in beats.drain(..) {
                        assert!(
                            (previous + 1..=actual.cycle).contains(&cycle),
                            "{name} service cycle"
                        );
                        assert_eq!(
                            address,
                            actual.base + data.len() as u64,
                            "{name} beat address"
                        );
                        data.extend(beat);
                        previous = cycle;
                    }
                    assert_eq!(data, *bytes, "{name} staged byte order and contents");
                    publications += 1;
                }
                _ => {}
            }
        }
        assert_eq!(
            actual_requests, requests,
            "{name} instruction DMA allocations"
        );
        assert_eq!(
            publications,
            expected.len(),
            "{name} instruction DMA publications"
        );
        if out.stop == ExecutionStop::Halted && !expected.is_empty() {
            assert_eq!(
                text.lines()
                    .filter(|line| *line == "IFETCH_RAW_START_HELD")
                    .count(),
                1,
                "{name} unauthorized executable-limit expansion"
            );
        }
        if !beats.is_empty() {
            // A timed fault can leave private SRAM writes, while the retained
            // allocation and its unconsumed wait still prohibit publication.
            let ExecutionStop::Architectural(fault) = &out.stop else {
                panic!("{name} unclaimed instruction DMA beats on halt");
            };
            let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
            let wait = saved.wait.as_ref().unwrap();
            let request = &self.requests[&wait.requests[0].sequence];
            let mut next = request.captured[0];
            let mut previous = wait.start;
            for (cycle, address, bytes) in beats {
                assert_eq!(address, next, "{name} private prefix");
                assert!(
                    (previous + 1..=fault.detected_cycle).contains(&cycle),
                    "{name}"
                );
                next += bytes.len() as u64;
                previous = cycle;
            }
            assert!(next <= request.captured[0] + request.captured[2], "{name}");
        }
    }
}
