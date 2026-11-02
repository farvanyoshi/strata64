//! Strict V1 machine-description parsing. No legacy substring-based JSON parsing.
use super::{
    Feature, catalog,
    metadata::{Json, parse_json, sha256},
};
use crate::Result;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WritebackPorts {
    pub scalar: u8,
    pub vector: u8,
    pub predicate_bits: u8,
    pub branch: u8,
    pub lc: u8,
    pub ec: u8,
    pub rrb: u8,
    pub wait_per_context: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPorts {
    pub issue: u8,
    pub dma_bytes: u32,
    pub commit_per_context: u8,
    pub commit_bytes: u8,
    pub gather_addresses: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultCache {
    pub bytes: u64,
    pub line_bytes: u64,
    pub sets: u64,
    pub ways: u8,
    pub lru: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineProfile {
    name: String,
    hash: [u8; 32],
    raw: Vec<u8>,
    pub(crate) slots: [u8; 5],
    pub(crate) max_operations: u8,
    pub(crate) max_syllables: u8,
    pub(crate) max_extensions: u8,
    pub(crate) cores: u8,
    pub(crate) contexts: u8,
    pub(crate) local_bytes: u64,
    pub(crate) code_bytes: u64,
    pub(crate) shared_bytes: u64,
    pub(crate) dram_bytes: u64,
    pub(crate) writeback: WritebackPorts,
    pub(crate) local_ports: LocalPorts,
    pub(crate) instruction_banks: u8,
    pub(crate) instruction_read_ports: u8,
    pub(crate) preparation_cycles: u8,
    pub(crate) preparation_entries: u8,
    pub(crate) loop_words: u16,
    pub(crate) act_entries: u8,
    pub(crate) ssb_entries: u8,
    pub(crate) commit_cycles: u8,
    pub(crate) async_tags: u8,
    pub(crate) dma_tags: u8,
    pub(crate) mailbox_depth: u16,
    pub(crate) default_wait: u64,
    pub(crate) max_dma_bytes: u64,
    pub(crate) default_cache: DefaultCache,
    pub(crate) cache_entries: u16,
    pub(crate) cache_exclusion: u8,
    pub(crate) fetch_startup: u8,
    pub(crate) drain_bound: u8,
    pub(crate) trap_fetch: u8,
    pub(crate) trap_stack_bytes: u64,
    pub(crate) trap_banks: u8,
    pub(crate) interleave_period: u8,
    pub(crate) interrupt_lines: u8,
    pub(crate) features: BTreeSet<Feature>,
}
fn n(j: &Json, k: &str) -> Result<u64> {
    j.get(k)?.number()
}
fn b(j: &Json, k: &str) -> Result<u8> {
    u8::try_from(n(j, k)?).map_err(|_| format!("profile {k} exceeds u8"))
}
fn h(j: &Json, k: &str) -> Result<u16> {
    u16::try_from(n(j, k)?).map_err(|_| format!("profile {k} exceeds u16"))
}
impl MachineProfile {
    pub fn reference() -> Self {
        Self::parse(include_bytes!("../../isa/v1/reference-profile.json"))
            .expect("checked embedded V1 profile")
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn hash(&self) -> [u8; 32] {
        self.hash
    }
    pub fn bytes(&self) -> &[u8] {
        &self.raw
    }
    pub fn parse(raw: &[u8]) -> Result<Self> {
        let j = parse_json(raw)?;
        j.exact_keys(&[
            "architecture",
            "profile",
            "implemented",
            "slots",
            "max_operations",
            "max_syllables",
            "max_extensions",
            "contexts",
            "local_store_bytes",
            "instruction_store_bytes",
            "shared_scratchpad_bytes",
            "dram_bytes",
            "cores",
            "endianness",
            "latency_unit",
            "writeback_ports",
            "local_ports",
            "instruction_banks",
            "instruction_sync_read_ports_per_bank",
            "prepared_target_cycles",
            "prepared_entries",
            "loop_buffer_syllables",
            "act_entries",
            "ssb_entries",
            "ssb_commit_cycles",
            "async_tags",
            "dma_tags",
            "mailbox_depth",
            "default_wait_cycles",
            "max_dma_bytes",
            "default_cache",
            "cache_tag_entries",
            "cache_set_exclusion_cycles",
            "fetch_startup_cycles",
            "max_fixed_drain_cycles",
            "trap_entry_fetch_cycles",
            "features",
            "interrupt_lines",
            "external_completion_model",
            "trap_stack_bytes_per_context",
            "trap_register_banks_per_context",
            "fixed_thread_period_cycles",
        ])?;
        if j.get("architecture")?.string()? != "strata64-v1"
            || j.get("endianness")?.string()? != "little"
            || j.get("latency_unit")?.string()? != "core_cycles"
        {
            return Err("unsupported architecture/endianness/latency unit".into());
        }
        j.get("implemented")?.boolean()?;
        j.get("external_completion_model")?.string()?;
        let name = j.get("profile")?.string()?.to_owned();
        if name.is_empty() || !name.is_ascii() {
            return Err("invalid V1 profile name".into());
        }
        let a = j.get("slots")?.array()?;
        if a.len() != 5 {
            return Err("five class-slot counts required".into());
        }
        let mut slots = [0; 5];
        for (x, n) in slots.iter_mut().zip(a) {
            *x = u8::try_from(n.number()?).map_err(|_| "slot count overflow")?;
        }
        let w = j.get("writeback_ports")?;
        w.exact_keys(&[
            "scalar",
            "vector",
            "predicate_bits",
            "branch",
            "LC",
            "EC",
            "RRB",
            "wait_scalar_per_context",
        ])?;
        let writeback = WritebackPorts {
            scalar: b(w, "scalar")?,
            vector: b(w, "vector")?,
            predicate_bits: b(w, "predicate_bits")?,
            branch: b(w, "branch")?,
            lc: b(w, "LC")?,
            ec: b(w, "EC")?,
            rrb: b(w, "RRB")?,
            wait_per_context: b(w, "wait_scalar_per_context")?,
        };
        let l = j.get("local_ports")?;
        l.exact_keys(&[
            "issue_read_write",
            "dma_bytes_per_cycle",
            "commit_stores_per_context_per_cycle",
            "commit_store_bytes",
            "gather32_read_addresses_per_M_per_cycle",
        ])?;
        let local_ports = LocalPorts {
            issue: b(l, "issue_read_write")?,
            dma_bytes: u32::try_from(n(l, "dma_bytes_per_cycle")?)
                .map_err(|_| "DMA service overflow")?,
            commit_per_context: b(l, "commit_stores_per_context_per_cycle")?,
            commit_bytes: b(l, "commit_store_bytes")?,
            gather_addresses: b(l, "gather32_read_addresses_per_M_per_cycle")?,
        };
        let c = j.get("default_cache")?;
        c.exact_keys(&["bytes", "line_bytes", "sets", "ways", "policy"])?;
        let default_cache = DefaultCache {
            bytes: n(c, "bytes")?,
            line_bytes: n(c, "line_bytes")?,
            sets: n(c, "sets")?,
            ways: b(c, "ways")?,
            lru: match c.get("policy")?.string()? {
                "LRU" => true,
                "round-robin" => false,
                _ => return Err("unknown cache replacement policy".into()),
            },
        };
        let mut features = BTreeSet::new();
        for f in j.get("features")?.array()? {
            let name = f.string()?;
            let feature = catalog::FEATURES
                .iter()
                .find(|(_, s)| *s == name)
                .map(|(f, _)| *f)
                .ok_or("unknown V1 feature")?;
            if !features.insert(feature) {
                return Err("duplicate V1 feature".into());
            }
        }
        let p = Self {
            name,
            hash: sha256(raw),
            raw: raw.to_vec(),
            slots,
            max_operations: b(&j, "max_operations")?,
            max_syllables: b(&j, "max_syllables")?,
            max_extensions: b(&j, "max_extensions")?,
            cores: b(&j, "cores")?,
            contexts: b(&j, "contexts")?,
            local_bytes: n(&j, "local_store_bytes")?,
            code_bytes: n(&j, "instruction_store_bytes")?,
            shared_bytes: n(&j, "shared_scratchpad_bytes")?,
            dram_bytes: n(&j, "dram_bytes")?,
            writeback,
            local_ports,
            instruction_banks: b(&j, "instruction_banks")?,
            instruction_read_ports: b(&j, "instruction_sync_read_ports_per_bank")?,
            preparation_cycles: b(&j, "prepared_target_cycles")?,
            preparation_entries: b(&j, "prepared_entries")?,
            loop_words: h(&j, "loop_buffer_syllables")?,
            act_entries: b(&j, "act_entries")?,
            ssb_entries: b(&j, "ssb_entries")?,
            commit_cycles: b(&j, "ssb_commit_cycles")?,
            async_tags: b(&j, "async_tags")?,
            dma_tags: b(&j, "dma_tags")?,
            mailbox_depth: h(&j, "mailbox_depth")?,
            default_wait: n(&j, "default_wait_cycles")?,
            max_dma_bytes: n(&j, "max_dma_bytes")?,
            default_cache,
            cache_entries: h(&j, "cache_tag_entries")?,
            cache_exclusion: b(&j, "cache_set_exclusion_cycles")?,
            fetch_startup: b(&j, "fetch_startup_cycles")?,
            drain_bound: b(&j, "max_fixed_drain_cycles")?,
            trap_fetch: b(&j, "trap_entry_fetch_cycles")?,
            trap_stack_bytes: n(&j, "trap_stack_bytes_per_context")?,
            trap_banks: b(&j, "trap_register_banks_per_context")?,
            interleave_period: b(&j, "fixed_thread_period_cycles")?,
            interrupt_lines: b(&j, "interrupt_lines")?,
            features,
        };
        p.validate()?;
        Ok(p)
    }
    pub fn cores(&self) -> u8 {
        self.cores
    }
    pub fn contexts(&self) -> u8 {
        self.contexts
    }
    pub fn local_bytes(&self) -> u64 {
        self.local_bytes
    }
    pub fn code_bytes(&self) -> u64 {
        self.code_bytes
    }
    pub fn shared_bytes(&self) -> u64 {
        self.shared_bytes
    }
    pub fn dram_bytes(&self) -> u64 {
        self.dram_bytes
    }
    pub fn writeback(&self) -> &WritebackPorts {
        &self.writeback
    }
    pub fn local_ports(&self) -> &LocalPorts {
        &self.local_ports
    }
    pub fn supports(&self, f: Feature) -> bool {
        self.features.contains(&f)
    }
    pub fn bundle_limits(&self) -> super::decode::DecodeLimits {
        super::decode::DecodeLimits {
            slots: self.slots,
            operations: self.max_operations,
            syllables: self.max_syllables,
            extensions: self.max_extensions,
        }
    }
    fn validate(&self) -> Result<()> {
        if self.max_operations == 0
            || self.max_operations > 8
            || self.max_syllables == 0
            || self.max_syllables > 12
            || self.max_extensions > 4
            || self.slots.iter().any(|n| *n > 8)
            || self.slots[4] > 1
            || self.slots.iter().all(|n| *n == 0)
        {
            return Err("invalid V1 bundle limits".into());
        }
        if self.cores == 0 || self.contexts != 4 || self.interleave_period != 4 {
            return Err("V1 requires nonzero cores and four fixed-phase contexts".into());
        }
        if self.local_bytes == 0
            || !self.local_bytes.is_multiple_of(32)
            || self.code_bytes == 0
            || !self.code_bytes.is_multiple_of(4)
            || self.code_bytes / 4 > u32::MAX as u64
            || self.shared_bytes == 0
            || self.shared_bytes >= 1 << 60
            || self.dram_bytes == 0
            || self.dram_bytes >= 1 << 60
        {
            return Err("invalid V1 memory capacities".into());
        }
        if self.trap_stack_bytes == 0
            || !self.trap_stack_bytes.is_multiple_of(32)
            || self
                .trap_stack_bytes
                .checked_mul(self.contexts as u64)
                .is_none_or(|n| n > self.local_bytes)
        {
            return Err("trap stacks exceed local capacity".into());
        }
        if self.preparation_cycles != 4
            || self.preparation_entries != 8
            || self.loop_words != 128
            || self.act_entries != 32
            || self.ssb_entries != 16
            || self.async_tags != 16
            || self.dma_tags != 8
            || self.commit_cycles != 16
            || self.cache_entries != 2048
            || self.cache_exclusion != 4
            || self.interrupt_lines != 16
            || self.trap_banks != 1
        {
            return Err(
                "unsupported V1 state/timing layout; needs an explicit revised descriptor schema"
                    .into(),
            );
        }
        if self.default_wait == 0
            || self.mailbox_depth == 0
            || self.max_dma_bytes == 0
            || self.max_dma_bytes > 1 << 24
            || self.drain_bound < 16
            || self.fetch_startup != 1
            || self.trap_fetch != 1
        {
            return Err("invalid V1 wait/drain/transfer limits".into());
        }
        if self.instruction_banks != 16
            || self.instruction_read_ports < 2
            || self.local_ports.issue < self.slots[0]
            || self.local_ports.dma_bytes == 0
            || self.local_ports.commit_per_context == 0
            || self.local_ports.commit_bytes < 8
            || self.local_ports.gather_addresses < 8
            || self.writeback.wait_per_context < 1
        {
            return Err("missing fixed reference service paths".into());
        }
        let c = &self.default_cache;
        if !c.line_bytes.is_power_of_two()
            || !(64..=1024).contains(&c.line_bytes)
            || !c.sets.is_power_of_two()
            || !(1..=4).contains(&c.ways)
            || c.sets
                .checked_mul(c.ways as u64)
                .is_none_or(|n| n > self.cache_entries as u64)
            || c.sets
                .checked_mul(c.ways as u64)
                .and_then(|n| n.checked_mul(c.line_bytes))
                != Some(c.bytes)
            || c.bytes > self.local_bytes
        {
            return Err("invalid default cache geometry".into());
        }
        if self.features.is_empty() {
            return Err("empty V1 feature profile".into());
        }
        Ok(())
    }
}
