//! Canonical complete joint facts. This code never calls inference normalization.
use super::super::{
    domain::WordRange,
    model::*,
    request::{Progress, RequestId},
    state::*,
    time::Countdown,
};
use super::*;
use crate::v1::{Bank, Register, deployment::RangeKind};
fn list<T>(xs: impl IntoIterator<Item = T>, f: impl FnMut(T) -> Json) -> Json {
    Json::Array(xs.into_iter().map(f).collect())
}
fn tries<T>(xs: impl IntoIterator<Item = T>, f: impl FnMut(T) -> Result<Json>) -> Result<Json> {
    Ok(Json::Array(xs.into_iter().map(f).collect::<Result<_>>()?))
}
fn maybe<T>(x: Option<T>, f: impl FnOnce(T) -> Result<Json>) -> Result<Json> {
    x.map(f).unwrap_or(Ok(Json::Null))
}
fn number(x: impl Into<u64>) -> Json {
    Json::Number(x.into())
}
fn count(x: usize) -> Json {
    Json::Number(x as u64)
}
fn boolean(x: bool) -> Json {
    Json::Bool(x)
}
fn text(x: &str) -> Json {
    Json::String(x.into())
}
fn range(x: WordRange) -> Json {
    list([x.min(), x.max(), x.stride()], number)
}
fn timer(x: Countdown) -> Json {
    let Countdown { lo, hi, residues } = x;
    list([lo, hi, residues], number)
}
fn context(x: ContextId) -> Json {
    list([x.core, x.thread], number)
}
fn condition(c: Condition) -> Json {
    o([
        ("opcode", text(c.opcode.spec().name)),
        ("left", number(c.left)),
        ("right", number(c.right)),
        ("positive", boolean(c.positive)),
        ("pc", count(c.pc)),
    ])
}
fn register(x: Register) -> Json {
    let Register { bank, index } = x;
    Json::Array(vec![text(bank_name(bank)), number(index)])
}
fn bank_name(b: Bank) -> &'static str {
    match b {
        Bank::Scalar => "scalar",
        Bank::Vector => "vector",
        Bank::Predicate => "predicate",
        Bank::Branch => "branch",
        Bank::Lc => "LC",
        Bank::Ec => "EC",
        Bank::Rrb => "RRB",
        Bank::Special => "special",
    }
}
fn kind(k: EntryKind) -> Json {
    text(match k {
        EntryKind::Bootstrap => "bootstrap",
        EntryKind::ControlFlow => "control-flow",
        EntryKind::HandlerAfterDrain => "handler-after-drain",
        EntryKind::Retry => "retry",
        EntryKind::AlternateQuiet => "alternate-quiet",
    })
}
fn execution(e: &Execution) -> Json {
    match e {
        Execution::Running => text("running"),
        Execution::Waiting => text("waiting"),
        Execution::Halted => text("halted"),
        Execution::Faulted => text("faulted"),
        Execution::DoubleFault => text("double-fault"),
        Execution::Delay(t) => o([("kind", text("delay")), ("remaining", timer(*t))]),
        Execution::Draining(t) => o([("kind", text("draining")), ("remaining", timer(*t))]),
        Execution::HandlerFetch(t) => {
            o([("kind", text("handler-fetch")), ("remaining", timer(*t))])
        }
        Execution::ResumeFetch(t) => o([("kind", text("resume-fetch")), ("remaining", timer(*t))]),
    }
}
fn progress(p: &Progress) -> Json {
    let Progress {
        confirmed,
        blocks,
        irreversible,
    } = p;
    o([
        ("confirmed", range(*confirmed)),
        ("blocks", boolean(*blocks)),
        ("irreversible", boolean(*irreversible)),
    ])
}
#[derive(Default)]
struct Symbols(BTreeMap<u32, (u64, i128, u64)>, BTreeMap<usize, usize>);
impl Symbols {
    fn affine(&mut self, a: Option<Affine>) -> Result<Json> {
        maybe(
            a,
            |Affine {
                 symbol,
                 offset,
                 scale,
             }| {
                let label = self.0.len() as u64 + 1;
                let (label, anchor, anchor_scale) =
                    *self.0.entry(symbol).or_insert((label, offset, scale));
                let delta = offset
                    .checked_mul(anchor_scale as i128)
                    .and_then(|a| {
                        anchor
                            .checked_mul(scale as i128)
                            .and_then(|b| a.checked_sub(b))
                    })
                    .ok_or_else(|| {
                        error(
                            "resume affine encoding",
                            "relative affine offset overflow",
                            "reject unrepresentable facts",
                        )
                    })?;
                Ok(Json::Array(vec![
                    number(label),
                    number(scale),
                    Json::String(delta.to_string()),
                    number(anchor_scale),
                ]))
            },
        )
    }
    fn dependencies(&self, ids: &BTreeSet<usize>) -> Json {
        let mut labels: Vec<_> = ids
            .iter()
            .map(|id| self.1.get(id).copied().unwrap_or(*id))
            .collect();
        labels.sort_unstable();
        list(labels, count)
    }
    fn value(&mut self, v: &Value) -> Result<Json> {
        let Value {
            range: r,
            poison,
            dependencies,
            affine,
        } = v;
        Ok(o([
            ("range", range(*r)),
            ("poison", boolean(*poison)),
            ("dependencies", self.dependencies(dependencies)),
            ("affine", self.affine(*affine)?),
        ]))
    }
    fn footprint(&mut self, f: &Footprint) -> Result<Json> {
        let Footprint {
            space,
            starts,
            bytes,
            write,
            affine,
        } = f;
        let space = match space {
            Space::Local(core) => o([("kind", text("local")), ("core", number(*core))]),
            Space::Instruction(core) => o([("kind", text("instruction")), ("core", number(*core))]),
            Space::Dram => text("DRAM"),
            Space::Shared => text("shared"),
        };
        Ok(o([
            ("space", space),
            ("starts", range(*starts)),
            ("bytes", number(*bytes)),
            ("write", boolean(*write)),
            ("affine", self.affine(*affine)?),
        ]))
    }
}
#[derive(Default)]
struct Encoder {
    ids: BTreeMap<RequestId, u64>,
}
impl Encoder {
    fn define(&mut self, id: RequestId) {
        let label = self.ids.len() as u64 + 1;
        self.ids.entry(id).or_insert(label);
    }
    fn id(&self, id: RequestId) -> Result<Json> {
        self.ids.get(&id).copied().map(number).ok_or_else(|| {
            error(
                "resume identity encoding",
                "reference has no deterministic definition",
                "retain complete checked identity relationships",
            )
        })
    }
    fn definitions(&mut self, s: &AnalysisState) {
        for c in s.contexts.values() {
            for b in std::iter::once(&c.bank).chain(c.suspended.iter().map(|u| &u.bank)) {
                for q in b.resources.tags.iter().chain(&b.resources.dma).flatten() {
                    if let Some(id) = q.identity {
                        self.define(id);
                    }
                }
            }
            if let Some(u) = &c.suspended {
                for d in &u.discarded {
                    self.define(d.identity);
                }
                if let Some(f) = &u.failure {
                    self.define(f.identity);
                }
            }
            for w in c
                .wait
                .iter()
                .chain(c.suspended.iter().filter_map(|u| u.wait.as_ref()))
            {
                self.define(w.identity);
            }
        }
        for queue in s.mailboxes.values() {
            for message in queue {
                self.define(message.identity);
            }
        }
        for object in &s.ownership {
            if let Some((_, _, request)) = object.state.transfer() {
                self.define(request);
            }
        }
    }
    fn wait(&self, w: &WaitFacts) -> Result<Json> {
        let WaitFacts {
            identity,
            pc,
            continuation,
            kind,
            destination,
            request,
            fence,
            original_budget,
            deadline,
            minimum,
            outcome,
            failure,
            message,
            publication,
        } = w;
        let mut fence = fence
            .iter()
            .map(|r| self.id(*r))
            .collect::<Result<Vec<_>>>()?;
        fence.sort_by_key(|j| j.number().unwrap());
        Ok(o([
            ("identity", self.id(*identity)?),
            ("pc", count(*pc)),
            ("continuation", count(*continuation)),
            (
                "kind",
                text(match kind {
                    WaitKind::Async => "async",
                    WaitKind::Dma => "DMA",
                    WaitKind::Mailbox => "mailbox",
                    WaitKind::Fence => "fence",
                }),
            ),
            (
                "destination",
                destination.map(register).unwrap_or(Json::Null),
            ),
            ("request", maybe(*request, |r| self.id(r))?),
            ("fence", Json::Array(fence)),
            (
                "original_budget",
                original_budget.map(number).unwrap_or(Json::Null),
            ),
            ("deadline", deadline.map(timer).unwrap_or(Json::Null)),
            ("minimum", timer(*minimum)),
            (
                "outcome",
                text(match outcome {
                    Outcome::Pending => "pending",
                    Outcome::Success => "success",
                    Outcome::External => "external",
                    Outcome::Deadline => "deadline",
                }),
            ),
            ("failure", maybe(*failure, |r| self.id(r))?),
            ("message", maybe(message.as_ref(), |m| self.message(m))?),
            ("publication", timer(*publication)),
        ]))
    }
    fn message(&self, m: &Message) -> Result<Json> {
        let Message {
            identity,
            sender,
            release,
            value,
        } = m;
        Ok(o([
            ("identity", self.id(*identity)?),
            ("sender", sender.map(context).unwrap_or(Json::Null)),
            ("release", maybe(*release, |r| self.id(r))?),
            ("value", Symbols::default().value(value)?),
        ]))
    }
    fn request(&self, q: &Request, symbols: &mut Symbols, order: u64) -> Result<Json> {
        let Request {
            leases,
            bytes,
            extent,
            work,
            status,
            eligible,
            operands,
            identity,
            release,
            site,
            operation,
            progress: p,
            action,
            order: _,
        } = q;
        let action = match action {
            TagAction::Ordinary => text("ordinary"),
            TagAction::Flush => text("flush"),
            TagAction::Fill { line, sets } => o([
                ("kind", text("fill")),
                ("line", line.map(number).unwrap_or(Json::Null)),
                ("sets", list(sets.iter().copied(), number)),
            ]),
        };
        Ok(o([
            ("leases", tries(leases, |f| symbols.footprint(f))?),
            ("bytes", number(*bytes)),
            ("extent", range(*extent)),
            ("work", range(*work)),
            ("status", number(status.bits())),
            ("eligible", boolean(*eligible)),
            ("operands", tries(operands, |v| symbols.value(v))?),
            ("identity", maybe(*identity, |r| self.id(r))?),
            ("release", maybe(*release, |r| self.id(r))?),
            ("site", count(*site)),
            ("operation", text(operation.spec().name)),
            ("progress", progress(p)),
            ("action", action),
            ("order", number(order)),
        ]))
    }
    fn bank(&self, b: &BankFacts) -> Result<Json> {
        let BankFacts {
            registers,
            resources,
            supervisor,
            handler,
        } = b;
        let RegisterFacts {
            scalar,
            vector,
            predicates,
            branch,
            exclusive,
            exhaustive,
            lc,
            ec,
            rrb,
            ready,
            ports,
            preparations,
        } = registers;
        let mut symbols = Symbols::default();
        let mut origin_defs: Vec<_> = resources.speculation.iter().collect();
        origin_defs.sort_by_key(|(_, s)| s.order);
        for (rank, (id, _)) in origin_defs.iter().enumerate() {
            symbols.1.insert(**id, rank + 1);
        }

        let registers = o([
            ("scalar", tries(scalar, |v| symbols.value(v))?),
            ("vector", tries(vector, |v| symbols.value(v))?),
            (
                "predicate",
                list(predicates, |p| {
                    let Predicate {
                        truth,
                        condition,
                        requirements,
                        dependencies,
                    } = p;
                    let condition = condition
                        .map(
                            |Condition {
                                 opcode,
                                 left,
                                 right,
                                 positive,
                                 pc,
                             }| {
                                o([
                                    ("opcode", text(opcode.spec().name)),
                                    ("left", number(left)),
                                    ("right", number(right)),
                                    ("positive", boolean(positive)),
                                    ("pc", count(pc)),
                                ])
                            },
                        )
                        .unwrap_or(Json::Null);
                    o([
                        ("truth", number(*truth)),
                        ("condition", condition),
                        (
                            "requirements",
                            list(requirements, |cs| list(cs, |c| self::condition(*c))),
                        ),
                        ("dependencies", symbols.dependencies(dependencies)),
                    ])
                }),
            ),
            ("branch", tries(branch, |v| symbols.value(v))?),
            ("LC", symbols.value(lc)?),
            ("EC", symbols.value(ec)?),
            ("RRB", number(*rrb)),
            (
                "exclusive",
                list(exclusive, |(a, b)| list([*a, *b], number)),
            ),
            (
                "exhaustive",
                list(exhaustive, |(a, b)| list([*a, *b], number)),
            ),
            (
                "pending",
                list(ready, |(r, t)| Json::Array(vec![register(*r), number(*t)])),
            ),
            (
                "ports",
                list(ports, |row| list(row.iter().copied(), number)),
            ),
            (
                "preparations",
                list(preparations, |p| {
                    p.as_ref()
                        .map(|Preparation { targets, age }| {
                            o([
                                ("targets", list(targets.iter().copied(), count)),
                                ("age", number(*age)),
                            ])
                        })
                        .unwrap_or(Json::Null)
                }),
            ),
        ]);
        let ResourceFacts {
            tags,
            dma,
            stores,
            commit,
            store_values,
            commit_values,
            commit_remaining,
            cache,
            act,
            act_possible,
            speculation,
        } = resources;
        let orders: BTreeSet<_> = tags.iter().chain(dma).flatten().map(|r| r.order).collect();
        let mut requests = |table: &[Option<Request>]| {
            tries(table, |q| {
                maybe(q.as_ref(), |q| {
                    self.request(q, &mut symbols, orders.range(..q.order).count() as u64 + 1)
                })
            })
        };
        let tags = requests(tags)?;
        let dma = requests(dma)?;
        let cache = cache
            .as_ref()
            .map(
                |Cache {
                     base,
                     line,
                     sets,
                     ways,
                     resident,
                     absent,
                     fresh,
                     remote,
                     occupied,
                     pinned,
                     dirty,
                     busy,
                 }|
                 -> Result<Json> {
                    Ok(o([
                        ("base", number(*base)),
                        ("line", number(*line)),
                        ("sets", number(*sets)),
                        ("ways", number(*ways)),
                        ("resident", list(resident.iter().copied(), number)),
                        ("absent", list(absent.iter().copied(), number)),
                        ("fresh", list(fresh.iter().copied(), number)),
                        (
                            "remote",
                            tries(remote, |(l, f)| {
                                Ok(Json::Array(vec![number(*l), symbols.footprint(f)?]))
                            })?,
                        ),
                        (
                            "occupied",
                            list(occupied, |(set, n)| list([*set as u64, *n as u64], number)),
                        ),
                        ("pinned", list(pinned.iter().copied(), number)),
                        ("dirty", list(dirty.iter().copied(), number)),
                        (
                            "busy",
                            list(busy, |(set, time)| {
                                list([*set as u64, *time as u64], number)
                            }),
                        ),
                    ]))
                },
            )
            .transpose()?
            .unwrap_or(Json::Null);
        let mut ordered_origins: Vec<_> = speculation.iter().collect();
        ordered_origins.sort_by_key(|(_, o)| o.order);
        let resources = o([
            ("tags", tags),
            ("DMA", dma),
            ("stores", tries(stores, |f| symbols.footprint(f))?),
            ("commit", tries(commit, |f| symbols.footprint(f))?),
            ("store_values", tries(store_values, |v| symbols.value(v))?),
            ("commit_values", tries(commit_values, |v| symbols.value(v))?),
            ("commit_remaining", number(*commit_remaining)),
            ("cache", cache),
            ("ACT_possible", list(act_possible.iter().copied(), number)),
            (
                "ACT",
                tries(
                    act,
                    |Act {
                         origin,
                         destination,
                         footprint,
                         valid,
                     }| {
                        Ok(o([
                            (
                                "origin",
                                origin.map(|id| count(symbols.1[&id])).unwrap_or(Json::Null),
                            ),
                            ("destination", number(*destination)),
                            ("footprint", symbols.footprint(footprint)?),
                            ("valid", boolean(*valid)),
                        ]))
                    },
                )?,
            ),
            (
                "speculation",
                tries(
                    ordered_origins,
                    |(
                        pc,
                        Speculation {
                            load,
                            slot,
                            order: _,
                            alias,
                            bounds,
                            checks,
                            destination,
                            footprint,
                            checked,
                            bounded,
                            recovered,
                        },
                    )| {
                        Ok(o([
                            ("identity", count(symbols.1[pc])),
                            ("load", count(*load)),
                            ("slot", number(*slot)),
                            ("alias", boolean(*alias)),
                            ("bounds", list(bounds.iter().copied(), count)),
                            ("checks", list(checks.iter().copied(), count)),
                            ("destination", number(*destination)),
                            ("footprint", symbols.footprint(footprint)?),
                            ("checked", boolean(*checked)),
                            ("bounded", boolean(*bounded)),
                            ("recovered", boolean(*recovered)),
                        ]))
                    },
                )?,
            ),
        ]);
        Ok(o([
            ("registers", registers),
            ("resources", resources),
            ("supervisor", boolean(*supervisor)),
            ("handler", boolean(*handler)),
        ]))
    }
    fn suspended(&self, u: &Suspended) -> Result<Json> {
        let Suspended {
            pc,
            origin_pc,
            handler_entry,
            bank,
            execution: e,
            wait,
            cause,
            failure,
            discarded,
            retryable,
            resume_entry,
            drain,
        } = u;
        let failure = maybe(
            failure.as_ref(),
            |FailedRequest {
                 identity,
                 dma,
                 tag,
                 site,
                 wait_pc,
                 operation,
                 bytes,
                 max_progress,
                 progress: p,
             }| {
                Ok(o([
                    ("identity", self.id(*identity)?),
                    ("DMA", boolean(*dma)),
                    ("tag", number(*tag)),
                    ("site", count(*site)),
                    ("wait_pc", count(*wait_pc)),
                    ("operation", text(operation.spec().name)),
                    ("bytes", number(*bytes)),
                    ("max_progress", number(*max_progress)),
                    ("progress", progress(p)),
                ]))
            },
        )?;
        let discarded = tries(
            discarded,
            |DiscardedRequest {
                 identity,
                 dma,
                 tag,
                 site,
                 discard_pc,
                 operation,
                 bytes,
                 max_progress,
                 status,
                 progress: p,
             }| {
                Ok(o([
                    ("identity", self.id(*identity)?),
                    ("DMA", boolean(*dma)),
                    ("tag", number(*tag)),
                    ("site", count(*site)),
                    ("discard_pc", count(*discard_pc)),
                    ("operation", text(operation.spec().name)),
                    ("bytes", number(*bytes)),
                    ("max_progress", number(*max_progress)),
                    ("status", number(status.bits())),
                    ("progress", progress(p)),
                ]))
            },
        )?;
        Ok(o([
            ("pc", count(*pc)),
            ("origin_pc", count(*origin_pc)),
            (
                "handler_entry",
                handler_entry.map(count).unwrap_or(Json::Null),
            ),
            ("bank", self.bank(bank)?),
            ("execution", execution(e)),
            ("wait", maybe(wait.as_ref(), |w| self.wait(w))?),
            ("cause", number(*cause as u8)),
            ("failure", failure),
            ("discarded", discarded),
            ("retryable", boolean(*retryable)),
            ("resume_entry", kind(*resume_entry)),
            ("drain", number(*drain)),
        ]))
    }
    fn state(&self, s: &AnalysisState) -> Result<Json> {
        let AnalysisState {
            identity: _,
            contexts,
            cores,
            ownership,
            mailboxes,
            stage,
            phase,
            policies,
            control_applied,
            ownership_receipts,
        } = s;
        let contexts = tries(
            contexts,
            |(
                id,
                ContextFacts {
                    pc,
                    entry,
                    bank,
                    execution: e,
                    wait,
                    suspended,
                    special,
                },
            )| {
                let SpecialFacts {
                    tvec,
                    epc,
                    retry,
                    alternate,
                    irq_mask,
                    irq_may,
                    irq_must,
                    budgets,
                    selector,
                } = special;
                let special = o([
                    ("TVEC", count(*tvec)),
                    ("EPC", count(*epc)),
                    ("retry", boolean(*retry)),
                    ("alternate", boolean(*alternate)),
                    ("irq_mask", number(*irq_mask)),
                    ("irq_may", number(*irq_may)),
                    ("irq_must", number(*irq_must)),
                    ("budgets", list(budgets.iter().copied(), number)),
                    ("selector", selector.map(number).unwrap_or(Json::Null)),
                ]);
                Ok(o([
                    ("context", context(*id)),
                    ("pc", count(*pc)),
                    ("entry", kind(*entry)),
                    ("bank", self.bank(bank)?),
                    ("execution", execution(e)),
                    ("wait", maybe(wait.as_ref(), |w| self.wait(w))?),
                    (
                        "suspended",
                        maybe(suspended.as_deref(), |u| self.suspended(u))?,
                    ),
                    ("special", special),
                ]))
            },
        )?;
        let cores = list(
            cores,
            |CoreFacts {
                 words,
                 pending_words,
                 partition_words,
                 owner,
                 cursor,
                 ports,
                 dma_available,
                 dma_cursor,
                 commit_used,
             }| {
                o([
                    ("owner", owner.map(number).unwrap_or(Json::Null)),
                    ("known_words", list(words, |(a, v)| list([*a, *v], number))),
                    (
                        "partition_words",
                        list(partition_words.iter().copied(), number),
                    ),
                    (
                        "pending_words",
                        list(pending_words, |(a, v)| list([*a, *v], number)),
                    ),
                    ("cursor", number(*cursor)),
                    (
                        "ports",
                        list(ports, |row| list(row.iter().copied(), number)),
                    ),
                    (
                        "DMA_available",
                        dma_available.map(number).unwrap_or(Json::Null),
                    ),
                    ("DMA_cursor", count(*dma_cursor)),
                    ("commit_used", list(commit_used.iter().copied(), boolean)),
                ])
            },
        );
        let ownership = tries(
            ownership,
            |OwnedObject {
                 core,
                 base,
                 bytes,
                 kind,
                 state,
             }| {
                let state = match state {
                    Ownership::Unknown => text("unknown"),
                    Ownership::Owned(id) => o([("owned", context(*id))]),
                    Ownership::Released { from, to, request } => o([(
                        "released",
                        o([
                            ("from", context(*from)),
                            ("to", context(*to)),
                            ("request", self.id(*request)?),
                        ]),
                    )]),
                    Ownership::Acquired { from, to, request } => o([(
                        "acquired",
                        o([
                            ("from", context(*from)),
                            ("to", context(*to)),
                            ("request", self.id(*request)?),
                        ]),
                    )]),
                    Ownership::Transferring { from, to, request } => o([
                        ("from", context(*from)),
                        ("to", context(*to)),
                        ("request", self.id(*request)?),
                    ]),
                };
                Ok(o([
                    ("core", number(*core)),
                    ("base", number(*base)),
                    ("bytes", number(*bytes)),
                    (
                        "kind",
                        text(match kind {
                            RangeKind::Stack => "stack",
                            RangeKind::Arena => "arena",
                            RangeKind::Globals => "globals",
                            RangeKind::Cache => "cache",
                            RangeKind::Trap => "trap",
                            RangeKind::Owned => "owned",
                        }),
                    ),
                    ("state", state),
                ]))
            },
        )?;
        let stage = match stage {
            Stage::Issue(core) => o([("issue", number(*core))]),
            Stage::Advance => text("advance"),
            Stage::Fixed => text("fixed"),
            Stage::External(n) => o([("external", count(*n))]),
            Stage::Latch(n) => o([("latch", count(*n))]),
            Stage::Interrupt(n) => o([("interrupt", count(*n))]),
            Stage::Publish(n) => o([("publish", count(*n))]),
        };
        let mut receipts = ownership_receipts
            .iter()
            .map(|r| self.id(*r))
            .collect::<Result<Vec<_>>>()?;
        receipts.sort_by_key(|j| j.number().unwrap());
        Ok(o([
            ("contexts", contexts),
            ("cores", cores),
            ("ownership", ownership),
            (
                "mailboxes",
                tries(mailboxes, |(id, q)| {
                    Ok(o([
                        ("context", context(*id)),
                        ("messages", tries(q, |m| self.message(m))?),
                    ]))
                })?,
            ),
            ("stage", stage),
            ("phase", number(*phase)),
            ("policies", list(policies.iter(), |s| text(s))),
            (
                "control_applied",
                list(control_applied.iter().copied(), count),
            ),
            ("ownership_receipts", Json::Array(receipts)),
        ]))
    }
}
pub(in crate::v1::verify) fn state(s: &AnalysisState) -> Result<Json> {
    let mut e = Encoder::default();
    e.definitions(s);
    e.state(s)
}
