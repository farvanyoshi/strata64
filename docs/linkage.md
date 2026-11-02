# Scalar linkage contract, version 1

This increment keeps the existing scalar instruction encodings and executable
container. It adds a deliberately bounded ELF64 relocatable-object format and
whole-program LLVM translation-unit linkage. It is not an LLVM MC object writer
or a native external-call ABI.

## Code objects

`strata object input.s output.o [--profile NAME]` assembles one nonempty text
section. Labels are local unless declared with `.global name` (also `.globl`);
`.extern name` declares an imported code symbol. Definitions must name bundle
starts. Local labels are scoped to their object; global definitions are strong
and unique. Numeric local labels remain supported. Symbol expressions may add
or subtract an integer **syllable** offset, for example `target+2`.

Files are little-endian ELF64 ET_REL, private machine 0xff64, with `.text`,
`.symtab`, `.strtab`, `.rela.text`, `.strata.profile` and `.shstrtab` sections.
The canonical version-1 layout has no optional sections or padding extensions.
The section-header table is last, with seven 64-byte entries (null plus the six
named sections in the order above). The 40-byte `.strata.profile` stores magic
`STRATAO1`, ABI version 1, common ISA fingerprint, profile ID and profile descriptor
fingerprint as five consecutive eight-byte fields. Symbol entries are 24 bytes,
local symbols precede globals, and names are sorted within each binding. RELA
entries are 24 bytes sorted by instruction offset; unlinked text placeholders are
zero. Reserved fields, padding, section names and string tables are canonical.

Symbol values and relocation offsets/addends in ELF are **bytes**, divisible by
four. `.strata.profile` binds the common ISA fingerprint and exact target
ID/descriptor fingerprint. Object ABI version 1 is separate from ISA versioning.

Relocations 1/2 are signed PC-relative branch18/check12 immediates; type 3 is native Call18 and uses the branch18 displacement. The PC base
is the end of the containing bundle, including its other operations and extension
syllables. Symbolic immediates are zero in unlinked text. No absolute-address,
data, pointer, weak, archive, dynamic-link or relaxation relocation is defined.
Numeric branch displacements must already target a bundle inside the object.
Objects undergo structural/feature validation; timing across unresolved edges
can only be established after linking.

## Linking and inspection

`strata link a.o b.o -o program.elf [--entry SYMBOL] [--profile NAME]` concatenates
complete bundles in input order, resolves imports and applies relocations. All
objects must bind the same exact profile. An optional entry symbol adds one
ordinary branch at syllable zero; the executable container's entry remains zero.
Without that option, execution starts at the first object's first bundle. There
is no automatic halt, gap or quiet point between objects. Scheduling across an
object boundary is the program's responsibility and is checked from executable
bytes by the final verifier. Local symbol resolution precedes global lookup.

Malformed metadata, conflicting definitions/declarations, unresolved imports,
wrong relocation sites, range overflow and targets inside bundles/extensions are
errors. Final verification also enforces RAW/WAW/resource safety, including
hazards introduced across object boundaries. The normal loader verifies again.

`strata symbols input.o` inspects canonical objects. Linking emits an informational
`.map` sidecar with profile/code fingerprints, object offsets and qualified
symbol addresses in syllables. It is not a verification certificate. Existing
`link a.s b.s -o output.elf` source concatenation remains supported; source and
object inputs cannot be mixed in one invocation.

## Separate translation units

`strata compile-units ENTRY output.elf unit.c helper.rs more.ll [--profile NAME]
[--inline]` invokes the existing compatibility frontends separately, links their
typed LLVM modules, then performs one whole-program allocation/scheduling pass.
Direct calls are the default; `--inline` selects the existing inlining ABI.
Internal symbols are renamed by LLVM; external function/global declarations
must agree in type and functions must agree in calling convention. Each input's
memory layout is checked before LLVM can merge/normalize it. Strong duplicates
and unresolved reachable definitions fail. Rust cross-language exports require
explicit unmangled C-compatible scalar signatures.

The output includes assembly, a relocatable whole-program code object and a
link map. This enables C/Rust/IR source modularity, not independently generated
STRATA machine-code functions with linkable return dispatchers. Independent native C/Rust function objects still require separate code/data
emission and compiler/MC integration; the native b0 ABI itself is now available. Runtime globals
and call continuations are laid out only after LLVM linkage; boot initialization
occurs once. No host functions or libraries are executed or silently substituted.


The standalone LLVM linkage entry point is
`build/strata-llc --link output.ll unit1.ll unit2.ll...`. It validates inputs before
writing the linked module; the normal backend command lowers that module. This
is independent of the Rust code-object linker. `compile-units` drives both stages
and publishes its artifact set only after semantic checks succeed. I/O errors
are still ordinary filesystem errors, not an atomic multi-file transaction.


Version 0.9 adds --native-calls to compile-units and version 0.10 adds --regalloc
spill-all|block-local|global. Their use does not change this source-linkage
boundary: LLVM modules link before target allocation/emission. The code-object
ABI remains 1, with exact updated ISA fingerprints. Native executable metadata
is derived after final linking, including any entry prefix, and is serialized in
STRATA02 when no prepared/counted extension is used. Version 0.11 adds Prep40 relocation 4 and STRATA03 for those extensions; baseline native-free output remains STRATA01. See native-calls.md/allocation.md.
