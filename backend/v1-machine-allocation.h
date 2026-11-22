#pragma once
#include <llvm/CodeGen/MachineRegisterInfo.h>

// The allocator sees a machine CFG with SSA registers and PHI edge operands.
// The existing instruction selector still materializes assigned homes and
// frame slots. Pseudos in this graph never enter the MC stream.
class V1MachineAllocation {
  using RegSet = std::set<Register>;
  using Homes = std::map<const Value *, unsigned>;
  MachineFunction Graph;
  std::map<const BasicBlock *, MachineBasicBlock *> Blocks;
  std::map<const Value *, Register> Regs;
  std::map<Register, const Value *> Values;
  std::vector<Register> Order, Arguments;

  Register allocate(const Value &value) {
    Register reg = Graph.getRegInfo().createVirtualRegister(&Strata::RRCRegClass);
    Order.push_back(reg);
    Values[reg] = &value;
    Regs[&value] = reg;
    return reg;
  }

  static bool call(const MachineInstr &inst) {
    return llvm::any_of(inst.operands(), [](const MachineOperand &op) { return op.isRegMask(); });
  }

  static void collectUses(RegSet &into, const MachineInstr &inst, const RegSet &ignore) {
    if (inst.isPHI()) return;
    for (const auto &op : inst.operands())
      if (op.isReg() && op.isUse() && !ignore.count(op.getReg()))
        into.insert(op.getReg());
  }

public:
  template <class Operands, class RealCall, class Candidate>
  V1MachineAllocation(llvm::Function &source, const TargetMachine &target, MCContext &context,
                      Operands operands, RealCall realCall, Candidate candidate)
      : Graph(source,target,*target.getSubtargetImpl(source),context,0) {
    for (auto &arg : source.args()) Arguments.push_back(allocate(arg));
    for (auto &block : source) {
      auto *machine = Graph.CreateMachineBasicBlock(&block);
      Graph.push_back(machine);
      Blocks[&block] = machine;
      for (auto &inst : block)
        if (candidate(inst)) allocate(inst);
    }

    const auto &info = *Graph.getSubtarget().getInstrInfo();
    const auto &regs = *Graph.getSubtarget().getRegisterInfo();
    auto *mask = Graph.allocateRegMask();
    std::fill_n(mask, (regs.getNumRegs()+31)/32, UINT32_MAX);
    for (unsigned r=32;r<60;++r) {
      unsigned phys=v1Register(V1Bank::R,r).id();
      mask[phys/32] &= ~(1u << (phys%32));
    }
    for (auto &block : source) {
      auto &machine = *Blocks.at(&block);
      for (auto *successor : successors(&block))
        if (!machine.isSuccessor(Blocks.at(successor))) machine.addSuccessor(Blocks.at(successor));
      for (auto &inst : block) {
        auto *phi = dyn_cast<PHINode>(&inst);
        auto builder = BuildMI(machine,machine.end(),DebugLoc(),info.get(
            phi ? unsigned(TargetOpcode::PHI) : unsigned(Strata::V1AllocOperands)));
        if (auto it=Regs.find(&inst);it!=Regs.end()) builder.addDef(it->second);
        if (phi) {
          for (unsigned i=0;i<phi->getNumIncomingValues();++i) {
            auto incoming=Regs.find(phi->getIncomingValue(i));
            // Constant PHI inputs need no allocation, but retain their edge.
            if (incoming == Regs.end()) builder.addImm(0);
            else builder.addUse(incoming->second);
            builder.addMBB(Blocks.at(phi->getIncomingBlock(i)));
          }
        } else {
          for (auto *value : operands(inst))
            if (auto it=Regs.find(value);it!=Regs.end()) builder.addUse(it->second);
        }
        if (realCall(inst)) builder.addRegMask(mask);
      }
    }
  }

  Homes blockLocal() const {
    Homes homes;
    const auto &registers = Graph.getRegInfo();
    for (const auto &block : Graph) {
      std::map<const MachineInstr *, unsigned> positions;
      unsigned index=0;
      for (const auto &inst : block) positions[&inst]=index++;
      std::map<unsigned,unsigned> liveUntil;
      for (const auto &inst : block) {
        if (inst.isPHI() || inst.getNumOperands()==0 ||
            !inst.getOperand(0).isReg() || !inst.getOperand(0).isDef()) continue;
        auto def=inst.getOperand(0).getReg();
        unsigned first=positions.at(&inst), last=first;
        bool local=true;
        for (const auto &use : registers.use_operands(def)) {
          const auto *user=use.getParent();
          if (user->isPHI() || user->getParent()!=&block || positions.at(user)<=first) {
            local=false;
            break;
          }
          last=std::max(last,positions.at(user));
        }
        if (local)
          for (const auto &between : block) {
            auto at=positions.at(&between);
            if (at>first && at<last && call(between)) {local=false;break;}
          }
        if (!local) continue;
        for (unsigned home=32;home<60;++home)
          if (!liveUntil.count(home) || liveUntil.at(home)<=first) {
            homes[Values.at(def)] = home;
            liveUntil[home] = last;
            break;
          }
      }
    }
    return homes;
  }

  Homes global() const {
    using BlockFacts = std::map<const MachineBasicBlock *, RegSet>;
    BlockFacts use, def, in, out;
    def[&Graph.front()].insert(Arguments.begin(),Arguments.end());
    for (const auto &block : Graph)
      for (const auto &inst : block) {
        collectUses(use[&block],inst,def[&block]);
        for (const auto &op : inst.operands())
          if (op.isReg() && op.isDef()) def[&block].insert(op.getReg());
      }

    unsigned passes=0;
    bool changed=true;
    while (changed) {
      require(++passes<=1000000,"machine liveness iteration limit exceeded");
      changed=false;
      for (const auto &block : llvm::reverse(Graph)) {
        RegSet nextOut;
        for (const auto *next : block.successors()) {
          nextOut.insert(in[next].begin(),in[next].end());
          for (const auto &phi : *next) {
            if (!phi.isPHI()) break;
            for (unsigned i=1;i+1<phi.getNumOperands();i+=2)
              if (phi.getOperand(i+1).getMBB()==&block && phi.getOperand(i).isReg())
                nextOut.insert(phi.getOperand(i).getReg());
          }
        }
        RegSet nextIn=use[&block];
        for (Register reg : nextOut)
          if (!def[&block].count(reg)) nextIn.insert(reg);
        if (nextIn!=in[&block] || nextOut!=out[&block]) {
          in[&block]=std::move(nextIn);
          out[&block]=std::move(nextOut);
          changed=true;
        }
      }
    }

    std::map<Register,RegSet> edges;
    RegSet forced;
    auto interfere = [&](Register a, Register b) {
      if (a != b) { edges[a].insert(b); edges[b].insert(a); }
    };
    for (Register reg : Order) edges.try_emplace(reg);
    for (Register a : Arguments)
      for (Register b : Arguments) interfere(a,b);
    for (const auto &block : Graph) {
      RegSet live=out[&block];
      for (const auto &inst : llvm::reverse(block)) {
        for (const auto &op : inst.operands())
          if (op.isReg() && op.isDef()) {
            auto reg=op.getReg();
            for (Register other : live) interfere(reg,other);
            live.erase(reg);
          }
        if (call(inst)) forced.insert(live.begin(),live.end());
        collectUses(live,inst,{});
      }
    }

    auto ranked=Order;
    std::stable_sort(ranked.begin(),ranked.end(),[&](Register a, Register b){
      return edges.at(a).size()>edges.at(b).size();
    });
    Homes homes;
    for (Register reg : ranked) {
      if (forced.count(reg)) continue;
      std::set<unsigned> taken;
      for (Register neighbor : edges.at(reg))
        if (auto it=homes.find(Values.at(neighbor));it!=homes.end()) taken.insert(it->second);
      for (unsigned home=32;home<60;++home)
        if (!taken.count(home)) {homes[Values.at(reg)]=home;break;}
    }
    return homes;
  }
};
