#[path = "support/v1_cache_io.rs"]
mod cache_io;
#[allow(dead_code)]
#[path = "support/v1_fetched.rs"]
mod fetched;

use cache_io::{executable, key};
use fetched::{Outcome, build_bench_in, build_reduced_cache_bench, compare_dma};
use std::{fmt::Write, path::Path};
use strata64::v1::{
    diagnostic::Cause,
    execution::{
        AddressSpace, BankSnapshot, EventKind, ExecutionStop, ExternalEvent, MemoryBytes,
        RequestKey, RequestOutcome, TraceKind,
    },
    rtl_scalar::FetchProfile,
};

const CACHE: FetchProfile = FetchProfile::SoftwareCache;
const RANGES: [(u64, u64); 1] = [(4096, 128)];
const DIRTY: &str = "{movi 1,0,0 [64]; movi 2,0,6 [32]}
    {sc.cfg 0,1,2}
    {sc.fill 0,0,0 [0]}
    {dma.wait 0,0,0}
    {movi 8,0,21; movi 11,0,40 [0]}
    {sc.std 8,11,1; movi 9,0,0 [1]}
    {nop.n 0,0,3}
    {sc.std 8,0,2}
    {nop.n 0,0,3}";
const REPLACE: &str = "{sc.fill 0,9,0 [0]}\n{dma.wait 0,0,0}";

#[derive(Default)]
struct Schedule {
    wire: String,
    events: Vec<ExternalEvent>,
}

impl Schedule {
    fn input(&mut self, cycle: u128, request: RequestKey, data: &[u8]) {
        for (index, bytes) in data.chunks(32).enumerate() {
            let cycle = cycle + index as u128;
            let last = u8::from(index + 1 == data.len().div_ceil(32));
            let mut payload = [0; 32];
            payload[..bytes.len()].copy_from_slice(bytes);
            let offset = 32 * index;
            let tag = request.tag.index;
            let generation = request.tag.generation;
            write!(
                self.wire,
                "{cycle:x} 1 {tag:x} {generation:x} 1 {offset:x} "
            )
            .unwrap();
            for byte in payload.iter().rev() {
                write!(self.wire, "{byte:02x}").unwrap();
            }
            writeln!(self.wire, " {last} 0 1 {last}").unwrap();
            if last != 0 {
                self.response(cycle, request, RequestOutcome::Success(vec![]));
            }
        }
    }

    fn progress(&mut self, cycle: u128, request: RequestKey, confirmed: u64, last: bool) {
        let tag = request.tag.index;
        let generation = request.tag.generation;
        let finish = u8::from(last);
        writeln!(
            self.wire,
            "{cycle:x} 1 {tag:x} {generation:x} 2 {confirmed:x} 0 {finish} 0 1 {finish}"
        )
        .unwrap();
        self.events.push(ExternalEvent {
            cycle,
            kind: EventKind::Progress { request, confirmed },
        });
        if last {
            self.response(cycle, request, RequestOutcome::Success(vec![]));
        }
    }

    fn failed(&mut self, cycle: u128, request: RequestKey, confirmed: u64, accepted: bool) {
        let tag = request.tag.index;
        let generation = request.tag.generation;
        writeln!(
            self.wire,
            "{cycle:x} 1 {tag:x} {generation:x} 0 0 {confirmed:x} 1 1 0 {}",
            u8::from(accepted)
        )
        .unwrap();
        if accepted {
            self.response(cycle, request, RequestOutcome::Error { confirmed });
        }
    }

    fn response(&mut self, cycle: u128, request: RequestKey, outcome: RequestOutcome) {
        self.events.push(ExternalEvent {
            cycle,
            kind: EventKind::Response { request, outcome },
        });
    }
}

fn initial() -> Vec<MemoryBytes> {
    vec![
        MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: (0..192).collect(),
        },
        fetched::local_bytes(4096, vec![0xca; 128]),
    ]
}

fn dirty_line(input: &[MemoryBytes]) -> Vec<u8> {
    let mut line = input[0].bytes[..64].to_vec();
    for offset in [0, 40] {
        line[offset..offset + 8].copy_from_slice(&21_u64.to_le_bytes());
    }
    line
}

fn memory(out: &Outcome, space: AddressSpace) -> &[u8] {
    &out.snapshot
        .memory
        .iter()
        .find(|range| range.space == space && range.base == 0)
        .unwrap()
        .bytes
}

fn bank(out: &Outcome) -> &BankSnapshot {
    let ctx = &out.snapshot.contexts[0];
    ctx.suspended
        .as_ref()
        .map_or(&ctx.bank, |saved| &saved.bank)
}

fn wait_cycles(out: &Outcome) -> Vec<u128> {
    out.trace
        .iter()
        .filter_map(|record| {
            matches!(record.event, TraceKind::WaitPublication { .. }).then_some(record.cycle)
        })
        .collect()
}

#[test]
fn fetched_cache_fill_and_flush_in_both_wait_modes() {
    let (work, bench) = build_bench_in(CACHE, "-fill-flush");
    check_fill_flush(&work, &bench);
}

#[test]
fn fetched_cache_fill_and_flush_with_eight_kibibytes_local_store() {
    let (work, bench) = build_reduced_cache_bench("-reduced-local-store", 8192);
    check_fill_flush(&work, &bench);
}

fn check_fill_flush(work: &Path, bench: &Path) {
    for (mode, waits) in [(0, [12, 25]), (1, [21, 43])] {
        let scenario = cache_io::cache_io(mode == 1);
        let image = executable(cache_io::PROGRAM, mode, &RANGES, 11);
        let out = compare_dma(
            (work, bench, CACHE),
            "cache miss, fill, hit, dirty flush and invalidate",
            &image,
            None,
            scenario.initial,
            (&scenario.wire, scenario.events),
        );
        assert_eq!(wait_cycles(&out), waits);
        assert_eq!(bank(&out).registers.scalar[9], 19);
        assert_eq!(bank(&out).registers.scalar[10], 0x0706_0504_0302_0100);
        assert!(bank(&out).cache_lines.is_empty());
        assert_eq!(
            &memory(&out, AddressSpace::Dram)[..72],
            scenario.expected_dram
        );
    }
}

#[test]
fn fetched_dirty_fill_rejects_stale_epochs_and_generations_after_tag_reuse() {
    let (work, bench) = build_bench_in(CACHE, "-dirty-replace");
    let input = initial();
    let source = format!(
        "{DIRTY}\n{REPLACE}
        {{sc.ldd 10,9,3}}
        {{nop.n 0,0,3}}
        {{sc.ldd 10,0,4}}
        {{nop.n 0,0,3}}
        {{sc.fill 0,9,0 [1]}}
        {{dma.wait 1,0,0}}
        {{halt 0,0,0}}"
    );
    let mut schedule = Schedule::default();
    schedule.input(4, key(0, 1, 1), &input[0].bytes[..64]);
    let replacement = key(0, 2, 2);
    // The replacement issues at c15 and starts waiting at c16.
    schedule.wire.push_str("10 2 0 2 2 20 0 0 0 0 0\n");
    schedule.progress(17, replacement, 32, false);
    schedule.failed(18, key(0, 1, 1), 32, false);
    // A current-generation ingress attempt must also wait for the dirty
    // victim's remaining bytes to reach DRAM.
    schedule.wire.push_str("13 1 0 2 1 0 0 0 0 0 0\n");
    schedule.progress(20, replacement, 64, false);
    schedule.input(21, replacement, &input[0].bytes[64..128]);
    let image = executable(&source, 0, &RANGES, 11);
    let out = compare_dma(
        (&work, &bench, CACHE),
        "dirty eviction with stale fabric attempts",
        &image,
        None,
        input.clone(),
        (&schedule.wire, schedule.events),
    );
    assert_eq!(wait_cycles(&out), [6, 23, 33]);
    let registers = &bank(&out).registers;
    assert_eq!(registers.scalar[10], 0x4746_4544_4342_4140);
    assert!(!registers.predicate[3] && registers.predicate[4]);
    assert_eq!(bank(&out).cache_lines[0].backing, 64);
    assert!(!bank(&out).cache_lines[0].dirty);
    assert_eq!(&memory(&out, AddressSpace::Dram)[..64], dirty_line(&input));
    let local = memory(&out, AddressSpace::Local(0));
    assert_eq!(&local[4096..4160], &input[0].bytes[64..128]);
    assert_eq!(&local[4160..4224], &[0xca; 64]);
}

#[test]
fn fetched_failed_cache_replacement_retains_exact_prefix_and_residency() {
    let (work, bench) = build_bench_in(CACHE, "-faults");
    let source = format!("{DIRTY}\n{REPLACE}\n{{halt 0,0,0}}");
    for (mode, budget, confirmed, cause, stopped) in [
        (0, 11, 32, Cause::External, 18),
        (0, 11, 64, Cause::External, 18),
        (1, 4, 64, Cause::Deadline, 22),
    ] {
        let input = initial();
        let mut schedule = Schedule::default();
        schedule.input(4, key(0, 1, 1), &input[0].bytes[..64]);
        let replacement = key(0, 2, 2);
        let first = if mode == 0 { 16 } else { 18 };
        schedule.progress(first, replacement, 32, false);
        if confirmed == 64 {
            schedule.progress(first + 1, replacement, 64, false);
        } else {
            schedule.failed(first + 1, replacement, 31, false);
        }
        if cause == Cause::External {
            schedule.failed(stopped, replacement, confirmed, true);
        } else {
            // A reply at the deadline gives the 64-byte line only one slice.
            schedule.input(stopped - 1, replacement, &input[0].bytes[64..128]);
        }
        let image = executable(&source, mode, &RANGES, budget);
        let out = compare_dma(
            (&work, &bench, CACHE),
            "cache fill failure, confirmed writeback and retained lease",
            &image,
            Some(cause),
            input.clone(),
            (&schedule.wire, schedule.events),
        );
        let ExecutionStop::Architectural(fault) = &out.stop else {
            panic!("{:?}", out.stop);
        };
        assert_eq!(fault.detected_cycle, stopped);
        if cause == Cause::External {
            assert_eq!(fault.external.unwrap().completed, confirmed);
        }
        assert_eq!(bank(&out).requests[0].key, replacement);
        assert_eq!(bank(&out).cache_lines[0].backing, 0);
        assert_eq!(bank(&out).cache_lines[0].dirty, confirmed == 32);
        let modified = dirty_line(&input);
        let length = confirmed as usize;
        let dram = memory(&out, AddressSpace::Dram);
        assert_eq!(&dram[..length], &modified[..length]);
        assert_eq!(&dram[length..192], &input[0].bytes[length..192]);
        assert_eq!(&memory(&out, AddressSpace::Local(0))[4096..4160], modified);
    }
}

#[test]
fn fetched_cache_flush_and_ordinary_inbound_share_the_limited_service() {
    let (work, bench) = build_bench_in(CACHE, "-mixed");
    let input = initial();
    let source = format!(
        "{DIRTY}
        {{movi 3,0,33 [0]}}
        {{dma.get 0,9,3 [0]}}
        {{sc.flush 0,0,0 [1]}}
        {{dma.wait 0,0,0}}
        {{dma.wait 1,0,0}}
        {{halt 0,0,0}}"
    );
    let mut schedule = Schedule::default();
    schedule.input(4, key(0, 1, 1), &input[0].bytes[..64]);
    schedule.input(17, key(0, 2, 2), &input[0].bytes[64..97]);
    // The ordinary wait consumes 32 bytes and then one. Neither boundary
    // can grant the younger flush its fixed 32-byte external beat.
    schedule.wire.push_str("13 1 1 1 2 20 0 0 0 0 0\n");
    schedule.wire.push_str("14 1 1 1 2 20 0 0 0 0 0\n");
    let flush = key(1, 1, 3);
    schedule.progress(21, flush, 32, false);
    schedule.progress(22, flush, 64, true);
    let image = executable(&source, 0, &RANGES, 11);
    let out = compare_dma(
        (&work, &bench, CACHE),
        "ordinary inbound limits cache writeback before release",
        &image,
        None,
        input.clone(),
        (&schedule.wire, schedule.events),
    );
    assert_eq!(wait_cycles(&out), [6, 20, 22]);
    assert_eq!(
        &memory(&out, AddressSpace::Local(0))[..33],
        &input[0].bytes[64..97]
    );
    assert_eq!(&memory(&out, AddressSpace::Dram)[..64], dirty_line(&input));
    assert!(!bank(&out).cache_lines[0].dirty);
    assert!(bank(&out).requests.is_empty());
}
