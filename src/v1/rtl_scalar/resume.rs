//! Trusted Icarus transport for the fetched core's quiet supervisor return.
//! Verifier facts are only used to check a separately captured concrete state.
use super::{FetchProfile, LOCAL_BYTES, ScalarFetchImage};
use crate::{
    Result,
    v1::{
        Instruction, Opcode,
        deployment::ContextId,
        diagnostic::Cause,
        verify::{
            VerificationOptions, VerifiedDeployment,
            entry::EntryKind,
            inputs::AnalysisInputs,
            model::{BankFacts, Value},
            resume::{
                ResumeAnchor, ResumeBankId, ResumeCapture, ResumeRegisters, ResumeStateView,
                validate_resume,
            },
            state::{AnalysisState, ContextFacts, Execution, SpecialFacts, Stage, Suspended},
        },
    },
};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

const CONTEXT: ContextId = ContextId { core: 0, thread: 0 };
static EPOCHS: AtomicU64 = AtomicU64::new(1);

/// This profile captures quiet registers and ordinary local memory. Commands
/// that create persistent resource state or comparison provenance use other profiles
/// until the corresponding hardware capture can attest to that state.
pub(super) fn supported(instruction: &Instruction) -> bool {
    use Opcode::*;
    match instruction.opcode {
        MovSr => true,
        MovRs => instruction.rd != 34,
        LdLsd | LdLsw | LdLswU | LdLsh | LdLshU | LdLsb | LdLsbU | Vld | Vgather | StLsd
        | StLsw | StLsh | StLsb | Vst | Add | Sub | And | Or | Xor | Shl | Shr | Sra | Addi
        | Mov | Movi | Mul | Mulhu | Mulhs | Popc | Clz | Ctz | Bswap | Bget | Bset | LcGet
        | LcSet | Br | NopN | Halt | BrCall | BrRet | Shli | Shri | Srai | Roti | Rot | Andn
        | Min | Max | Minu | Maxu | Extr | Dep | Sel | Trap | Eret | Fadd | Fsub | Fmul | Fma
        | Vadd | Vsub | Vmul | Vfma | Vbcast | Vext => true,
        _ => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Fault {
    pc: usize,
    detected: u64,
    drained: u64,
    cause: Cause,
}

struct Point {
    anchor: bool,
    epoch: u128,
    cycle: u64,
    pc: usize,
    fault: Fault,
    epc: usize,
    tvec: usize,
    tstatus: u8,
    selector: Option<u16>,
    active: ResumeRegisters,
    saved: ResumeRegisters,
    local_words: BTreeMap<u64, u64>,
}

impl Point {
    fn read(line: &str, reader: &mut impl BufRead) -> Result<Self> {
        let [
            anchor,
            epoch,
            cycle,
            pc,
            original,
            detected,
            drained,
            cause,
            epc,
            tvec,
            status,
            selector,
            quiet,
        ] = fields(line, "RTL_RESUME")?;
        if anchor > 1 || quiet != 1 || status > 3 || selector > 0x7ff {
            return Err("fetched return needs a quiet, complete physical capture".into());
        }
        let cause = Cause::from_code(word(cause)?)?;
        if !matches!(cause, Cause::Data | Cause::Trap) {
            return Err(format!("fetched return cannot capture {cause:?} yet"));
        }
        Ok(Self {
            anchor: anchor == 1,
            epoch,
            cycle: word(cycle)?,
            pc: word(pc)?,
            fault: Fault {
                pc: word(original)?,
                detected: word(detected)?,
                drained: word(drained)?,
                cause,
            },
            epc: word(epc)?,
            tvec: word(tvec)?,
            tstatus: word(status)?,
            selector: (selector & 0x400 != 0).then_some((selector & 0x3ff) as u16),
            active: registers(reader)?,
            saved: registers(reader)?,
            local_words: published_words(reader)?,
        })
    }

    fn project(
        &self,
        input: &AnalysisInputs<'_>,
        image: &ScalarFetchImage,
    ) -> Result<(AnalysisState, BTreeMap<ResumeBankId, ResumeRegisters>)> {
        let handler = image.handler().ok_or("live return has no loaded handler")?;
        let drained_cycles = self
            .fault
            .drained
            .checked_sub(self.fault.detected)
            .ok_or("fetched drain precedes fault detection")?;
        let first = self
            .fault
            .drained
            .checked_add(u64::from(input.profile().trap_fetch))
            .ok_or("fetched trap cycle overflow")?;
        if self.cycle < first
            || self.anchor && (self.pc != handler.entry as usize || self.cycle != first)
            || self.fault.pc >= handler.user_words as usize
            || !input.program().bundles().contains_key(&self.fault.pc)
            || !input.program().bundles().contains_key(&self.pc)
        {
            return Err("fetched capture is outside the declared suspension or handler".into());
        }

        // Only topology and static ownership come from bootstrap. The captured
        // profile cannot change mailboxes, leases or wait budgets.
        let mut point = AnalysisState::bootstrap(input).map_err(|e| e.to_string())?;
        point.stage = Stage::Issue(CONTEXT.core);
        point.phase = (self.cycle % u64::from(input.profile().interleave_period)) as u8;
        let core = &mut point.cores[CONTEXT.core as usize];
        core.owner = (self.cycle != first).then_some(CONTEXT.thread);
        core.cursor = CONTEXT.thread + 1;
        core.words.clone_from(&self.local_words);
        point.contexts.insert(
            CONTEXT,
            ContextFacts {
                pc: self.pc,
                entry: if self.cycle == first {
                    EntryKind::HandlerAfterDrain
                } else {
                    EntryKind::ControlFlow
                },
                bank: concrete_bank(&self.active, true)?,
                execution: Execution::Running,
                wait: None,
                suspended: Some(Box::new(Suspended {
                    pc: self.fault.pc,
                    origin_pc: self.fault.pc,
                    handler_entry: Some(handler.entry as usize),
                    bank: concrete_bank(&self.saved, false)?,
                    execution: Execution::Running,
                    wait: None,
                    cause: self.fault.cause,
                    failure: None,
                    discarded: vec![],
                    retryable: true,
                    resume_entry: EntryKind::Retry,
                    drain: word(u128::from(drained_cycles))?,
                })),
                special: SpecialFacts {
                    tvec: self.tvec,
                    epc: self.epc,
                    retry: self.tstatus & 1 != 0,
                    alternate: self.tstatus & 2 != 0,
                    irq_mask: 0,
                    irq_may: 0,
                    irq_must: 0,
                    budgets: input.deployment().waits(),
                    selector: self.selector,
                },
            },
        );
        let banks = [(false, &self.active), (true, &self.saved)]
            .into_iter()
            .map(|(suspended, r)| {
                (
                    ResumeBankId {
                        context: CONTEXT,
                        suspended,
                    },
                    r.clone(),
                )
            })
            .collect();
        Ok((point, banks))
    }
}

fn concrete_bank(r: &ResumeRegisters, handler: bool) -> Result<BankFacts> {
    if r.scalar_poison.iter().chain(&r.vector_poison).any(|v| *v) {
        return Err("fetched return cannot capture live poison provenance yet".into());
    }
    let mut bank = BankFacts::reset(true);
    bank.handler = handler;
    let regs = &mut bank.registers;
    regs.scalar = r.scalar.map(Value::constant);
    regs.vector = r.vector.map(|v| Value {
        range: Value::vector_words(v),
        ..Value::constant(0)
    });
    regs.branch = r.branch.map(Value::constant);
    regs.lc = Value::constant(r.lc);
    regs.ec = Value::constant(r.ec);
    regs.rrb = r.rrb;
    for (n, &truth) in r.predicate.iter().enumerate() {
        regs.predicates[n].truth = if truth { 2 } else { 1 };
        for (p, &other) in r.predicate.iter().enumerate().skip(n + 1) {
            if !(truth && other) {
                regs.exclusive.insert((n as u8, p as u8));
            }
            if truth || other {
                regs.exhaustive.insert((n as u8, p as u8));
            }
        }
    }
    Ok(bank)
}

fn fields<const N: usize>(line: &str, label: &str) -> Result<[u128; N]> {
    let mut iter = line.split_ascii_whitespace();
    let mut result = [0; N];
    if iter.next() != Some(label) {
        return Err(format!("expected fetched {label} capture"));
    }
    for field in &mut result {
        *field = u128::from_str_radix(iter.next().ok_or("truncated fetched capture")?, 16)
            .map_err(|_| format!("invalid or undriven fetched {label} field"))?;
    }
    if iter.next().is_some() {
        return Err(format!("surplus fetched {label} fields"));
    }
    Ok(result)
}

fn word<T: TryFrom<u128>>(n: u128) -> Result<T> {
    T::try_from(n).map_err(|_| "fetched capture value exceeds its physical width".into())
}

fn capture_line<const N: usize>(reader: &mut impl BufRead, label: &str) -> Result<[u128; N]> {
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    fields(&line, label)
}

fn registers(reader: &mut impl BufRead) -> Result<ResumeRegisters> {
    let [predicate, lc, ec, rrb] = capture_line(reader, "BANK")?;
    let predicate = word::<u16>(predicate)?;
    let mut bank = ResumeRegisters {
        scalar: [0; 64],
        vector: [[0; 4]; 32],
        branch: [0; 8],
        predicate: std::array::from_fn(|n| predicate & (1 << n) != 0),
        lc: word(lc)?,
        ec: word(ec)?,
        rrb: word(rrb)?,
        scalar_poison: [false; 64],
        vector_poison: [false; 32],
    };
    for (value, poison) in bank.scalar.iter_mut().zip(&mut bank.scalar_poison) {
        let [bits, taint] = capture_line(reader, "SCALAR")?;
        *value = word(bits)?;
        *poison = bit(taint)?;
    }
    for (value, poison) in bank.vector.iter_mut().zip(&mut bank.vector_poison) {
        let [a, b, c, d, taint] = capture_line(reader, "VECTOR")?;
        *value = [word(a)?, word(b)?, word(c)?, word(d)?];
        *poison = bit(taint)?;
    }
    for value in &mut bank.branch {
        let [bits] = capture_line(reader, "BRANCH")?;
        *value = word(bits)?;
    }
    Ok(bank)
}

fn bit(n: u128) -> Result<bool> {
    match n {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("fetched capture contains a non-bit flag".into()),
    }
}

fn published_words(reader: &mut impl BufRead) -> Result<BTreeMap<u64, u64>> {
    let [count] = capture_line(reader, "LOCAL_WORDS")?;
    if count > 4096 {
        return Err("fetched recovery exceeds the local word capture limit".into());
    }
    let mut words = BTreeMap::new();
    for _ in 0..count {
        let [address, data] = capture_line(reader, "LOCAL_WORD")?;
        if address % 8 != 0
            || address >= u128::from(LOCAL_BYTES)
            || words.insert(word(address)?, word(data)?).is_some()
        {
            return Err("invalid fetched local word capture".into());
        }
    }
    Ok(words)
}

fn load(writer: &mut impl Write, image: &ScalarFetchImage, epoch: u128) -> std::io::Result<()> {
    let layout = image.handler();
    writeln!(
        writer,
        "{epoch:x} {:x} {:x} {:x} {:x} {:x}",
        image.words().len(),
        layout.map_or(0, |h| h.entry),
        layout.map_or(0, |h| h.user_words),
        layout.map_or(0, |h| h.stack_floor),
        layout.map_or(0, |h| h.stack_top)
    )?;
    for word in image.words() {
        writeln!(writer, "{word:08x}")?;
    }
    for (&ret, &restart) in image
        .return_permissions()
        .iter()
        .zip(image.restart_permissions())
    {
        writeln!(writer, "{ret:08x} {restart:08x}")?;
    }
    writer.flush()
}

/// Run the trusted repository Icarus bench built for `V1_ERET=1`, with its
/// ordinary trace and initial-memory options. The driver transfers the exact
/// verified code and complete permission maps over the same private pipe used
/// for return decisions; an approval cannot be supplied as bench input data.
/// The caller selects the trusted bench binary and working directory.
pub fn run_checked_vvp(approval: &VerifiedDeployment, bench: &mut Command) -> Result<String> {
    let image = ScalarFetchImage::from_verified_for(approval, FetchProfile::CheckedReturn)?;
    let input = AnalysisInputs::new(approval.images()[0].image(), approval.profile())
        .and_then(|input| input.with_control_proposals(approval.control_proposals()))
        .map_err(|e| e.to_string())?;
    let epoch = u128::from(
        EPOCHS
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| "fetched host installation epochs exhausted")?,
    );
    let mut child = bench
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("start fetched return backend: {e}"))?;
    let mut writer = std::io::BufWriter::new(child.stdin.take().unwrap());
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let result = (|| {
        load(&mut writer, &image, epoch).map_err(|e| format!("load fetched return image: {e}"))?;
        service(approval, &input, &image, epoch, &mut reader, &mut writer)
    })();
    drop(writer);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let output = result?;
    if !status.success() {
        return Err(format!(
            "fetched return backend stopped with {status}: {}",
            output.lines().last().unwrap_or("empty trace")
        ));
    }
    Ok(output)
}

fn service(
    approval: &VerifiedDeployment,
    input: &AnalysisInputs<'_>,
    image: &ScalarFetchImage,
    epoch: u128,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
) -> Result<String> {
    let options = VerificationOptions::default();
    let mut output = String::new();
    let mut line = String::new();
    let mut booted = false;
    let mut anchor = None;
    let mut denied = None;
    while reader.read_line(&mut line).map_err(|e| e.to_string())? != 0 {
        if line.starts_with("RTL_BOOT ") {
            if booted || fields::<1>(&line, "RTL_BOOT")? != [epoch] {
                return Err("fetched backend did not start the exact installation epoch".into());
            }
            booted = true;
        } else if line.starts_with("RTL_RESUME ") {
            if !booted || denied.is_some() {
                return Err("fetched return attempted outside the live installation".into());
            }
            let point = Point::read(&line, reader)?;
            if point.epoch != epoch {
                return Err("fetched suspension belongs to a stale installation epoch".into());
            }
            let (state, banks) = point.project(input, image)?;
            if point.anchor {
                if anchor.is_some() {
                    return Err("fetched backend replaced its live suspension".into());
                }
                let saved = ResumeAnchor::from_backend(
                    input,
                    state,
                    &banks,
                    BTreeMap::new(),
                    u128::from(point.cycle),
                    epoch,
                    &options,
                )
                .map_err(|e| e.to_string())?;
                anchor = Some((point.fault, saved.for_context(CONTEXT)));
            } else {
                let (original, saved) = anchor.take().ok_or("missing fetched suspension anchor")?;
                if original != point.fault {
                    return Err("fetched backend changed its saved fault identity".into());
                }
                let capture = ResumeCapture::from_backend(
                    input,
                    state,
                    banks,
                    BTreeMap::new(),
                    &saved,
                    u128::from(point.cycle),
                    epoch,
                    &options,
                )
                .map_err(|e| e.to_string())?;
                let view =
                    ResumeStateView::new(&capture, CONTEXT, None).map_err(|e| e.to_string())?;
                match validate_resume(
                    input,
                    &approval.evidence().resume_contracts,
                    &view,
                    &options,
                ) {
                    Ok(authorized)
                        if authorized.image_epoch() == epoch
                            && authorized.capture_digest() == capture.digest()
                            && authorized.pc() == point.epc =>
                    {
                        writeln!(writer, "{epoch:x} {:x}", point.cycle)
                            .map_err(|e| e.to_string())?;
                        output.push_str(&format!(
                            "CHECKED_RESUME {} {} {} {:?}\n",
                            point.cycle,
                            point.pc,
                            point.epc,
                            authorized.kind()
                        ));
                    }
                    outcome => {
                        writeln!(writer, "0 0").map_err(|e| e.to_string())?;
                        denied = Some((
                            format!("RESUME_DENIED {} {}", point.cycle, point.pc),
                            outcome.err().map_or_else(
                                || "fetched return authorization binding mismatch".to_string(),
                                |e| e.to_string(),
                            ),
                        ));
                    }
                }
                writer.flush().map_err(|e| e.to_string())?;
            }
        } else {
            output.push_str(&line);
            if let Some((held, error)) = &denied
                && line.trim_end() == held
            {
                return Err(format!("{held}: {error}"));
            }
        }
        line.clear();
    }
    if !booted {
        return Err(format!(
            "fetched backend did not report installation: {}",
            output.trim_end()
        ));
    }
    if denied.is_some() {
        return Err("fetched backend failed to confirm a denied return was held".into());
    }
    Ok(output)
}
