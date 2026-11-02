# Architecture baseline validation — 2026-11-02

The normative design baseline is [architecture1.0](../docs/spec/README.md).
This report distinguishes document/catalog checks from implementation evidence.

Passed this run:

- Source PDF SHA-256 checked against the39-page input identified by the baseline.
- `make check-spec`:163 unique allocations within64/class,52 complete format
  records,all historical opcode allocations retained,two literal PDF words,
  signed6/12/18/34/40/62 boundaries,Prep40 splits,compact vector post increment,
  core-to-fixed-thread distances and explicit post destination latency.
- Five deliberately invalid catalog/profile mutations rejected.
- Six normative document hashes validated,relative links/index current.
- Independent heterogeneous exact-integer dot simulation for11 positive trip
  counts,physical read/write readiness and issue-bound rotating destinations;
  512 vector trips reproduce534 microkernel cycles. This is not encoded FP.
- `cargo test --offline`:all83 existing integration tests passed,including
  fetched-core fault/retry checks invoked by those tests.
- `python3 scripts/generate_isa.py --check`,Python syntax compilation,and
  `git diff --check` passed.

No simulator/compiler/RTL feature was added. The full31-stage v0.12 report and
hardware synthesis reports are retained as previous scalar implementation
evidence; they were not rerun or relabeled as full-v1 conformance. No new RTL
lint/synthesis run is needed for unchanged RTL. Full-v1 encoders,models,verifier,
compiler/runtime and hardware remain future implementation work.

The portable machine-readable [spec report](specification-report.json) is
regenerated during packaging. Its optional `source_pdf_checked` flag describes
that particular portable check invocation;the explicit input-hash check above
was also run with `--source-pdf`. No artifact claims physical fit,Fmax,power or
board execution.
