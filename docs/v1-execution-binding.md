# Execution-content identity, format 2

`AnalysisInputs::execution_content_identity()` deterministically derives a
SHA-256 identity from inspected execution inputs. It excludes claimed resume
digests, avoiding a cryptographic fixed point when a derived resume
contract binds this identity. It does not check those claims, grant execution
approval or authorize a repaired resume. The existing `AnalysisIdentity` still
binds the complete exact ELF identity, including every claimed digest.

The hash input is this ordered binary projection. All integers are unsigned
little-endian at the stated width; hashes are raw 32-byte values; Boolean flags
are one byte, 0 or 1. Counts and PCs are u64. Counted arrays have no padding.

1. Literal ASCII `STRATA64-EXECUTION-CONTENT` followed by one zero byte; u32
   format version 1.
2. Catalog hash, profile hash, SHA-256 of UTF-8 `strata64-baremetal-v1`, deployment
   hash, proof-input hash and analysis-environment hash, in that order. Environment
   binds the state-model revision and any declared external control intentions.
3. Entry PC; region count; then each region in inspected region-ID order:
   u32 ID, executable/supervisor/writable Boolean flags in that order, u64 base,
   u64 materialized byte length and SHA-256 of all materialized bytes. Executable
   bases are syllable PCs; other bases are byte addresses, as in STRATA04.
4. Four counted PC arrays, in this order: independently decoded native-call
   targets, legal return continuations, preparation targets, indirect targets.
   Each array is sorted and unique.
5. Handler count and sorted handler PCs. Only `claimed_resume_digest` is omitted.
6. Overlay count; for each overlay in its inspected declaration order: u32 region
   ID, u64 global source, u64 byte count, content hash, counted sorted entry PCs.

ELF file offsets/padding and the division between file bytes and a zero-fill tail
are excluded. Equal materialized bytes with equal execution attributes may share
this content identity while retaining different exact image identities. Changed
code, data, BSS contents/length, addresses, flags, entry declarations, control sets,
handler PCs, overlay sources/entries, deployment, proofs or environment change it.

The API returns a read-only identity with a format version and digest. There is
no parser accepting a purported identity as authority. The [format-6 resume producer](v1-resume-contracts.md) binds this version and
a complete checked-state payload; fresh derivation rejects stale digest claims.
Concrete resume matching and public immutable approval construction are
implemented. See [the verifier acceptance](v1-final-acceptance.md).

Tests vary resume claims, handler entries, materialized bytes, code, addresses,
read-only flags, file/zero-fill boundaries, deployment, annotations, overlay
declarations and control intentions. Equal content never permits reusing inferred
facts across unequal full `AnalysisIdentity` bindings.

For a joint deployment, prepend a separate envelope: literal ASCII
`STRATA64-JOINT-CONTENT-2` followed by zero, u64 member count, then for each
ascending assigned core its u8 core number and the raw 32-byte digest of the
format-2 projection above for that member. Embedded deployment and environment
hashes bind the entire shared contract and control proposals in every projection.
This envelope permits different code at the same PC without conflating identities.
Paths are not part of the identity; exact member digests and core assignments
remain separately bound in `AnalysisIdentity`. See [Step 4](v1-approval-design.md).
