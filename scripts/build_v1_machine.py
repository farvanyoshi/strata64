"""Generate LLVM post-allocation descriptors from the normative V1 catalog."""
import re
import shutil
import subprocess


def generate(build, include, instructions):
    tool = shutil.which("llvm-tblgen-22") or shutil.which("llvm-tblgen")
    if not tool or "version 22." not in subprocess.check_output([tool, "--version"], text=True):
        raise SystemExit("LLVM 22 TableGen is required for the V1 machine backend")
    banks = [("R", 64, "i64", 64), ("V", 32, "v4i64", 256), ("P", 32, "i1", 8),
             ("B", 8, "i64", 64), ("Prep", 8, "i64", 64), ("Async", 16, "i64", 64),
             ("Dma", 8, "i64", 64), ("Lc", 1, "i64", 64)]
    td = ['include "llvm/Target/Target.td"',
          "def StrataInstrInfo : InstrInfo;",
          "def Strata : Target { let InstructionSet = StrataInstrInfo; }",
          'class V1Reg<string n, bits<16> e> : Register<n> {'
          ' let Namespace = "Strata"; let HWEncoding = e; }']
    maps = ["enum class V1Bank { " + ", ".join(b[0] for b in banks) + " };",
            "static Register v1Register(V1Bank bank, unsigned index) {",
            "  switch (bank) {"]
    for bank, count, vt, align in banks:
        td.extend(f'def {bank}{i} : V1Reg<"{bank.lower()}{i}", {i}>;' for i in range(count))
        td.append(f'def {bank}RC : RegisterClass<"Strata", [{vt}], {align},'
                  f' (sequence "{bank}%u", 0, {count - 1})>;')
        maps.extend([f"  case V1Bank::{bank}: {{",
                     "    static constexpr unsigned ids[] = {"
                     + ", ".join(f"Strata::{bank}{i}" for i in range(count)) + "};",
                     "    require(index < std::size(ids), \"V1 MachineInstr register out of range\");",
                     "    return ids[index];", "  }"])
    maps.extend(["  }", '  llvm_unreachable("unknown V1 register bank");', "}"])
    td.extend(["defm : RemapAllTargetPseudoPointerOperands<RRC>;",
               'class V1Op : Instruction { let Namespace = "Strata";'
               ' let OutOperandList = (outs); let InOperandList = (ins variable_ops);'
               ' let AsmString = ""; let Pattern = []; let hasSideEffects = 1; }'])
    td.extend(["def V1AllocOperands : V1Op;", "def V1FrameAddress : V1Op;"])
    maps.append("static constexpr unsigned V1MachineOpcodes[] = {")
    for row in instructions:
        op = "V1_" + re.sub(r"[^a-zA-Z0-9_]", "_", row["name"])
        reads = row["reads"]
        writes = row["writes"]
        flags = []
        if any("bytes" in item for item in reads) or row["name"] in ("ldg.async", "dma.copy"):
            flags.append("let mayLoad = 1;")
        if any("bytes" in item for item in writes) or row["name"] == "dma.copy":
            flags.append("let mayStore = 1;")
        td.append(f"def {op} : V1Op {{ {' '.join(flags)} }}")
        maps.append(f"  Strata::{op},")
    maps.append("};")
    source = build / "StrataV1.td"
    source.write_text("\n".join(td) + "\n")
    (build / "v1-machine-map.h").write_text("\n".join(maps) + "\n")
    for part, flag in [("Register", "register-info"), ("Instr", "instr-info")]:
        subprocess.run([tool, "-I", str(include), f"-gen-{flag}", str(source),
                        "-o", str(build / f"StrataV1{part}Info.inc")], check=True)
