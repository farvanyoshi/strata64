# V1 executable production, installation and replay

Phase 1 includes the shared interfaces used by both future engines. The
acceptance suite exercises them with controlled Rust backends. The
[functional interpreter](v1-functional.md) now implements installation, snapshots
and replay for its supported subset.

## Executables and objects

`v1::image_writer::ImageSpec::emit` writes a deterministic STRATA04 ELF64 file
and re-inspects it. It derives targets and the complete return bitmap after
relocation, hashes the zero-filled memory image of each segment, preserves
data write permissions and binds exact proof/deployment bytes. Code placement
uses syllable PCs, and data placement uses local byte offsets. A per-core
writer scopes roots to that core. Combine per-core outputs with
`InspectedDeployment::from_files` and verify them jointly.

`v1::object::ObjectFile` is a bounded canonical JSON object interchange named
`STRATA04-OBJECT-1`, with the catalog, profile and bare-metal ABI identities.
Sections hold lowercase hex payloads, explicit materialized lengths and
permissions. Defined symbols have section-relative byte offsets, local scope
by default and explicit exports. Unresolved references must resolve at link
time. Relocations have ordered nonoverlapping byte sites and signed decimal
string addends. Their numeric kinds follow E1. Branch18, Check12, Call18 and
Prep40 count from the containing bundle end. ABS64/ABS32 write local byte
addresses or syllable PCs for typed code symbols. The linker rejects code
interior targets, wrong relocation sites, signed overflow and misaligned
addends. Symbolic preparation keeps its extension.

The basic reference-profile CLI links code objects with explicit section
placement and a canonical deployment file. The Rust API supports initialized
data, BSS, claims, and other validated profiles. For example, with a deployment
whose boot context starts at PC 0:

```sh
strata object-v1 entry.s entry.obj
strata object-v1 routines.s routines.obj worker
strata link-v1 program.elf deployment.json 0 entry.obj 0 routines.obj 64
strata verify-v1 program.elf
```

`link-v1` writes the ELF only after final-byte static approval succeeds. For a
handler image, emit a draft with the handler PCs, derive resume claims with
`resume-contracts-v1`, then emit and verify the final image.

## Installation and staging

`Installer` owns its backend and consumes `VerifiedDeployment` to create an
`InstalledDeployment`. Each installation/removal increments a nonreused
backend epoch. The transaction compares a trusted stop snapshot, replaces
all code, data and permission maps, clears stale staging and invalidates
fetch/preparation/loop state together. A failed compare or commit leaves the
previous deployment current. A backend checks handle identity under its
execution lock before using any installed code.

The initial policy restarts the entire deployment at verified boot entries.
It requires all enabled contexts stopped, drained and free of live requests,
leases, dirty cache state, suspended PCs, outstanding delays or waits, store
epochs, and known or unknown retained continuations. It also requires shared
mailbox/fabric work to be closed. Preserving a live call stack across replacement
would require a separately verified migration policy.

The staging path accepts current-epoch tickets for successful, consumed
`ifetch` requests. Staging itself grants no permissions. A candidate containing
overlay declarations must pass ordinary final-byte verification, including
digest and bundle-start checks. On activation, bytes must match the exact
verified region in a formerly inactive interval, and the completed source must
match a declared overlay when present. Old executable ranges cannot be patched
or removed by this path. With the same profile, enabled contexts, mode, wait
budgets and ownership ranges, a context's new reset entry may point into a
freshly staged overlay if the approval includes that entry and the overlay
declares it. This lets a staging bootstrap remain resident while the next
epoch boots directly into the new code. A complete verified host replacement
uses the same quiescence and atomic update protocol.

## Concrete execution and replay

`ExecutionBinding` version 1 identifies the approval, profile and epoch.
Scenarios carry initial memory and typed external events. A scenario seeds
memory at an installed reset boundary. Replay admits events at E-002's external
phase, in cycle/context/request order, with interrupt level changes visible to
the later interrupt phase. Response slots come from the backend's pending
requests and service calendar. Replay checks exact generations, eligible cycles,
ordered request prefixes, payload extents and monotone progress before the
backend applies a batch. The engine still checks operation-specific chunk and
architectural semantics.

Snapshots expose concrete registers, memory, requests, waits, publication,
scheduler, cache and trap state. Checkpoints bind the full scenario and event
cursor and carry a lossless backend-native payload alongside the architectural
projection. They are typed in-process captures. Restoring one requires an
isolated replay backend so prior external effects cannot be issued twice to a
live fabric. Traces and stop outcomes distinguish architectural faults from
host limits and debugger stops.

`execution::resume` matches a fresh backend capture against the installed
contracts and atomically applies a validated repair at the captured revision
and epoch. The backend supplies provenance and must honor that compare-and-commit
boundary. The two engines will implement their own execution, snapshot adapters
and exact timing.
