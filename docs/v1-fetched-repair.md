# Fetched V1 supervisor repair window

The [repair profile](../profiles/rtl-v1-repair-fetch.json) extends the
terminal-handler profile with CTXSEL, CTXDATA, CTXPOISON, EPC and TSTATUS
access. Handler writes require a drained boundary. A valid selector names
a **physical** saved scalar, vector chunk, predicate, branch register or
counter. Scalar and vector data repairs clear their poison bit. An explicit
poison write can change it afterward. The immutable r0 and p0 discard
repairs. A repaired scalar loses its ACT identity. A repaired branch
register loses its associated prepared target.

The trusted loader derives a complete 4 KiB bitmap of executable bundle
starts. The stopped-state host loads it with code and the return map.
An EPC write checks the bitmap and code bounds before changing the proposed
restart PC. TSTATUS accepts its two defined bits. The original fault PC,
cause and readiness record remain independent of the edited candidate
state. The [checked-return profile](v1-fetched-eret.md) adds verified
quiet returns for a restricted subset.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_handler_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-repair
python3 scripts/check.py --native-frontends
```

The verified fixtures compare both banks with the reference engines after
scalar, vector, predicate, branch and counter repairs. Negative cases
exercise missing and reserved selectors, an invalid predicate value, and
an EPC pointing into an extension. The verifier rejects unsafe schedules,
and focused raw-input tests check that hardware faults leave the saved
bank unchanged. The synthesis report records the asynchronous restart
bitmap lookup and selector width.
