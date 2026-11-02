# Full reference engine implementation

The requested implementation proceeds in four gated phases. Existing scalar
semantics stay in their experimental namespace; V1 support is separately exposed.
Execution logic and numerical algorithms remain independent between engines.

| Phase | Required gate | Current state |
|---|---|---|
| 1 shared foundation | Complete decoder, verifier, verified loading/deployment and interfaces | In progress: all163 opcode entries/52 formats decode, with typed effects; verification/loading remain |
| 2 functional interpreter | Every family plus memory/system behavior and independent oracles | Not started; blocked on phase 1 gate |
| 3 cycle/event simulator | Independent pipelines/events, differential timing/system agreement | Not started; blocked on phase 2 gate |
| 4 comprehensive testing | Full conformance, negative, numerical, replay and capacity suites | Not started; focused testing belongs to every earlier phase |

No new full-architecture execution claim is made until all gates pass. The new
architecture errata settle four wait budgets, simultaneous-cycle ordering and
independently derived resume contracts before either engine is expanded.

## Shared decoder increment

Catalog-backed V1 tables and separate typed decoding/encoding now cover all163
opcode entries, all100 conversion type pairs, legal typed modes, exact extension
words and implicit operand effects. Eight tests exercise535 positive instruction
variants, malformed descriptors, slot/extension limits, split post writebacks,
rotation and20,000 arbitrary-word inputs. All83 legacy tests and the eight new
tests pass; strict Clippy and generated-table checks pass. No V1 execution or
full-verifier/loading gate is claimed. Engine execution logic is not generated
or shared. Errata bytes are included in the normative catalog hash binding.
