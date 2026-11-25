#pragma once

// Capture the selected, already allocated bundles in actual LLVM machine
// instructions. Explicit register operands carry their architectural bank.
// Effects without an encoded operand are implicit physical uses or defs.
class V1MachineStream {
  V1MCStream &Output;
  MachineFunction Function;
  MachineBasicBlock *Block = nullptr;
  std::set<const MachineInstr *> NoPreparation;
  std::map<uint64_t,int> FrameSlots;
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
               name == "vred.add" || name == "vext") {
      defs(name == "vbcast" ? B::V : B::R,1);
      uses(name == "vred.add" || name == "vext" ? B::V : B::R,2);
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
    } else if (name == "dma.copy" || name == "dma.get" || name == "dma.get2d") {
      for (unsigned i=1;i<4;++i) uses(B::R,i);
      if (name == "dma.get2d") {
        implicitUse(B::R,(field(4)>>3)&63);
        implicitUse(B::R,(field(4)>>9)&63);
      }
      implicitDef(B::Dma,field(4)&7);
    } else if (name == "dma.wait") {
      uses(B::Dma,1);
      implicitDef(B::Dma,field(1));
    } else if (name != "br" && name != "halt" && name != "nop.n") {
      static constexpr StringRef scalar[] = {
        "add","sub","mul","and","or","xor","shl","shr","sra","fadd","fsub","fmul","fma",
        "varint.len","varint.d","crc32c"
      };
      bool vector = name=="vfma" || name=="vadd" || name=="vsub" || name=="vmul" ||
                    name=="aesenc" || name=="aesenclast";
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

  MachineInstr *append(const MCInst &operation, bool bundled,
                       MachineBasicBlock::instr_iterator position) {
    bool target = operation.getOperand(0).isExpr();
    unsigned start = target ? 1 : 0;
    Roles access = roles(operation,target);
    auto &info = *Function.getSubtarget().getInstrInfo();
    auto builder = BuildMI(*Block,position,DebugLoc(),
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
    return builder.getInstr();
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
  V1MachineStream(V1MCStream &out, llvm::Function &function, const TargetMachine &target, uint64_t frame)
      : Output(out), Function(function,target,*target.getSubtargetImpl(function),out.context(),0) {
    Function.getFrameInfo().setStackSize(frame);
    block({});
  }
  void label(StringRef name) { block(name); }
  void bundle(StringRef text) {
    SmallVector<StringRef,8> operations;
    text.split(operations,';');
    for (auto [index,operation] : llvm::enumerate(operations)) {
      auto *inst=append(Output.lower(operation),index != 0,Block->instr_end());
      if (index==0 && text.starts_with("@v1 ")) NoPreparation.insert(inst);
    }
  }
  void frameAddress(uint64_t offset) {
    auto &info=Function.getFrameInfo();
    require(offset<=info.getStackSize() && info.getStackSize()-offset>=8,
            "V1 frame reference exceeds the allocated frame");
    auto found=FrameSlots.find(offset);
    if (found==FrameSlots.end()) {
      // The ABI addresses frame slots relative to the adjusted SP. LLVM
      // fixed object offsets are relative to the incoming SP.
      auto index=info.CreateFixedObject(8,int64_t(offset)-int64_t(info.getStackSize()),false);
      found=FrameSlots.emplace(offset,index).first;
    }
    const auto &instructions=*Function.getSubtarget().getInstrInfo();
    BuildMI(*Block,Block->end(),DebugLoc(),instructions.get(Strata::V1FrameAddress),Strata::R60)
        .addUse(Strata::R7).addFrameIndex(found->second);
  }

  void lowerFrameAddresses() {
    const auto &info=Function.getFrameInfo();
    for (auto [label,body] : Blocks) {
      Block=body;
      for (auto it=body->instr_begin();it!=body->instr_end();) {
        auto &pseudo=*it++;
        if (pseudo.getOpcode()!=Strata::V1FrameAddress) continue;
        int index=pseudo.getOperand(2).getIndex();
        int64_t offset=info.getObjectOffset(index)+int64_t(info.getStackSize());
        require(offset>=0 && uint64_t(offset)<info.getStackSize(),"invalid lowered V1 frame offset");
        MCInst address;
        address.setOpcode(llvm::find(V1MCNames,StringRef("addi"))-std::begin(V1MCNames));
        auto &registers=*Function.getSubtarget().getRegisterInfo();
        address.addOperand(MCOperand::createImm(0));
        for (unsigned i=0;i<2;++i)
          address.addOperand(MCOperand::createImm(registers.getEncodingValue(pseudo.getOperand(i).getReg())));
        address.addOperand(MCOperand::createImm(offset&63));
        if (offset>=32) address.addOperand(MCOperand::createImm(offset>>6));
        append(address,false,pseudo.getIterator());
        pseudo.eraseFromParent();
      }
    }
  }

  struct Packet {
    MachineInstr *first;
    MachineInstr *last;
    bool occupied;
    uint64_t cycles;
  };

  StringRef operationName(const MachineInstr &inst) const {
    auto opcode = llvm::find(V1MachineOpcodes,inst.getOpcode());
    require(opcode!=std::end(V1MachineOpcodes),"unknown preparation scheduler opcode");
    return V1MCNames[opcode-std::begin(V1MachineOpcodes)];
  }

  std::vector<Packet> packets(MachineBasicBlock &body) const {
    std::vector<Packet> result;
    for (auto &inst : body.instrs()) {
      if (!inst.isBundledWithPred()) {
        uint64_t cycles=1;
        if (operationName(inst)=="nop.n") {
          auto operation=toMC(inst);
          cycles=operation.getOperand(3).getImm();
          for (unsigned i=4;i<operation.getNumOperands();++i)
            cycles|=uint64_t(operation.getOperand(i).getImm())<<(6+28*(i-4));
        }
        result.push_back({&inst,&inst,NoPreparation.count(&inst)!=0,cycles});
      }
      auto opcode = llvm::find(V1MachineOpcodes,inst.getOpcode());
      require(opcode!=std::end(V1MachineOpcodes),"unknown V1 issue slot");
      result.back().last=&inst;
      result.back().occupied|=V1MCClasses[opcode-std::begin(V1MachineOpcodes)]==4;
    }
    return result;
  }

  bool place(std::vector<Packet> &packets, size_t begin, size_t end,
             unsigned reg, const MCSymbol &target) {
    uint64_t distance=0;
    for (size_t index=end;index>begin;) {
      auto &packet=packets[--index];
      distance+=packet.cycles;
      if (distance<4 || packet.occupied) continue;
      MCInst prep;
      prep.setOpcode(llvm::find(V1MCNames,StringRef("bprep"))-std::begin(V1MCNames));
      prep.addOperand(MCOperand::createExpr(MCSymbolRefExpr::create(&target,Output.context())));
      for (unsigned field : {0u,reg,0u,0u,0u}) prep.addOperand(MCOperand::createImm(field));
      append(prep,true,std::next(packet.last->getIterator()));
      packet.occupied=true;
      return true;
    }
    return false;
  }

  void prepare() {
    for (auto [index,section] : llvm::enumerate(Blocks)) {
      Block=section.second;
      auto scheduled=packets(*Block);
      size_t begin=0;
      for (size_t n=0;n<scheduled.size();++n) {
        auto &packet=scheduled[n];
        auto name=operationName(*packet.first);
        if (name=="br.call" || name=="br") {
          auto original=toMC(*packet.first);
          const auto &symbol=cast<MCSymbolRefExpr>(original.getOperand(0).getExpr())->getSymbol();
          if (name=="br.call") {
            place(scheduled,begin,n,1,symbol);
            if (n+1==scheduled.size() && index+1<Blocks.size() && !Blocks[index+1].first.empty()) {
              auto *continuation=Output.context().getOrCreateSymbol(Blocks[index+1].first);
              place(scheduled,begin,n,2,*continuation);
            }
          } else if (place(scheduled,begin,n,3,symbol)) {
            require(packet.first==packet.last,"scheduled direct branch must be standalone");
            MCInst branch;
            branch.setOpcode(llvm::find(V1MCNames,StringRef("br.reg"))-std::begin(V1MCNames));
            branch.addOperand(original.getOperand(1)); // Original qualifying predicate.
            for (unsigned field : {3u,0u,0u}) branch.addOperand(MCOperand::createImm(field));
            append(branch,false,packet.first->getIterator());
            packet.first->eraseFromParent();
          }
        }
        if (name=="br" || name=="br.call" || name=="br.ret" || name=="br.cloop" ||
            name=="halt" || name=="ldg.wait" || name=="dma.wait") begin=n+1;
      }
    }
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
