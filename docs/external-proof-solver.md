# Optional external proof assistance — future improvement

The V1 verifier currently implements the self-contained `builtin` backend only.
Runtime selection is `--proof-solver builtin|external`, default `builtin`.
Explicit `external` requests fail with an unavailable-backend diagnostic; they
never silently fall back or produce approval. The Cargo feature name
`external-proof-solver` is reserved for the actual adapter. No empty feature is
introduced to imply that solver support exists.

## Intended integration

An external solver may discharge arithmetic, alias/disjointness and inductive
invariant obligations that the built-in range/congruence/affine analyses cannot
establish. It does not replace binary decoding, control-flow derivation, timing,
resource lifetime checks or runtime resume validation. A solver answer cannot
introduce extra executable targets, free tags, missing checks or trusted facts.
The built-in backend remains the default and supports deterministic offline builds.

Before enabling the adapter, implement and document:

- A pinned solver/tool version and digest, supported platforms, licensing and
  license notices; reproducible offline provisioning and optional packaging.
- A versioned query format with exact bit-vector/wrapping semantics and named
  code/deployment obligations, rather than a translation to unbounded integers.
- Explicit CPU/memory/query-size budgets; timeout, unknown, protocol error and
  unavailable tooling are rejection, never success or implicit fallback.
- Reproducible query/result transcripts bound to executable, catalog, profile,
  proof inputs, verifier version and solver identity/configuration.
- Validation of solver results through checkable proof certificates wherever
  available. An unchecked `sat`/`unsat` response is not independent proof checking;
  any remaining trusted adapter/solver assumptions must be stated explicitly.
- Positive/negative differential tests against built-in proofs and reduced
  exhaustive oracles, including forged responses and semantic translation bugs.
- Real Cargo feature `external-proof-solver`, dependency isolation, build/CLI
  diagnostics and capability reporting. Without the feature, requesting the
  backend must fail before verification begins.

This is a roadmap, not an implemented external verifier or an authentication
mechanism. The runtime spelling selects proof assistance inside the same unified
verifier; it never invokes a second tool that can bypass mandatory checks.
