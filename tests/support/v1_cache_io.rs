//! An encoded cache scenario shared by the reference and fetched RTL tests.
#[path = "v1_image.rs"]
mod image;

use std::fmt::Write;
use strata64::v1::{
    assembly::assemble,
    deployment::ContextId,
    diagnostic::{TagIdentity, TagKind},
    execution::{AddressSpace, EventKind, ExternalEvent, MemoryBytes, RequestKey, RequestOutcome},
    profile::MachineProfile,
};

pub fn executable(source: &str, mode: u64, ranges: &[(u64, u64)], wait: u64) -> Vec<u8> {
    let context = image::o(vec![
        ("core", image::n(0)),
        ("thread", image::n(0)),
        ("entry", image::n(0)),
    ]);
    let range = |kind, base, bytes| {
        image::o(vec![
            ("core", image::n(0)),
            ("thread", image::n(0)),
            ("kind", image::s(kind)),
            ("base", image::n(base)),
            ("bytes", image::n(bytes)),
        ])
    };
    let mut physical = vec![range("stack", 32768, 32768), range("arena", 0, 4096)];
    physical.extend(
        ranges
            .iter()
            .map(|&(base, bytes)| range("cache", base, bytes)),
    );
    physical.push(range("trap", 520192, 4096));
    let deployment = image::o(vec![
        ("contexts", image::a(vec![context])),
        ("mode", image::n(mode)),
        ("ranges", image::a(physical)),
        ("wait_budgets", image::a(vec![image::n(wait); 4])),
    ])
    .canonical();
    let machine = MachineProfile::reference();
    let words = assemble(source, machine.bundle_limits()).unwrap();
    image::analysis_image(&words, b"[]", Some(&deployment), &machine)
}

pub const PROGRAM: &str = "{movi 1,0,0 [64]; movi 2,0,6 [32]}
    {sc.cfg 0,1,2}
    {movi 8,0,19}
    {sc.ldd 8,0,1}
    {nop.n 0,0,3}
    {mov 9,8,0}
    {sc.fill 0,0,0 [0]}
    {dma.wait 0,0,0}
    {sc.pin 0,0,0}
    {sc.ldd 10,0,2}
    {nop.n 0,0,3}
    {sc.std 9,0,3}
    {nop.n 0,0,3}
    {sc.unpin 0,0,0}
    {sc.flush 0,0,0 [1]}
    {dma.wait 1,0,0}
    {sc.inv 0,0,0}
    {halt 0,0,0}";

pub struct CacheIo {
    pub wire: String,
    pub events: Vec<ExternalEvent>,
    pub initial: Vec<MemoryBytes>,
    pub expected_dram: Vec<u8>,
}

pub fn key(index: u8, generation: u128, sequence: u128) -> RequestKey {
    RequestKey {
        context: ContextId { core: 0, thread: 0 },
        tag: TagIdentity {
            bank: TagKind::Dma,
            index,
            generation,
        },
        sequence,
    }
}

pub fn cache_io(timed: bool) -> CacheIo {
    let mut input: Vec<_> = (0..64).collect();
    input.extend_from_slice(&[0xdb; 8]);
    let mut expected_dram = input.clone();
    expected_dram[..8].copy_from_slice(&19_u64.to_le_bytes());
    let mut wire = String::new();
    for (index, chunk) in input[..64].as_chunks::<32>().0.iter().enumerate() {
        let cycle = 10 + index;
        let offset = 32 * index;
        let reply = index;
        let payload = chunk
            .iter()
            .rev()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        writeln!(
            wire,
            "{cycle:x} 1 0 1 1 {offset:x} {payload} {reply} 0 1 {reply}"
        )
        .unwrap();
    }
    // Issue starts at c1. The miss and its three-cycle nop put fill at c9
    // and its wait at c10. The two service slices at c11 and c12 complete
    // the Mode F wait. Mode T holds release until c21, nine cycles later.
    let flush_first = if timed { 33 } else { 24 };
    let flush_last = flush_first + 1;
    writeln!(wire, "{flush_first:x} 1 1 1 2 20 0 0 0 1 0").unwrap();
    writeln!(wire, "{flush_last:x} 1 1 1 2 40 0 1 0 1 1").unwrap();
    let events = vec![
        ExternalEvent {
            cycle: 11,
            kind: EventKind::Response {
                request: key(0, 1, 1),
                outcome: RequestOutcome::Success(vec![]),
            },
        },
        ExternalEvent {
            cycle: flush_first,
            kind: EventKind::Progress {
                request: key(1, 1, 2),
                confirmed: 32,
            },
        },
        ExternalEvent {
            cycle: flush_last,
            kind: EventKind::Progress {
                request: key(1, 1, 2),
                confirmed: 64,
            },
        },
        ExternalEvent {
            cycle: flush_last,
            kind: EventKind::Response {
                request: key(1, 1, 2),
                outcome: RequestOutcome::Success(vec![]),
            },
        },
    ];
    CacheIo {
        wire,
        events,
        initial: vec![MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: input,
        }],
        expected_dram,
    }
}
