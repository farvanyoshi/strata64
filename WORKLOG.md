# Fault handling increment

The v0.2 baseline is committed on main. Existing configured Git author identity is retained. Build artifacts stay ignored. Source archives explicitly exclude .git.

Planned commits:
1. Specify fault record, quiet handler entry, context preservation and restart contract.
2. Implement drain, handler dispatch and restart in both software engines; add differential tests.
3. Implement corresponding fetched-core trap control and a restart interface.
4. Add cross-model exception regressions, run acceptance/lint/synthesis, refresh documentation and reports.

Each milestone is committed after its relevant checks. Full ISA, interrupts and OS integration remain outside this scalar increment.
