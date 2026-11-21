#pragma once

// Capture the selected, already allocated bundles in actual LLVM machine
// instructions. Explicit register operands carry their architectural bank.
// Effects without an encoded operand are implicit physical uses or defs.
class V1MachineStream {
  V1MCStream &Output;
  MachineFunction Function;
  MachineBasicBlock *Block = nullptr;
  std::vector<std::pair<StringRef, MachineBasicBlock *>> Blocks;

  void block(StringRef name) {
    Block = Function.CreateMachineBasicBlock();
    Function.push_back(Block);
    Blocks.emplace_back(name, Block);
  }

  struct Roles {
    std::optional<V1Bank> banks[4];
    unsigned writes = 0;
    SmallVector<Register, 10> uses, defs;
  };

  static Roles roles(const MCInst &operation, bool target) {
    using B = V1Bank;
    Roles result{};
    unsigned start = target ? 1 : 0;
    auto field = [&](unsigned n) { return unsigned(operation.getOperand(start+n).getImm()); };
    auto uses = [&](B bank, unsigned slot) { result.banks[slot] = bank; };
    auto defs = [&](B bank, unsigned slot) {
      result.banks[slot] = bank;
      result.writes |= 1u << slot;
    };
    auto implicitUse = [&](B bank, unsigned i) { result.uses.push_back(v1Register(bank,i)); };
    auto implicitDef = [&](B bank, unsigned i) { result.defs.push_back(v1Register(bank,i)); };
    auto name = V1MCNames[operation.getOpcode()];
    if (field(0)) uses(B::P,0);

    if (name == "movi") {
      defs(B::R,1);
    } else if (name == "mov" || name == "addi" || name == "popc" ||
               name == "clz" || name == "ctz" || name == "vbcast" ||
               name == "vred.add") {
      defs(name == "vbcast" ? B::V : B::R,1);
      uses(name == "vred.add" ? B::V : B::R,2);
    } else if (name == "ld.lsd" || name == "ld.lsw.u" || name == "ld.lsb.u" ||
               name == "vld") {
      defs(name == "vld" ? B::V : B::R,1);
      uses(B::R,2);
    } else if (name == "st.lsd" || name == "st.lsw" || name == "st.lsb" ||
               name == "vst") {
      uses(name == "vst" ? B::V : B::R,1);
      uses(B::R,2);
    } else if (name.starts_with("cmp.")) {
      defs(B::P,1);
      uses(B::R,2);
      uses(B::R,3);
      implicitDef(B::P,(field(1)+1)&31);
    } else if (name == "bget" || name == "bset") {
      defs(name == "bget" ? B::R : B::B,1);
      uses(name == "bget" ? B::B : B::R,2);
      if (name == "bset") implicitDef(B::Prep,field(1));
    } else if (name == "lc.get" || name == "lc.set" || name == "br.cloop") {
      if (name == "lc.get") defs(B::R,1);
      if (name == "lc.set") uses(B::R,2);
      if (name != "lc.set") implicitUse(B::Lc,0);
      if (name != "lc.get") implicitDef(B::Lc,0);
    } else if (name == "bprep" || name == "br.reg") {
      if (name == "bprep") {
        defs(B::B,1); implicitDef(B::Prep,field(1));
      } else {
        uses(B::B,1); implicitUse(B::Prep,field(1));
      }
    } else if (name == "br.call" || name == "br.ret") {
      for (unsigned i=0;i<8;++i) implicitUse(B::Prep,i);
      if (name == "br.call") {
        implicitDef(B::B,0); implicitDef(B::Prep,0);
      } else implicitUse(B::B,0);
    } else if (name == "ldg.async" || name == "ldg.wait") {
      defs(name == "ldg.wait" ? B::R : B::Async,1);
      uses(name == "ldg.wait" ? B::Async : B::R,2);
      if (name == "ldg.wait") implicitDef(B::Async,field(2));
    } else if (name == "dma.copy") {
      for (unsigned i=1;i<4;++i) uses(B::R,i);
      implicitDef(B::Dma,field(4)&7);
    } else if (name == "dma.wait") {
      uses(B::Dma,1);
      implicitDef(B::Dma,field(1));
    } else if (name != "br" && name != "halt" && name != "nop.n") {
      static constexpr StringRef scalar[] = {
        "add","sub","mul","and","or","xor","shl","shr","sra","fma",
        "varint.len","varint.d","crc32c"
      };
      bool vector = name=="vfma" || name=="aesenc" || name=="aesenclast";
      require(vector || llvm::is_contained(scalar,name),
              "no MachineInstr lowering for scheduled opcode "+name.str());
      B bank = vector ? B::V : B::R;
      defs(bank,1);
      uses(bank,2);
      uses(bank,3);
      if (name=="fma" || name=="vfma") {
        unsigned desc = operation.getNumOperands() > start+4 ? field(4) : 0;
        implicitUse(bank,(desc&(1u<<20)) ? (desc>>10)&63 : field(1));
      }
    }
    return result;
  }

  void append(const MCInst &operation, bool bundled) {
    bool target = operation.getOperand(0).isExpr();
    unsigned start = target ? 1 : 0;
    Roles access = roles(operation,target);
    auto &info = *Function.getSubtarget().getInstrInfo();
    auto builder = BuildMI(*Block,Block->end(),DebugLoc(),
                           info.get(V1MachineOpcodes[operation.getOpcode()]));
    if (target) {
      const auto &symbol = cast<MCSymbolRefExpr>(operation.getOperand(0).getExpr())->getSymbol();
      builder.addSym(Output.context().getOrCreateSymbol(symbol.getName()));
    }
    for (unsigned i=0;i<operation.getNumOperands()-start;++i) {
      auto value = operation.getOperand(start+i).getImm();
      if (i<4 && access.banks[i])
        builder.addReg(v1Register(*access.banks[i],value),
                       access.writes&(1u<<i) ? RegState::Define : 0);
      else builder.addImm(value);
    }
    for (Register reg : access.uses) builder.addReg(reg,RegState::Implicit);
    for (Register reg : access.defs) builder.addReg(reg,RegState::ImplicitDefine);
    if (bundled) builder->bundleWithPred();
  }

  MCInst toMC(const MachineInstr &instruction) const {
    MCInst result;
    auto opcode = llvm::find(V1MachineOpcodes,instruction.getOpcode());
    require(opcode != std::end(V1MachineOpcodes), "unknown V1 MachineInstr opcode");
    result.setOpcode(opcode-std::begin(V1MachineOpcodes));
    auto &registers = *Function.getSubtarget().getRegisterInfo();
    for (const auto &operand : instruction.explicit_operands()) {
      if (operand.isReg())
        result.addOperand(MCOperand::createImm(registers.getEncodingValue(operand.getReg())));
      else if (operand.isImm()) result.addOperand(MCOperand::createImm(operand.getImm()));
      else if (operand.isMCSymbol())
        result.addOperand(MCOperand::createExpr(MCSymbolRefExpr::create(
            operand.getMCSymbol(),Output.context())));
      else throw std::runtime_error("unexpected V1 post-allocation operand");
    }
    return result;
  }

public:
  V1MachineStream(V1MCStream &out, llvm::Function &function, const TargetMachine &target)
      : Output(out), Function(function,target,*target.getSubtargetImpl(function),out.context(),0) {
    block({});
  }
  void label(StringRef name) { block(name); }
  void bundle(StringRef text) {
    SmallVector<StringRef,8> operations;
    text.split(operations,';');
    for (auto [index,operation] : llvm::enumerate(operations))
      append(Output.lower(operation),index != 0);
  }
  void write() const {
    for (auto [label,body] : Blocks) {
      if (!label.empty()) Output.label(label);
      SmallVector<MCInst,8> packet;
      for (const auto &instruction : body->instrs()) {
        packet.push_back(toMC(instruction));
        if (!instruction.isBundledWithSucc()) {
          Output.packet(packet);
          packet.clear();
        }
      }
      require(packet.empty(), "unterminated V1 MachineInstr bundle");
    }
  }
};
