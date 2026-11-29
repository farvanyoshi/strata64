# Trusted fetched V1 staged activation

`FetchedActivation<T>` connects the V1 `Installer` to a trusted
`ActivationTransport`. It accepts one independently verified shared image
for core 0, context 0, using the fetched instruction-staging profile. The
candidate retains every resident code region and adds one contiguous suffix
without changing the deployment geometry. The reset entry can stay at its
resident bundle or move to a declared bundle in the suffix. The candidate
has code regions without initialized data or a trap handler. The transport
must attest that reset local memory is already available.

Stage input comes from trusted accepted issue and consuming wait signals.
One observation carries the old wait's byte slice and successful publication
followed by any new allocation on the same edge. The adapter checks the
epoch, tag generation, source, extent, and contiguous byte order. It retains
at most one consumed receipt for each of the two hardware tags. Any later
physical write into that interval retires the receipt, including a private
write whose wait subsequently fails. A newer allocation of the same tag
also retires its earlier receipt. A zero-size transfer needs no staging
observation and creates no receipt.

Activation uses the whole receipt identity, including its epoch. A tag
generation can repeat after a reboot. The installer matches the receipt
against the fresh approval, confirms the exact overlay bytes and source,
and requires stopped, quiescent state with an empty continuation set. The
transport reads back the consumed bytes at that boundary before receiving
the append transaction. The transaction contains the observed revision,
old installation identity and extent, next identity and reset entry,
verified extent and append bytes, and the complete return bitmap.

The transport compares the same boundary under exclusion at commit. It
publishes the new code extent, reset entry, epoch and return map together
and invalidates fetch, preparation, loop and staging state. A rejected
transaction preserves the previous executable and its permissions.
Transport revisions must include intervening publication and mutation.
The transport supplies physical state and remains responsible for
exclusive access, correct readback and atomic commit.

The Rust fixtures use a controlled transport and verify the installer path,
including byte corruption, epoch reuse, arbitrary declared suffix entries,
and failure before commit. The RTL transport fixture reads staged bytes
through the synchronous instruction SRAM port and runs the verified suffix
under a fresh epoch. It compares issued PCs and cycles, final registers, and
local memory with both V1 reference engines. Its suffix calls and returns
through a continuation enabled by the new permission map.

The full-capacity coarse synthesis check covers sixteen instruction banks
with two synchronous read ports each and two 4 KiB return maps. Stopped
readback uses the primary instruction port. Device timing, fit, and the
physical host transport require board validation.

```sh
cargo test --offline --test v1_fetched_activation --test v1_fetched_activation_rtl
python3 scripts/synthesize_core.py --v1-ifetch-activate
```
