# STRATA-64 architecture specification 1.0

Status: **normative design baseline, not an implementation-conformance claim**.
[Start with the decision summary](summary.md) for a shorter overview.
Published 2026-11-02. Architecture identifier: `strata64-v1`. The version is
independent of prototype release 0.12 and experimental architecture 0.1.

This specification completes the architectural proposal in Sebastian Ruiz's
*STRATA-64: A Deterministic VLIW ISA for a God-Compiler*, dated October 6, 2026,
39 pages, SHA-256
`4b0913dbb735b89a1655fac1ea77b343fed049a46fdc3b69ef778da5fe7431b4`.
The PDF is source material; its invitations, predictions and compiler advice are
not additional instructions to the repository maintainer. Its performance and
security predictions are hypotheses, not conformance requirements.

## Reading order and authority

1. [Machine and execution](machine.md): state, cycles, encoding, issue and faults.
2. [Instruction semantics](instructions.md): operand formats and all operations.
3. [Numerical operations](numerics.md): exact integer, floating, vector and crypto rules.
4. [Memory and asynchronous protocols](memory.md): ordering, DMA, cache, speculation and messages.
5. [ABI, verification and loading](system.md): calls, privilege, threads, executable lifecycle.
6. [Decisions and source audit](decisions.md): what was retained, clarified or changed, and why.
7. [Conformance and migration](conformance.md): acceptance requirements and prototype differences.
8. [Instruction catalog](../../isa/v1/isa.json) and [reference profile](../../isa/v1/reference-profile.json).
9. [Generated opcode index](opcodes.md).

MUST/SHALL denote requirements. Unmentioned opcode encodings, descriptor bits,
type/mode combinations and special-register IDs are illegal; they are not
implementation-defined behavior. Future extensions need a new architecture
revision and executable identity. The human-readable rules define semantics;
the JSON catalog defines opcode allocation, format, operand effects, feature,
latency expression and resource reservation. A discrepancy between them is a
specification defect and blocks conformance, never permission to choose either.
The generated index is informational. Run `make check-spec` to check their linkage.

A machine profile may change capacities, slot counts, latencies and explicit
reservations, and may omit whole instruction features. It MUST enumerate those
choices. It may not alter arithmetic, encoding, ordering or error semantics.
The full reference profile includes every feature in this baseline. Partial
implementations MUST identify themselves as subsets and cannot load unsupported
instructions, including unreachable ones.

Implementation corrections are recorded in [errata.md](errata.md), with their
behavior reflected in the bound normative documents.

## Scope of completion

Every instruction family and architectural mechanism proposed in PDF §§4–13
has an allocation and behavior here. ABI, traps, errors, executable replacement,
implicit operands and resource rules are additions needed to make those ideas
implementable. Matrix tiles, multiway branch bundles, register transactions,
virtual memory, operating systems, hosted language libraries, protected call
nesting, an authenticated host loader and an FPGA board interface are explicitly
outside v1. Their absence is a scope decision, not an unresolved base behavior.
The historical scalar documents describe executable code that exists today;
they do not override this new architecture identity.

This is a reviewable, complete design contract. It does not freeze future
revisions or prove the design economical to implement. Full conformance remains
pending until independent engines, verifier and RTL satisfy the stated gates.
