# Fault handling increment

The v0.2 baseline is committed on main. Existing configured Git author identity is retained. Build artifacts stay ignored. Source archives explicitly exclude .git.

Planned commits:
1. Specify fault record, quiet handler entry, context preservation and restart contract.
2. Implement drain, handler dispatch and restart in both software engines; add differential tests.
3. Implement corresponding fetched-core trap control and a restart interface.
4. Add cross-model exception regressions, run acceptance/lint/synthesis, refresh documentation and reports.

Each milestone is committed after its relevant checks. Full ISA, interrupts and OS integration remain outside this scalar increment.

Completed host-serviced scalar milestones: saved record/contract, independent software drain/retry, RTL repair/resume, and five cross-model load/multiply scenarios. Software regressions also preserve async tags and open speculative epochs, finish an older commit, reject replacement code and permit retraps. ISA-dispatched handlers and interrupts remain future work. Final validation and report refresh follow in their own commit.

Validation completed: all ten acceptance stages, 49 Rust tests (including eight fault tests and five cross-model RTL restart scenarios), existing frontend/RTL regressions, strict lint and full-capacity coarse synthesis. Rebuild older executables for semantics revision 3.

## LLVM/backend increment

Next tested commits: (1) typed LLVM target/emitter and build tooling, (2) scalar local-memory frames/spills and PHI lowering, (3) frontend/runtime integration with positive and rejection tests, (4) software/RTL differential validation and evidence refresh. LLVM headers are extracted under ignored build/deps; system packages and Git remotes are unchanged.
