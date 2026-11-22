#pragma once
#include <llvm/CodeGen/MachineFunction.h>
#include <llvm/CodeGen/MachineFrameInfo.h>
#include <llvm/CodeGen/MachineInstrBuilder.h>
#include <llvm/CodeGen/TargetFrameLowering.h>
#include <llvm/CodeGen/TargetInstrInfo.h>
#include <llvm/CodeGen/TargetLowering.h>
#include <llvm/CodeGen/TargetSubtargetInfo.h>

#define GET_REGINFO_ENUM
#define GET_REGINFO_HEADER
#define GET_REGINFO_MC_DESC
#include "StrataV1RegisterInfo.inc"
#define GET_INSTRINFO_ENUM
#define GET_INSTRINFO_HEADER
#define GET_INSTRINFO_MC_DESC
#define GET_INSTRINFO_CTOR_DTOR
#include "StrataV1InstrInfo.inc"

namespace llvm {
// Frame operations are already lowered by the prototype selector at this
// boundary. Running generic frame insertion here would duplicate the ABI.
class StrataFrameLowering final : public TargetFrameLowering {
public:
  StrataFrameLowering() : TargetFrameLowering(StackGrowsDown, Align(32), 0, Align(32)) {}
  void emitPrologue(MachineFunction &, MachineBasicBlock &) const override {
    llvm_unreachable("V1 post-allocation prologue already emitted");
  }
  void emitEpilogue(MachineFunction &, MachineBasicBlock &) const override {
    llvm_unreachable("V1 post-allocation epilogue already emitted");
  }
  bool hasFPImpl(const MachineFunction &) const override { return false; }
};
}
#define GET_REGINFO_TARGET_DESC
#include "StrataV1RegisterInfo.inc"

#include "v1-machine-map.h"

class V1RegisterInfo final : public StrataGenRegisterInfo {
public:
  V1RegisterInfo() : StrataGenRegisterInfo(Strata::B0) {}
  const MCPhysReg *getCalleeSavedRegs(const MachineFunction *) const override {
    static const MCPhysReg none[] = {0};
    return none;
  }
  BitVector getReservedRegs(const MachineFunction &) const override {
    return BitVector(getNumRegs(), true);
  }
  Register getFrameRegister(const MachineFunction &) const override { return Strata::R7; }
  bool eliminateFrameIndex(MachineBasicBlock::iterator, int, unsigned,
                           RegScavenger *) const override {
    llvm_unreachable("V1 post-allocation frame indices already eliminated");
  }
};

class V1Subtarget final : public TargetSubtargetInfo {
  V1RegisterInfo Registers;
  StrataFrameLowering Frame;
  StrataGenInstrInfo Instructions;
  TargetLowering Lowering;

public:
  explicit V1Subtarget(const TargetMachine &target)
      : TargetSubtargetInfo(target.getTargetTriple(), "", "", "", {}, {}, {},
                            nullptr, nullptr, nullptr, nullptr, nullptr, nullptr),
        Instructions(*this, Registers), Lowering(target, *this) {}

  const TargetRegisterInfo *getRegisterInfo() const override { return &Registers; }
  const TargetFrameLowering *getFrameLowering() const override { return &Frame; }
  const TargetInstrInfo *getInstrInfo() const override { return &Instructions; }
  const TargetLowering *getTargetLowering() const override { return &Lowering; }
};
