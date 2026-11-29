// STRATA experimental LLVM 22 TargetMachine. Custom typed-IR assembly pass;
// deliberately independent of the Rust LLVM-text bridge and its register map.
#include <llvm/Config/llvm-config.h>
#include <llvm/ADT/PostOrderIterator.h>
#include <llvm/ADT/SCCIterator.h>
#include <llvm/ADT/ScopeExit.h>
#include <llvm/Analysis/AssumptionCache.h>
#include <llvm/Analysis/LoopInfo.h>
#include <llvm/Analysis/ScalarEvolution.h>
#include <llvm/Analysis/ScalarEvolutionExpressions.h>
#include <llvm/Analysis/TargetLibraryInfo.h>
#include <llvm/IR/Dominators.h>
#include <llvm/Passes/PassBuilder.h>
#include <llvm/Transforms/Utils/LoopSimplify.h>
#include <llvm/Transforms/Utils/BasicBlockUtils.h>
#include <llvm/Transforms/Utils/LCSSA.h>
#include <llvm/Transforms/Utils/ScalarEvolutionExpander.h>
#include <llvm/Transforms/Scalar/LoopRotation.h>
#include <llvm/ADT/MapVector.h>
#include <llvm/ADT/STLExtras.h>
#include <llvm/IR/Constants.h>
#include <llvm/IR/CFG.h>
#include <llvm/IR/Instructions.h>
#include <llvm/IR/IRBuilder.h>
#include <llvm/Analysis/AliasAnalysis.h>
#include <llvm/IR/InstIterator.h>
#include <llvm/IR/IntrinsicInst.h>
#include <llvm/IR/LegacyPassManager.h>
#include <llvm/IR/LLVMContext.h>
#include <llvm/IR/Module.h>
#include <llvm/IR/Operator.h>
#include <llvm/IR/Verifier.h>
#include <llvm/IRReader/IRReader.h>
#include <llvm/Linker/Linker.h>
#include <llvm/MC/TargetRegistry.h>
#include <llvm/Pass.h>
#include <llvm/Support/FileSystem.h>
#include <llvm/Support/MemoryBuffer.h>
#include <llvm/Support/Program.h>
#include <llvm/Support/SourceMgr.h>
#include <llvm/Support/raw_ostream.h>
#include <llvm/Target/TargetMachine.h>
#include <llvm/Transforms/IPO/AlwaysInliner.h>
#include <llvm/Transforms/Scalar.h>
#include <llvm/Transforms/InstCombine/InstCombine.h>
#include <algorithm>
#include <functional>
#include <filesystem>
#include <map>
#include <set>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>
using namespace llvm;
#if LLVM_VERSION_MAJOR != 22
#error This backend currently requires LLVM 22
#endif
static constexpr const char *Layout="e-p:64:64-i64:64-i32:32-i16:16-i8:8-n32:64-S256";
static constexpr const char *NativeTriple="strata64-unknown-none";
static Target StrataTarget;
static std::string ControlMode="all",LoopExits="split";
static bool V1ScalarAbi=false;
static bool V1NativeTarget=false;
static std::string V1LoopMode="off";
static constexpr unsigned RegisterArguments=8;
static void require(bool value,const std::string &message){if(!value)throw std::runtime_error(message);}
#include "v1-mc.h"
static std::unique_ptr<V1MCStream> MCStream;
static bool V1UseMachine=false;
#include "v1-machine-target.h"
#include "v1-machine-stream.h"
#include "v1-machine-allocation.h"
#include "control-emission.h"
static uint64_t alignToValue(uint64_t x,uint64_t a){require(a && a<=32,"alignment above 32 bytes unsupported");require(x<=UINT64_MAX-(a-1),"layout overflow");return (x+a-1)&~(a-1);}
static uint64_t stackArgumentBytes(size_t count,uint64_t capacity) {
  if(count<=RegisterArguments)return 0;
  const size_t slots=count-RegisterArguments;
  // Only complete aligned records fit in the reserved stack. Bound the
  // count before multiplying and rounding the byte size.
  require(slots<=capacity/32*4,"V1 stack argument record exceeds reserved stack capacity");
  return alignToValue(8*uint64_t(slots),32);
}
static bool vectorF32(Type *type) {
  auto *vector=dyn_cast<FixedVectorType>(type);
  return V1ScalarAbi&&vector&&vector->getNumElements()==8&&vector->getElementType()->isFloatTy();
}
static unsigned width(Type *t){if(V1ScalarAbi&&t->isFloatTy())return 32;if(t->isPointerTy()){require(t->getPointerAddressSpace()==0,"only local address space zero supported");return 64;}require(t->isIntegerTy(),"expected a supported scalar integer, pointer or V1 binary32 value");auto n=t->getIntegerBitWidth();require(n==1||n==8||n==16||n==32||n==64,"unsupported integer width");return n;}
static std::string r(unsigned n){return "r"+std::to_string(n);}

#include "v1-builtins.h"
#include "v1-loop-opt.h"

class Emitter {
  Module &M; Function &F; const TargetMachine &Target; const DataLayout &DL; raw_ostream &Out;
  uint64_t Capacity,Next=0,Frame=0,GlobalEnd=32;
  std::map<const Value*,uint64_t> Slots,Objects,Globals,Temps,VectorSlots;
  std::map<const BasicBlock*,std::string> Labels;
  unsigned Unique=0;
  ControlEmission Code;
  struct CountedLoop {Loop *loop;BasicBlock *header,*latch,*preheader,*exit;Value *backedges;std::optional<uint64_t> save;};
  std::unique_ptr<DominatorTree> Dominators;
  std::unique_ptr<LoopInfo> Loops;
  std::map<Loop*,CountedLoop> Counted;
  std::map<BasicBlock*,Loop*> Setups,Latches;
  static bool realCall(const Instruction &i) {
    auto *call=dyn_cast<CallBase>(&i);if(!call)return false;auto *callee=call->getCalledFunction();
    return callee&&!loweredCall(*callee);
  }
  CountedLoop *activeLoop(BasicBlock *block) {
    if(!Loops)return nullptr;
    for(auto *loop=Loops->getLoopFor(block);loop;loop=loop->getParentLoop())if(Counted.count(loop))return &Counted.at(loop);
    return nullptr;
  }
  std::vector<Value*> operands(Instruction &i) {
    std::vector<Value*> out;for(auto &operand:i.operands())out.push_back(operand.get());
    if(i.isTerminator()&&Setups.count(i.getParent()))out.push_back(Counted.at(Setups.at(i.getParent())).backedges);
    return out;
  }
  void recognizeLoops() {
    if(ControlMode!="counted"&&ControlMode!="all")return;
    Dominators=std::make_unique<DominatorTree>(F);Loops=std::make_unique<LoopInfo>(*Dominators);
    AssumptionCache ac(F);TargetLibraryInfoImpl impl(Triple(M.getTargetTriple()));TargetLibraryInfo tli(impl);ScalarEvolution se(F,tli,ac,*Dominators,*Loops);
    SCEVExpander expand(se,"strata.trip");
    for(auto &block:F) {
      auto *loop=Loops->getLoopFor(&block);if(!loop||loop->getHeader()!=&block)continue;
      auto *latch=loop->getLoopLatch(),*preheader=loop->getLoopPreheader(),*exit=loop->getUniqueExitBlock();
      std::string reason;
      if(!loop->isLoopSimplifyForm()||!latch||!preheader||!exit||loop->getExitingBlock()!=latch||!loop->isRotatedForm())reason="requires a normalized loop with one exiting latch";
      auto *branch=latch?dyn_cast<BranchInst>(latch->getTerminator()):nullptr;
      auto *cmp=branch&&branch->isConditional()?dyn_cast<ICmpInst>(branch->getCondition()):nullptr;
      auto *iv=reason.empty()?loop->getInductionVariable(se):nullptr;
      const auto *rec=iv?dyn_cast<SCEVAddRecExpr>(se.getSCEV(iv)):nullptr;
      const auto *step=rec?dyn_cast<SCEVConstant>(rec->getStepRecurrence(se)):nullptr;
      if(reason.empty()&&(!cmp||(!cmp->isUnsigned()&&!cmp->isEquality())||!iv||!iv->getType()->isIntegerTy()||!step||!step->getAPInt().isOne()||!rec->hasNoUnsignedWrap()))reason="requires unsigned nonwrapping unit stride";
      auto *count=reason.empty()?se.getBackedgeTakenCount(loop):nullptr;
      if(reason.empty()&&(isa<SCEVCouldNotCompute>(count)||!se.isLoopInvariant(count,loop)||count->getType()->getIntegerBitWidth()>64))reason="exact invariant trip count is unproved";
      if(!reason.empty()){(MCStream?errs():Out)<<(MCStream?"V1 counted fallback ":"// counted fallback ")<<F.getName()<<":"<<block.getName()<<": "<<reason<<"\n";continue;}
      if(!expand.isSafeToExpandAt(count,preheader->getTerminator())){(MCStream?errs():Out)<<(MCStream?"V1 counted fallback ":"// counted fallback ")<<F.getName()<<":"<<block.getName()<<": trip expression cannot be safely materialized\n";continue;}
      auto *value=expand.expandCodeFor(count,count->getType(),preheader->getTerminator());
      Counted.emplace(loop,CountedLoop{loop,&block,latch,preheader,exit,value,std::nullopt});Setups[preheader]=loop;Latches[latch]=loop;
    }
    for(auto it=scc_begin(&F);!it.isAtEnd();++it)if(it.hasCycle())for(auto *block:*it)if(!Loops->getLoopFor(block)){(MCStream?errs():Out)<<(MCStream?"V1 counted fallback ":"// counted fallback ")<<F.getName()<<": irreducible CFG component\n";break;}
  }
  void saveCounter(CountedLoop &loop) {require(loop.save.has_value(),"missing LC preservation slot");emit("lc.get r25 = LC");frameStore(25,*loop.save);}
  void restoreCounter(CountedLoop &loop) {require(loop.save.has_value(),"missing LC preservation slot");frameLoad(25,*loop.save);emit("lc.set LC = r25");}

  bool SpillAll,Global;
  bool UsesV1Builtins=false;
  bool Calls,Root,Native;
  const std::map<const Function*,std::string> *Functions;
  const std::map<const Instruction*,unsigned> *Sites;
  uint64_t StackFloor=0;
  std::map<const Value*,unsigned> Homes;
  std::string fresh(){return (Calls?Functions->at(&F)+"_":"")+"L_internal_"+std::to_string(Unique++);}
  void emit(const std::string &s){Code.emit(s);}
  void label(const std::string &s){Code.label(s);}
  void idle(unsigned latency){if(latency>1)emit("nop.n "+std::to_string(latency-1));}
  uint64_t allocate(uint64_t bytes,uint64_t align=8){Next=alignToValue(Next,align);auto offset=Next;require(bytes<=Capacity && Next<=Capacity-bytes,"frame exceeds local memory");Next+=bytes;return offset;}
  uint64_t size(Type *t){auto s=DL.getTypeAllocSize(t);require(!s.isScalable(),"scalable types unsupported");return s.getFixedValue();}
  void constant(unsigned dst,uint64_t value){
    int64_t v=static_cast<int64_t>(value);
    if(v>=-(int64_t(1)<<61)&&v<(int64_t(1)<<61))emit("movi "+r(dst)+" = "+std::to_string(v));
    else{emit("movi "+r(dst)+" = "+std::to_string(value>>32));emit("movi r63 = 32");emit("shl "+r(dst)+" = "+r(dst)+", r63");emit("movi r63 = "+std::to_string(value&0xffffffff));emit("or "+r(dst)+" = "+r(dst)+", r63");}
  }
  void address(uint64_t offset){Code.frameAddress(offset);}
  void frameLoad(unsigned dst,uint64_t offset){address(offset);emit("ld.lsd "+r(dst)+" = [r60]");idle(3);}
  void frameStore(unsigned src,uint64_t offset){address(offset);emit("st.lsd [r60] = "+r(src));}
  void checkStackFloor(uint64_t bytes) {
    emit("addi r20 = r4, "+std::to_string(bytes));
    emit("cmp.ltu p2, p3 = r7, r20");emit("(p2) br L_call_fault");
  }
  void checkStackTop(uint64_t room) {
    constant(20,Capacity-room);
    emit("cmp.ltu p2, p3 = r20, r7");emit("(p2) br L_call_fault");
  }
  void mask(unsigned reg,unsigned bits){if(bits<64){constant(21,(uint64_t(1)<<bits)-1);emit("and "+r(reg)+" = "+r(reg)+", r21");}}
  void sign(unsigned reg,unsigned bits){if(bits<64){constant(22,64-bits);emit("shl "+r(reg)+" = "+r(reg)+", r22");emit("sra "+r(reg)+" = "+r(reg)+", r22");}}
  void extendAbi(unsigned reg,Type *type,AttributeSet attributes){
    unsigned bits=width(type);
    if(!V1ScalarAbi||bits==64)return;
    if(attributes.hasAttribute(Attribute::SExt))sign(reg,bits);
    else mask(reg,bits);
  }
  void allocateGlobal() {
    using Values=std::set<const Value*>;
    std::vector<const Value*> values;
    std::map<const Value*,unsigned> order;
    auto candidate=[&](const Value *v){order[v]=values.size();values.push_back(v);};
    for(auto &arg:F.args())candidate(&arg);
    for(auto &block:F)for(auto &i:block)if(!i.getType()->isVoidTy()&&!vectorF32(i.getType()))candidate(&i);
    std::map<const BasicBlock*,Values> uses,defs,liveIn,liveOut;
    for(auto &arg:F.args())defs[&F.getEntryBlock()].insert(&arg);
    for(auto &block:F)for(auto &i:block){
      if(!isa<PHINode>(i))for(auto *operand:operands(i))if(order.count(operand)&&!defs[&block].count(operand))uses[&block].insert(operand);
      if(order.count(&i))defs[&block].insert(&i);
    }
    bool changed=true;unsigned passes=0;
    while(changed){
      require(++passes<=1000000,"global liveness iteration limit exceeded");changed=false;
      for(auto &block:llvm::reverse(F)){Values out;
        for(auto *next:successors(&block)){
          out.insert(liveIn[next].begin(),liveIn[next].end());
          for(auto &i:*next){auto *phi=dyn_cast<PHINode>(&i);if(!phi)break;
            auto *incoming=phi->getIncomingValueForBlock(&block);if(order.count(incoming))out.insert(incoming);
          }
        }
        Values in=uses[&block];for(auto *v:out)if(!defs[&block].count(v))in.insert(v);
        if(in!=liveIn[&block]||out!=liveOut[&block]){changed=true;liveIn[&block]=std::move(in);liveOut[&block]=std::move(out);}
      }
    }
    std::map<const Value*,Values> graph;Values forceSpill;
    for(auto *v:values)graph.try_emplace(v);
    auto interfere=[&](const Value *a,const Value *b){if(a!=b){graph[a].insert(b);graph[b].insert(a);}};
    for(auto &a:F.args())for(auto &b:F.args())interfere(&a,&b);
    for(auto &block:F){Values live=liveOut[&block];
      for(auto it=block.rbegin();it!=block.rend();++it){auto &i=*it;
        if(order.count(&i)){for(auto *v:live)interfere(&i,v);live.erase(&i);}
        if(Calls&&realCall(i))forceSpill.insert(live.begin(),live.end());
        if(!isa<PHINode>(i))for(auto *operand:operands(i))if(order.count(operand))live.insert(operand);
      }
    }
    // Pointer ordering never decides a color: degrees and source-order IDs do.
    std::sort(values.begin(),values.end(),[&](const Value *a,const Value *b){auto da=graph.at(a).size(),db=graph.at(b).size();return da!=db?da>db:order.at(a)<order.at(b);});
    for(auto *v:values){if(forceSpill.count(v))continue;std::set<unsigned> occupied;
      for(auto *neighbor:graph[v])if(Homes.count(neighbor))occupied.insert(Homes.at(neighbor));
      for(unsigned reg=32;reg<60;reg++)if(!occupied.count(reg)){Homes[v]=reg;break;}
    }
  }
  void allocateRegisters(){
    if(SpillAll)return;
    if(V1UseMachine){
      V1MachineAllocation allocation(
          F,Target,MCStream->context(),[&](Instruction &i){return operands(i);},
          [&](const Instruction &i){return Calls&&realCall(i);},
          [](const Value &v){return !v.getType()->isVoidTy()&&!vectorF32(v.getType());});
      Homes=Global?allocation.global():allocation.blockLocal();
      return;
    }
    if(Global){allocateGlobal();return;}
    for(auto &block:F){
      std::map<const Instruction*,unsigned> position;
      unsigned index=0;for(auto &i:block)position[&i]=index++;
      std::map<unsigned,unsigned> liveUntil;
      for(auto &i:block){
        if(i.getType()->isVoidTy()||vectorF32(i.getType())||isa<PHINode>(i))continue;
        unsigned start=position.at(&i),last=start;bool local=true;
        for(auto *user:i.users()){
          auto *use=dyn_cast<Instruction>(user);
          if(!use||isa<PHINode>(use)||use->getParent()!=&block||position.at(use)<=start){local=false;break;}
          last=std::max(last,position.at(use));
        }
        for(auto &setup:Setups)if(Counted.at(setup.second).backedges==&i){if(setup.first!=&block){local=false;break;}last=position.at(block.getTerminator());}
        if(Calls){for(auto &between:block){auto pos=position.at(&between);if(pos<=start||pos>=last)continue;if(realCall(between)){local=false;break;}}}
        if(!local)continue;
        for(unsigned reg=32;reg<60;reg++){
          if(!liveUntil.count(reg)||liveUntil.at(reg)<=start){Homes[&i]=reg;liveUntil[reg]=last;break;}
        }
      }
    }
  }
  void get(Value *v,unsigned dst){
    if(auto *c=dyn_cast<ConstantInt>(v)){width(c->getType());constant(dst,c->getZExtValue());return;}
    if(auto *f=dyn_cast<ConstantFP>(v)){
      require(V1ScalarAbi&&f->getType()->isFloatTy(),"only V1 binary32 constants supported");
      constant(dst,f->getValueAPF().bitcastToAPInt().getZExtValue());return;
    }
    if(isa<ConstantPointerNull>(v)){constant(dst,0);return;}
    if(auto *g=dyn_cast<GlobalVariable>(v)){require(Globals.count(g),"unmapped global");constant(dst,Globals.at(g));return;}
    if(auto *ce=dyn_cast<ConstantExpr>(v)){
      if(ce->getOpcode()==Instruction::GetElementPtr){auto *gep=cast<GEPOperator>(ce);APInt offset(64,0);require(gep->accumulateConstantOffset(DL,offset),"nonconstant global GEP");get(gep->getPointerOperand(),dst);constant(20,offset.getZExtValue());emit("add "+r(dst)+" = "+r(dst)+", r20");return;}
      if(ce->isCast()){get(ce->getOperand(0),dst);mask(dst,width(ce->getType()));return;}
    }
    require(!isa<UndefValue>(v)&&!isa<PoisonValue>(v),"undef/poison constant unsupported");
    if(Homes.count(v)){emit("mov "+r(dst)+" = "+r(Homes.at(v)));return;}
    require(Slots.count(v),"SSA value has no frame slot");frameLoad(dst,Slots.at(v));
  }
  void put(Instruction &i,unsigned src=18){mask(src,width(i.getType()));if(Homes.count(&i))emit("mov "+r(Homes.at(&i))+" = "+r(src));else frameStore(src,Slots.at(&i));}
  void capturePhi(BasicBlock *from,BasicBlock *to) {
    for(auto &i:*to){auto *p=dyn_cast<PHINode>(&i);if(!p)break;get(p->getIncomingValueForBlock(from),16);frameStore(16,Temps.at(p));}
  }
  void applyPhi(BasicBlock *to) {
    for(auto &i:*to){auto *p=dyn_cast<PHINode>(&i);if(!p)break;frameLoad(16,Temps.at(p));if(Homes.count(p))emit("mov "+r(Homes.at(p))+" = r16");else frameStore(16,Slots.at(p));}
  }
  bool registerPhiTransfers(BasicBlock *from, BasicBlock *to) {
    if (!UsesV1Builtins || !Global) return false;
    // Capture every source before applying any destination. These registers
    // are outside the allocator and are untouched by get() or LC preservation.
    constexpr unsigned scratch[] = {29, 30, 31, 61, 62};
    unsigned count = 0;
    for (auto &phi : to->phis()) {
      if (!Homes.count(&phi) || count == std::size(scratch)) return false;
      ++count;
    }
    unsigned index = 0;
    for (auto &phi : to->phis()) get(phi.getIncomingValueForBlock(from),scratch[index++]);
    index = 0;
    for (auto &phi : to->phis()) emit("mov "+r(Homes.at(&phi))+" = "+r(scratch[index++]));
    return true;
  }
  void edge(BasicBlock *from,BasicBlock *to){
    bool setup=Setups.count(from)&&Counted.at(Setups.at(from)).header==to;
    if(setup) {get(Counted.at(Setups.at(from)).backedges,24);if(auto *parent=activeLoop(from))saveCounter(*parent);}
    if(!registerPhiTransfers(from,to)){capturePhi(from,to);applyPhi(to);}
    if(setup)emit("lc.set LC = r24");
    emit("br "+Labels.at(to));
  }
  void countedLatch(CountedLoop &loop) {
    // Split exits consume final values before any header home changes. The
    // diagnostic staged path retains v0.11 capture-before-update semantics.
    bool split=LoopExits=="split" && !loop.exit->phis().empty();
    if(split) {
      auto final=fresh();emit("lc.get r28 = LC");emit("cmp.eq p14, p15 = r28, r0");emit("(p14) br "+final);
      capturePhi(loop.latch,loop.header);applyPhi(loop.header);emit("br.cloop "+Labels.at(loop.header));
      label(final);capturePhi(loop.latch,loop.exit);applyPhi(loop.exit);
    } else {
      capturePhi(loop.latch,loop.exit);capturePhi(loop.latch,loop.header);applyPhi(loop.header);
      emit("br.cloop "+Labels.at(loop.header));applyPhi(loop.exit);
    }
    if(auto *parent=activeLoop(loop.exit))restoreCounter(*parent);
    emit("br "+Labels.at(loop.exit));
  }
  void divide(BinaryOperator &i,unsigned bits) {
    const bool signedOp=i.getOpcode()==Instruction::SDiv||i.getOpcode()==Instruction::SRem;
    const bool remainder=i.getOpcode()==Instruction::URem||i.getOpcode()==Instruction::SRem;
    auto loop=fresh(),fault=fresh(),done=fresh();
    if(signedOp){sign(16,bits);sign(17,bits);}
    emit("cmp.eq p2, p3 = r17, r0");emit("(p2) br "+fault);
    if(signedOp&&!remainder){
      constant(19,uint64_t(0)-(uint64_t(1)<<(bits-1)));
      emit("cmp.eq p2, p3 = r16, r19");constant(20,0);emit("(p2) movi r20 = 1");
      constant(19,UINT64_MAX);emit("cmp.eq p2, p3 = r17, r19");emit("(p3) movi r20 = 0");
      emit("cmp.eq p2, p3 = r20, r0");emit("(p3) br "+fault);
    }
    constant(22,63);
    if(signedOp){
      // Unsigned magnitudes also represent the signed minimum exactly. Retain
      // dividend sign in r19 and quotient sign in r23, outside loop scratch.
      emit("sra r19 = r16, r22");emit("sra r20 = r17, r22");emit("xor r23 = r19, r20");
      emit("xor r16 = r16, r19");emit("sub r16 = r16, r19");
      emit("xor r17 = r17, r20");emit("sub r17 = r17, r20");
    }
    if(bits<64){constant(21,64-bits);emit("shl r16 = r16, r21");}
    constant(24,0);constant(25,0);constant(26,bits);constant(27,1);
    label(loop);
    // Restoring division: compare the trial remainder with an explicit carry
    // bit, subtract when selected, and append that decision to the quotient.
    emit("shr r60 = r25, r22");emit("shl r25 = r25, r27");
    emit("shr r28 = r16, r22");emit("or r25 = r25, r28");emit("shl r16 = r16, r27");
    emit("cmp.ltu p2, p3 = r25, r17");constant(61,0);emit("(p3) movi r61 = 1");
    emit("or r60 = r60, r61");emit("cmp.eq p2, p3 = r60, r0");emit("(p3) sub r25 = r25, r17");
    emit("shl r24 = r24, r27");emit("or r24 = r24, r60");
    emit("addi r26 = r26, -1");emit("cmp.eq p2, p3 = r26, r0");emit("(p3) br "+loop);
    emit(std::string("mov r18 = ")+(remainder?"r25":"r24"));
    if(signedOp){auto signReg=remainder?"r19":"r23";emit(std::string("xor r18 = r18, ")+signReg);emit(std::string("sub r18 = r18, ")+signReg);}
    emit("br "+done);
    label(fault);constant(60,uint64_t(-8));emit("ld.lsd r0 = [r60]");idle(3);emit("halt");
    label(done);put(i);
  }
  void getVector(Value *value,unsigned dst) {
    require(vectorF32(value->getType()),"expected a V1 eight-lane binary32 value");
    if(isa<ConstantAggregateZero>(value)){
      emitV1("vbcast "+std::to_string(dst)+",0,0 [1]");return;
    }
    require(VectorSlots.count(value),"unsupported V1 vector initializer or operand");
    address(VectorSlots.at(value));
    emitV1("vld "+std::to_string(dst)+",60,0",3);
  }
  void putVector(Instruction &i,unsigned src) {
    address(VectorSlots.at(&i));
    emitV1("vst "+std::to_string(src)+",60,0");
  }

  void requireBinary32Mode() const {
    require(!F.hasFnAttribute(Attribute::StrictFP)&&
            F.getDenormalMode(APFloat::IEEEsingle())==DenormalMode::getIEEE(),
            "V1 binary32 arithmetic requires the default IEEE environment");
  }

  void vectorBinary(BinaryOperator &i){
    requireBinary32Mode();
    const char *op;
    switch(i.getOpcode()){
    case Instruction::FAdd:op="vadd";break;
    case Instruction::FSub:op="vsub";break;
    case Instruction::FMul:op="vmul";break;
    default:throw std::runtime_error("unsupported V1 vector arithmetic: "+std::string(i.getOpcodeName()));
    }
    getVector(i.getOperand(0),1);getVector(i.getOperand(1),2);
    emitV1(std::string(op)+" 3,1,2 [1]",4);
    putVector(i,3);
  }

  void binary(BinaryOperator &i){
    if(vectorF32(i.getType())){vectorBinary(i);return;}
    get(i.getOperand(0),16);get(i.getOperand(1),17);auto n=width(i.getType());std::string op;
    if(i.getType()->isFloatTy()){
      require(V1ScalarAbi,"binary32 requires V1");
      requireBinary32Mode();
      switch(i.getOpcode()){
      case Instruction::FAdd:op="fadd";break;
      case Instruction::FSub:op="fsub";break;
      case Instruction::FMul:op="fmul";break;
      default:throw std::runtime_error("unsupported V1 binary32 opcode: "+std::string(i.getOpcodeName()));
      }
      emitV1(op+" 18,16,17 [1]",4);
      put(i);return;
    }
    switch(i.getOpcode()){
      case Instruction::UDiv:case Instruction::SDiv:case Instruction::URem:case Instruction::SRem:divide(i,n);return;
      case Instruction::Add:op="add";break;case Instruction::Sub:op="sub";break;case Instruction::Mul:op="mul";break;
      case Instruction::And:op="and";break;case Instruction::Or:op="or";break;case Instruction::Xor:op="xor";break;
      case Instruction::Shl:op="shl";break;case Instruction::LShr:op="shr";break;case Instruction::AShr:op="sra";sign(16,n);break;
      default:throw std::runtime_error("unsupported binary opcode: "+std::string(i.getOpcodeName()));
    }
    emit(op+" r18 = r16, r17");idle(op=="mul"?3:1);put(i);
  }
  bool emitComparison(ICmpInst &i){
    get(i.getOperand(0),16);get(i.getOperand(1),17);unsigned n=width(i.getOperand(0)->getType());
    if(i.isSigned()){sign(16,n);sign(17,n);}
    bool invert=false,swap=false;std::string op;
    switch(i.getPredicate()){
      case CmpInst::ICMP_EQ:op="cmp.eq";break;case CmpInst::ICMP_NE:op="cmp.eq";invert=true;break;
      case CmpInst::ICMP_ULT:case CmpInst::ICMP_SLT:break;
      case CmpInst::ICMP_UGT:case CmpInst::ICMP_SGT:swap=true;break;
      case CmpInst::ICMP_ULE:case CmpInst::ICMP_SLE:swap=true;invert=true;break;
      case CmpInst::ICMP_UGE:case CmpInst::ICMP_SGE:invert=true;break;
      default:throw std::runtime_error("unsupported comparison");
    }
    if(op.empty())op=i.isSigned()?"cmp.lt":"cmp.ltu";
    emit(op+" p2, p3 = "+(swap?"r17, r16":"r16, r17"));
    return invert;
  }
  void compare(ICmpInst &i){
    bool invert=emitComparison(i);
    constant(18,0);emit(std::string(invert?"(p3)":"(p2)")+" movi r18 = 1");put(i);
  }
  bool branchComparison(const ICmpInst &i) {
    if (!UsesV1Builtins || !i.hasOneUse()) return false;
    auto *branch=dyn_cast_or_null<BranchInst>(i.getNextNode());
    return branch && branch->isConditional() && branch->getCondition()==&i;
  }
  void load(LoadInst &i){
    require(!i.isAtomic(),"atomic load unsupported");get(i.getPointerOperand(),16);
    if(vectorF32(i.getType())){
      require(i.getAlign()>=Align(32),"V1 vector load requires 32-byte alignment");
      emitV1("vld 1,16,0",3);putVector(i,1);return;
    }
    unsigned n=width(i.getType());auto bytes=std::max(1u,n/8);
    if((bytes==1||bytes==4||bytes==8)&&i.getAlign().value()>=bytes){emit(std::string(bytes==1?"ld.lsb.u":bytes==4?"ld.lsw":"ld.lsd")+" r18 = [r16]");idle(3);}
    else{constant(18,0);for(unsigned k=0;k<bytes;k++){emit("addi r19 = r16, "+std::to_string(k));emit("ld.lsb.u r20 = [r19]");idle(3);constant(22,k*8);emit("shl r20 = r20, r22");emit("or r18 = r18, r20");}}
    put(i);
  }
  void store(StoreInst &i){
    require(!i.isAtomic(),"atomic store unsupported");
    if(vectorF32(i.getValueOperand()->getType())){
      require(i.getAlign()>=Align(32),"V1 vector store requires 32-byte alignment");
      getVector(i.getValueOperand(),1);get(i.getPointerOperand(),16);emitV1("vst 1,16,0");return;
    }
    auto n=width(i.getValueOperand()->getType());auto bytes=std::max(1u,n/8);get(i.getPointerOperand(),16);get(i.getValueOperand(),17);
    if((bytes==1||bytes==4||bytes==8)&&i.getAlign().value()>=bytes){emit(std::string(bytes==1?"st.lsb":bytes==4?"st.lsw":"st.lsd")+" [r16] = r17");}
    else for(unsigned k=0;k<bytes;k++){emit("addi r19 = r16, "+std::to_string(k));constant(22,k*8);emit("shr r20 = r17, r22");emit("st.lsb [r19] = r20");}
  }
  void gep(GetElementPtrInst &i){
    SmallMapVector<Value*,APInt,4> terms;APInt offset(64,0);require(i.collectOffset(DL,64,terms,offset),"GEP offset cannot be lowered");get(i.getPointerOperand(),16);
    if(!offset.isZero()){constant(17,offset.getZExtValue());emit("add r16 = r16, r17");}
    for(auto &term:terms){get(term.first,17);sign(17,width(term.first->getType()));constant(18,term.second.getZExtValue());emit("mul r17 = r17, r18");idle(3);emit("add r16 = r16, r17");}
    put(i,16);
  }
  void memoryIntrinsic(MemIntrinsic &i){
    require(!i.isVolatile(),"volatile memory intrinsic unsupported");get(i.getDest(),24);get(i.getLength(),26);
    auto end=fresh(),loop=fresh(),forward=fresh();
    emit("cmp.eq p2, p3 = r26, r0");emit("(p2) br "+end);
    if(auto *set=dyn_cast<MemSetInst>(&i))get(set->getValue(),25);
    else{auto *transfer=cast<MemTransferInst>(&i);get(transfer->getSource(),25);}
    constant(27,1);
    if(isa<MemMoveInst>(&i)){
      emit("cmp.ltu p2, p3 = r24, r25");emit("(p2) br "+forward);constant(27,uint64_t(-1));emit("addi r28 = r26, -1");emit("add r24 = r24, r28");emit("add r25 = r25, r28");label(forward);
    }
    label(loop);
    if(isa<MemSetInst>(&i))emit("st.lsb [r24] = r25");else{emit("ld.lsb.u r28 = [r25]");idle(3);emit("st.lsb [r24] = r28");emit("add r25 = r25, r27");}
    emit("add r24 = r24, r27");emit("addi r26 = r26, -1");emit("cmp.eq p2, p3 = r26, r0");emit("(p3) br "+loop);label(end);
  }
  void emitV1(StringRef fields, unsigned latency=1) {
    emit("@v1 "+fields.str());
    idle(latency);
  }

  void emitV1Builtin(CallInst &call, const V1Builtin &builtin) {
    if (builtin.kind==V1Builtin::GlobalReadonly) return;
    bool explicitTag=builtin.kind==V1Builtin::GetStart||builtin.kind==V1Builtin::Get2dStart||
                     builtin.kind==V1Builtin::DmaWait;
    unsigned tag=0;
    if(explicitTag){
      auto *value=dyn_cast<ConstantInt>(call.getArgOperand(call.arg_size()-1));
      require(value&&value->getValue().ult(8),"V1 DMA builtin requires a literal tag in 0..7");
      tag=value->getZExtValue();
    }
    for (unsigned i=0;i<call.arg_size()-unsigned(explicitTag);++i) get(call.getArgOperand(i),16+i);
    switch (builtin.kind) {
    case V1Builtin::WindowOffset:
      emit("and r18 = r16, r17");
      break;
    case V1Builtin::Fma: {
      constexpr unsigned f32ExplicitAccumulatorR16 = 1 | (16 << 10) | (1 << 20);
      emitV1("fma 18,17,18 ["+std::to_string(f32ExplicitAccumulatorR16)+"]",4);
      break;
    }
    case V1Builtin::VectorFma:
      emitV1("vld 1,16,0");
      emitV1("vld 2,17,0");
      emitV1("vld 3,18,0",3);
      emitV1("vfma 1,2,3 [1]",4);
      emitV1("vst 1,16,0");
      break;
    case V1Builtin::Sum:
      emitV1("vld 1,16,0",3);
      emitV1("vred.add 18,1,0 [1]",4);
      break;
    case V1Builtin::Mac:
      emitV1("vld 1,16,0");
      emitV1("vld 2,17,0");
      emitV1("vbcast 3,18,0 [3]");
      idle(2);
      emitV1("vfma 1,3,2 [3]",3);
      emitV1("vst 1,16,0");
      break;
    case V1Builtin::PanelMac:
      emitV1("vld 2,17,0");
      emitV1("vbcast 1,0,0 [3]");
      emitV1("vbcast 3,18,0 [3]",3);
      emitV1("vfma 1,3,2 [3]",3);
      emit("addi r17 = r17, 32");
      emitV1("vld 2,17,0");
      emitV1("vbcast 3,19,0 [3]",3);
      emitV1("vfma 1,3,2 [3]",3);
      emitV1("vst 1,16,0");
      break;
    case V1Builtin::CopyVector:
      emitV1("vld 1,17,0",3);
      emitV1("vst 1,16,0");
      break;
    case V1Builtin::VarintLen:
      emitV1("varint.len 18,16,17",2);
      break;
    case V1Builtin::VarintDecode:
      emitV1("varint.d 18,16,17",2);
      break;
    case V1Builtin::Crc:
      emitV1("crc32c 18,16,17",2);
      break;
    case V1Builtin::Aes:
    case V1Builtin::AesLast:
      emitV1("vld 1,16,0");
      emitV1("vld 2,17,0",3);
      emitV1(builtin.kind==V1Builtin::Aes ? "aesenc 1,1,2" : "aesenclast 1,1,2",3);
      emitV1("vst 1,16,0");
      break;
    case V1Builtin::Copy:
      emitV1("dma.copy 16,17,18 [0]");
      emitV1("dma.wait 0,0,0");
      break;
    case V1Builtin::GetStart:
      emitV1("dma.get 16,17,18 ["+std::to_string(tag)+"]");
      break;
    case V1Builtin::Get2dStart: {
      constexpr unsigned descriptor = (19 << 3) | (20 << 9);
      emitV1("dma.get2d 16,17,18 ["+std::to_string(descriptor|tag)+"]");
      break;
    }
    case V1Builtin::DmaWait:
      emitV1("dma.wait "+std::to_string(tag)+",0,0");
      break;
    case V1Builtin::GlobalReadonly: break;
    case V1Builtin::Load:
      emitV1("ldg.async 0,16,0");
      emitV1("ldg.wait 18,0,0");
      break;
    }
    if (builtin.scalarResult) put(call);
  }

  void instruction(Instruction &i){
    if(isa<PHINode>(i))return;
    if(auto *b=dyn_cast<BinaryOperator>(&i)){binary(*b);return;}
    if (auto *freeze = dyn_cast<FreezeInst>(&i)) {
      require(V1ScalarAbi && !i.getType()->isVectorTy(), "only V1 scalar freeze is supported");
      auto *operand = freeze->getOperand(0);
      // V1 scalar lowering gives SSA values concrete bits. For literal undef
      // or poison, choose zero once and give every use the same result.
      if (isa<UndefValue>(operand)) constant(18, 0);
      else get(operand, 18);
      put(i);
      return;
    }
    if(i.getOpcode()==Instruction::FNeg){
      require(V1ScalarAbi&&i.getType()->isFloatTy(),"unsupported FP negation type");
      // LLVM fneg flips the sign bit without evaluating an FP operation.
      get(i.getOperand(0),16);constant(17,0x80000000u);
      emit("xor r18 = r16, r17");put(i);return;
    }
    if(auto *c=dyn_cast<ICmpInst>(&i)){if(branchComparison(*c))return;if(Latches.count(i.getParent())&&c->hasOneUse()&&cast<BranchInst>(i.getParent()->getTerminator())->getCondition()==c)return;compare(*c);return;}
    if(auto *extract=dyn_cast<ExtractElementInst>(&i)){
      auto *index=dyn_cast<ConstantInt>(extract->getIndexOperand());
      require(vectorF32(extract->getVectorOperandType())&&index&&index->getValue().ult(8),"V1 extract requires a static binary32 lane index");
      getVector(extract->getVectorOperand(),1);
      emitV1("vext 18,1,0 ["+std::to_string(1+16*index->getZExtValue())+"]");
      put(i);return;
    }
    if(auto *l=dyn_cast<LoadInst>(&i)){load(*l);return;}
    if(auto *s=dyn_cast<StoreInst>(&i)){store(*s);return;}
    if(auto *g=dyn_cast<GetElementPtrInst>(&i)){gep(*g);return;}
    if(auto *a=dyn_cast<AllocaInst>(&i)){emit("addi r18 = r7, "+std::to_string(Objects.at(a)));put(i);return;}
    if(auto *b=dyn_cast<BranchInst>(&i)){
      if(Latches.count(b->getParent())){countedLatch(Counted.at(Latches.at(b->getParent())));return;}
      if(b->isUnconditional())edge(b->getParent(),b->getSuccessor(0));
      else{
        auto *cmp=dyn_cast<ICmpInst>(b->getCondition());
        bool falseInP3=false;
        if(cmp&&branchComparison(*cmp))falseInP3=!emitComparison(*cmp);
        else{get(b->getCondition(),16);emit("cmp.eq p2, p3 = r16, r0");}
        auto no=fresh();
        emit(std::string(falseInP3?"(p3)":"(p2)")+" br "+no);
        edge(b->getParent(),b->getSuccessor(0));label(no);edge(b->getParent(),b->getSuccessor(1));
      }return;
    }
    if(auto *ret=dyn_cast<ReturnInst>(&i)){
      if(auto *value=ret->getReturnValue()){
        get(value,8);
        extendAbi(8,value->getType(),F.getAttributes().getRetAttrs());
      }else constant(8,0);
      if(!Calls&&!V1ScalarAbi){emit("halt");return;}
      unsigned savedSp=V1ScalarAbi?23:5;
      frameLoad(6,8);frameLoad(savedSp,0);
      if(V1ScalarAbi){
        if(Calls){
          emit("addi r20 = r7, "+std::to_string(Frame));
          emit("cmp.eq p2, p3 = "+r(savedSp)+", r20");emit("(p3) br L_call_fault");
        }
        emit("bset b0 = r6");
      }
      emit("mov r7 = "+r(savedSp));
      if(Native||V1ScalarAbi){
        if(!V1ScalarAbi)emit("bset b0 = r6");
        emit("br.ret b0");
      }
      else emit("br L_return_dispatch");
      return;
    }
    if(auto *s=dyn_cast<SelectInst>(&i)){get(s->getCondition(),16);get(s->getTrueValue(),17);get(s->getFalseValue(),18);emit("cmp.eq p2, p3 = r16, r0");emit("(p3) mov r18 = r17");put(i);return;}
    if(auto *c=dyn_cast<CastInst>(&i)){
      auto code=c->getOpcode();require(code==Instruction::Trunc||code==Instruction::ZExt||code==Instruction::SExt||code==Instruction::PtrToInt||code==Instruction::IntToPtr||code==Instruction::BitCast,"unsupported cast");
      get(c->getOperand(0),18);if(code==Instruction::SExt)sign(18,width(c->getOperand(0)->getType()));put(i);return;
    }
    if(auto *m=dyn_cast<MemIntrinsic>(&i)){memoryIntrinsic(*m);return;}
    if(auto *call=dyn_cast<CallInst>(&i)){
      auto *callee=call->getCalledFunction();require(callee,"indirect call unsupported");
      if(callee->getName()=="__strata_frame_base" || callee->getName()=="__strata_global_end"){
        require(call->arg_empty()&&call->getType()->isIntegerTy(64),"invalid runtime layout intrinsic signature");
        if(callee->getName()=="__strata_frame_base"){if(Calls)constant(18,StackFloor);else emit("mov r18 = r7");}else constant(18,GlobalEnd);
        put(i);return;
      }
      if(const auto *builtin=v1Builtin(callee->getName())){emitV1Builtin(*call,*builtin);return;}
      if(Calls&&!callee->isIntrinsic()){
        require(!call->isMustTailCall(),"musttail call unsupported");
        require((V1ScalarAbi&&Native)||call->arg_size()<=RegisterArguments,
                "more than eight call arguments unsupported");
        const uint64_t outgoing=stackArgumentBytes(call->arg_size(),Capacity-StackFloor);
        if(outgoing){
          // Keep r7 on the fixed frame while reading caller values and writing
          // the separate, aligned argument record below that frame.
          checkStackFloor(outgoing);
          emit("addi r24 = r7, -"+std::to_string(outgoing));
        }
        auto *active=activeLoop(i.getParent());if(active)saveCounter(*active);
        unsigned index=0;
        for(auto &value:call->args()){
          const bool onStack=index>=RegisterArguments;
          unsigned arg=onStack?16:8+index;
          get(value.get(),arg);
          if(V1ScalarAbi)extendAbi(arg,value->getType(),callee->getAttributes().getParamAttrs(index));
          else mask(arg,width(value->getType()));
          if(onStack){
            emit("addi r60 = r24, "+std::to_string(8*(index-RegisterArguments)));
            emit("st.lsd [r60] = "+r(arg));
          }
          index++;
        }
        if(outgoing)emit("mov r7 = r24");
        unsigned site=Sites->at(&i);if(Native)emit("br.call b0 = "+Functions->at(callee));else{constant(6,site);emit("br "+Functions->at(callee));}label("L_call_cont_"+std::to_string(site));
        if(outgoing){
          checkStackTop(outgoing);
          emit("addi r7 = r7, "+std::to_string(outgoing));
        }
        if(active)restoreCounter(*active);
        if(!call->getType()->isVoidTy()){emit("mov r18 = r8");put(i);}return;
      }
      auto id=callee->getIntrinsicID();
      if(id==Intrinsic::fma||id==Intrinsic::fmuladd){
        requireBinary32Mode();
        if(vectorF32(call->getType())){
          for(unsigned n=0;n<3;++n)getVector(call->getArgOperand(n),n+1);
          emitV1("vfma 3,1,2 [1]",4);putVector(i,3);return;
        }
        require(V1ScalarAbi&&call->getType()->isFloatTy(),"unsupported fused arithmetic type");
        get(call->getArgOperand(0),16);get(call->getArgOperand(1),17);get(call->getArgOperand(2),18);
        emitV1("fma 18,16,17 [1]",4);put(i);return;
      }
      if(id==Intrinsic::lifetime_start||id==Intrinsic::lifetime_end||id==Intrinsic::assume||id==Intrinsic::experimental_noalias_scope_decl)return;
      if(id==Intrinsic::ctpop||id==Intrinsic::ctlz||id==Intrinsic::cttz){
        get(call->getArgOperand(0),16);unsigned n=width(call->getType());
        emit(std::string(id==Intrinsic::ctpop?"popc":id==Intrinsic::ctlz?"clz":"ctz")+" r18 = r16");
        if(id==Intrinsic::ctlz&&n<64)emit("addi r18 = r18, -"+std::to_string(64-n));
        if(id==Intrinsic::cttz&&n<64){constant(17,n);emit("cmp.ltu p2, p3 = r18, r17");emit("(p3) mov r18 = r17");}
        put(i);return;
      }
      if(id==Intrinsic::smin||id==Intrinsic::smax||id==Intrinsic::umin||id==Intrinsic::umax){
        get(call->getArgOperand(0),16);get(call->getArgOperand(1),17);
        bool isSigned=id==Intrinsic::smin||id==Intrinsic::smax;bool maximum=id==Intrinsic::smax||id==Intrinsic::umax;
        if(isSigned){sign(16,width(call->getType()));sign(17,width(call->getType()));}
        emit(std::string(isSigned?"cmp.lt":"cmp.ltu")+" p2, p3 = r16, r17");emit("mov r18 = r16");emit(std::string(maximum?"(p2)":"(p3)")+" mov r18 = r17");put(i);return;
      }

      throw std::runtime_error("unsupported remaining call: "+callee->getName().str());
    }
    throw std::runtime_error("unsupported instruction: "+std::string(i.getOpcodeName()));
  }
  void serialize(Constant *c,Type *t,std::vector<uint8_t> &bytes,uint64_t at){
    if(isa<ConstantAggregateZero>(c)||isa<ConstantPointerNull>(c))return;
    if(auto *f=dyn_cast<ConstantFP>(c)){
      require(V1ScalarAbi&&t->isFloatTy(),"only V1 binary32 initializer supported");
      uint32_t bits=f->getValueAPF().bitcastToAPInt().getZExtValue();
      for(unsigned i=0;i<4;++i)bytes.at(at+i)=uint8_t(bits>>(8*i));
      return;
    }
    if(auto *ci=dyn_cast<ConstantInt>(c)){auto n=std::max(1u,width(t)/8);for(unsigned k=0;k<n;k++)bytes.at(at+k)=uint8_t(ci->getZExtValue()>>(k*8));return;}
    if(vectorF32(t)){
      for(unsigned n=0;n<8;++n){
        auto *element=c->getAggregateElement(n);
        require(element,"unsupported V1 vector initializer");
        serialize(element,cast<FixedVectorType>(t)->getElementType(),bytes,at+n*4);
      }
      return;
    }
    if(auto *array=dyn_cast<ArrayType>(t)){for(uint64_t n=0;n<array->getNumElements();n++){auto *element=c->getAggregateElement(unsigned(n));require(element,"unsupported global array initializer");serialize(element,array->getElementType(),bytes,at+n*size(array->getElementType()));}return;}
    if(auto *st=dyn_cast<StructType>(t)){const auto *layout=DL.getStructLayout(st);for(unsigned n=0;n<st->getNumElements();n++){auto *element=c->getAggregateElement(n);require(element,"unsupported struct initializer");serialize(element,st->getElementType(n),bytes,at+layout->getElementOffset(n));}return;}
    throw std::runtime_error("unsupported global initializer");
  }
public:
  Emitter(Module &m,Function &f,const TargetMachine &target,raw_ostream &out,uint64_t capacity,bool spillAll,bool calls=false,bool root=true,const std::map<const Function*,std::string>* functions=nullptr,const std::map<const Instruction*,unsigned>* sites=nullptr,bool native=false,bool global=false):M(m),F(f),Target(target),DL(m.getDataLayout()),Out(out),Capacity(capacity),SpillAll(spillAll),Global(global),Calls(calls),Root(root),Native(native),Functions(functions),Sites(sites){}
  void run(){
    require(!F.isVarArg(),"variadic entry unsupported");
    require((V1ScalarAbi&&Native)||F.arg_size()<=RegisterArguments,"at most eight scalar arguments supported");
    if(!F.getReturnType()->isVoidTy())width(F.getReturnType());
    for(auto &g:M.globals()){require(!g.isDeclaration()&&!g.isThreadLocal(),"external/thread-local global unsupported");require(g.getAddressSpace()==0,"nonlocal global unsupported");GlobalEnd=alignToValue(GlobalEnd,std::max<uint64_t>(8,g.getAlign().valueOrOne().value()));Globals[&g]=GlobalEnd;require(size(g.getValueType())<=Capacity-std::min(Capacity,GlobalEnd),"globals exceed local memory");GlobalEnd+=alignToValue(size(g.getValueType()),8);}
    StackFloor=alignToValue(std::max(GlobalEnd,Capacity/2),32);
    if(V1ScalarAbi){
      require(!Root||F.arg_empty(),"V1 bootstrap entry must take no arguments");
      require(!Root||F.getReturnType()->isVoidTy()||F.getReturnType()->isIntegerTy(64),
              "V1 bootstrap entry must return a 64-bit integer or void");
      StackFloor=alignToValue(Capacity/2,32);
      require(GlobalEnd<=StackFloor,"V1 globals exceed the arena");
    }
    const uint64_t incoming=V1ScalarAbi&&Native?stackArgumentBytes(F.arg_size(),Capacity-StackFloor):0;
    if(Calls||V1ScalarAbi){allocate(8);allocate(8);}
    // Retain the published scalar schedules for functions with ordinary scalar
    // IR. Builtin expansions use the compact paths to keep their address facts
    // in registers and stay within the checked state budget.
    UsesV1Builtins=V1ScalarAbi&&llvm::any_of(instructions(F),[](const Instruction &i){
      const auto *call=dyn_cast<CallBase>(&i);
      const auto *callee=call?call->getCalledFunction():nullptr;
      return callee&&v1Builtin(callee->getName());
    });
    recognizeLoops();
    allocateRegisters();
    for(auto &a:F.args()){require(!a.hasByValAttr()&&!a.hasStructRetAttr()&&!a.hasInAllocaAttr()&&!a.hasByRefAttr()&&!a.hasPreallocatedAttr(),"aggregate argument ABI unsupported");width(a.getType());if(!Homes.count(&a))Slots[&a]=allocate(8);}
    unsigned b=0;for(auto &block:F){Labels[&block]=(Calls?Functions->at(&F)+"_":"")+"L_block_"+std::to_string(b++);for(auto &i:block){
      if(vectorF32(i.getType())){
        require(isa<LoadInst>(i)||isa<BinaryOperator>(i)||
                (isa<CallInst>(i)&&cast<CallInst>(i).getCalledFunction()&&
                 (cast<CallInst>(i).getCalledFunction()->getIntrinsicID()==Intrinsic::fma||
                  cast<CallInst>(i).getCalledFunction()->getIntrinsicID()==Intrinsic::fmuladd)),
                "unsupported V1 vector value origin");
        VectorSlots[&i]=allocate(32,32);
      }else if(!i.getType()->isVoidTy()){width(i.getType());if(!Homes.count(&i))Slots[&i]=allocate(8);}
      if(auto *p=dyn_cast<PHINode>(&i))Temps[p]=allocate(8);
      if(auto *a=dyn_cast<AllocaInst>(&i)){require(&block==&F.getEntryBlock(),"alloca outside entry unsupported");auto *count=dyn_cast<ConstantInt>(a->getArraySize());require(count&&count->getValue().getActiveBits()<=32,"dynamic/huge alloca unsupported");auto bytes=size(a->getAllocatedType());require(count->getZExtValue()<=Capacity/std::max<uint64_t>(bytes,1),"alloca exceeds capacity");Objects[a]=allocate(bytes*count->getZExtValue(),a->getAlign().value());}
    }}
    for(auto &block:F)if(Setups.count(&block)){auto &child=Counted.at(Setups.at(&block));(void)child;if(auto *parent=activeLoop(&block))if(!parent->save)parent->save=allocate(8);}
    for(auto &block:F)for(auto &i:block)if(realCall(i))if(auto *loop=activeLoop(&block))if(!loop->save)loop->save=allocate(8);
    Frame=alignToValue(Next,32);require(Frame<=Capacity && GlobalEnd<=Capacity-Frame,"globals and frame overlap");if(Calls||V1ScalarAbi)require(StackFloor<=Capacity&&Frame<=Capacity-StackFloor,"function frame exceeds reserved stack");
    Out<<"// LLVM "<<LLVM_VERSION_STRING<<" custom TargetMachine; frame="<<Frame<<" local="<<Capacity<<" regalloc="<<(SpillAll?"spill-all":Global?"global":"block-local")<<" homes="<<Homes.size()<<" spills="<<Slots.size()<<" abi="<<(V1ScalarAbi?"v1-scalar":Native?"native":Calls?"direct":"inlined")<<" control-flow="<<ControlMode<<" loop-exits="<<LoopExits<<" counted="<<Counted.size()<<" stack_floor="<<(Calls?StackFloor:Capacity-Frame)<<"\n";
    if(V1ScalarAbi&&Root){
      constant(1,32);constant(2,0);constant(3,16);
      constant(4,StackFloor);constant(5,StackFloor);constant(7,Capacity);
    }else if(!Calls)constant(7,Capacity-Frame);else if(Root){constant(7,Capacity);constant(6,0);}
    if(!Calls||Root)for(auto &g:M.globals()){
      std::vector<uint8_t> bytes(alignToValue(size(g.getValueType()),8),0);serialize(g.getInitializer(),g.getValueType(),bytes,0);
      for(uint64_t n=0;n<bytes.size();n+=8){uint64_t value=0;for(unsigned k=0;k<8;k++)value|=uint64_t(bytes[n+k])<<(8*k);constant(16,Globals.at(&g)+n);constant(17,value);emit("st.lsd [r16] = r17");}
    }
    if(V1ScalarAbi&&!Calls){
      emit("br.call b0 = L_v1_entry");label(fresh());emit("halt");label("L_v1_entry");
      // Only bootstrap can enter this function. Its constant, checked SP
      // makes the aligned frame subtraction safe before the first store.
      emit("mov r23 = r7");
      emit("addi r7 = r7, -"+std::to_string(Frame));
      frameStore(23,0);emit("bget r6 = b0");frameStore(6,8);
    }
    if(Native&&Root){emit("br.call b0 = "+Functions->at(&F));label(fresh());emit("halt");}
    const unsigned savedSp=V1ScalarAbi?23:5;
    if(Calls){
      label(Functions->at(&F));
      if(V1ScalarAbi){
        checkStackFloor(Frame);
        checkStackTop(incoming);
        constant(20,31);emit("and r20 = r7, r20");
        emit("cmp.eq p2, p3 = r20, r0");emit("(p3) br L_call_fault");
      }else{
        constant(20,StackFloor+Frame);emit("cmp.ltu p2, p3 = r7, r20");emit("(p2) br L_call_fault");
      }
      emit("mov "+r(savedSp)+" = r7");emit("addi r7 = r7, -"+std::to_string(Frame));
      frameStore(savedSp,0);if(Native)emit("bget r6 = b0");frameStore(6,8);
    }
    unsigned index=0;for(auto &a:F.args()){
      const bool onStack=index>=RegisterArguments;
      unsigned arg=onStack?16:8+index;
      if(onStack){
        emit("addi r60 = "+r(savedSp)+", "+std::to_string(8*(index-RegisterArguments)));
        emit("ld.lsd r16 = [r60]");idle(3);
      }
      mask(arg,width(a.getType()));
      if(Homes.count(&a))emit("mov "+r(Homes.at(&a))+" = "+r(arg));else frameStore(arg,Slots.at(&a));
      index++;
    }
    if(Counted.empty()){for(auto &block:F){label(Labels.at(&block));for(auto &i:block)instruction(i);}}
    else {std::set<BasicBlock*> seen;for(auto *block:ReversePostOrderTraversal<Function*>(&F)){seen.insert(block);label(Labels.at(block));for(auto &i:*block)instruction(i);}for(auto &block:F)if(!seen.count(&block)){label(Labels.at(&block));for(auto &i:block)instruction(i);}}
    Code.write(Out,ControlMode=="prepared"||ControlMode=="all",F,Target,Frame);
  }
};
class EmitPass final:public ModulePass {
 const TargetMachine &Target;raw_ostream &Out;std::string Entry;uint64_t Capacity;bool SpillAll,Calls,Native,Global;
public:static char ID;EmitPass(const TargetMachine &target,raw_ostream &out,std::string entry,uint64_t capacity,bool spillAll,bool calls,bool native,bool global):ModulePass(ID),Target(target),Out(out),Entry(std::move(entry)),Capacity(capacity),SpillAll(spillAll),Calls(calls),Native(native),Global(global){}
 bool runOnModule(Module &m)override{
   auto *f=m.getFunction(Entry);require(f&&!f->isDeclaration(),"entry function missing");
   if(!Calls){Emitter(m,*f,Target,Out,Capacity,SpillAll,false,true,nullptr,nullptr,false,Global).run();return false;}
   std::set<Function*> reachable;std::vector<Function*> queue{f};
   while(!queue.empty()){auto *next=queue.back();queue.pop_back();if(!reachable.insert(next).second)continue;for(auto &block:*next)for(auto &i:block)if(auto *call=dyn_cast<CallBase>(&i)){auto *callee=call->getCalledFunction();require(callee,"indirect call unsupported");if(!loweredCall(*callee))queue.push_back(callee);}}
   std::map<const Function*,std::string> functions;std::map<const Instruction*,unsigned> sites;unsigned id=0,site=1;
   for(auto &fn:m)if(reachable.count(&fn)){functions[&fn]="L_function_"+std::to_string(id++);for(auto &block:fn)for(auto &i:block)if(auto *call=dyn_cast<CallBase>(&i)){auto *callee=call->getCalledFunction();if(!loweredCall(*callee))sites[&i]=site++;}}
   Emitter(m,*f,Target,Out,Capacity,SpillAll,true,true,&functions,&sites,Native,Global).run();
   for(auto &fn:m)if(&fn!=f&&reachable.count(&fn))Emitter(m,fn,Target,Out,Capacity,SpillAll,true,false,&functions,&sites,Native,Global).run();
   if(!Native){Out<<"L_return_dispatch:\n{ cmp.eq p2, p3 = r6, r0 }\n{ (p2) br L_program_halt }\n";
   for(unsigned n=1;n<site;n++)Out<<"{ movi r16 = "<<n<<" }\n{ cmp.eq p2, p3 = r6, r16 }\n{ (p2) br L_call_cont_"<<n<<" }\n";
   Out<<"{ br L_call_fault }\nL_program_halt:\n{ halt }\n";}
   ControlEmission fault;
   fault.label("L_call_fault");
   fault.emit("movi r60 = -8");
   fault.emit("ld.lsd r0 = [r60]");
   fault.emit("nop.n 2");
   fault.emit("halt");
   fault.write(Out,false,*f,Target,0);
   return false;
 }
};char EmitPass::ID=0;
class StrataTargetMachine final:public TargetMachine {
 std::unique_ptr<V1Subtarget> V1Machine;
 std::string Entry;uint64_t Capacity;bool SpillAll=false,Calls=false,Native=false,Global=false;
public:
 StrataTargetMachine(const Target &t,const Triple &triple,StringRef cpu,StringRef fs,const TargetOptions &options,std::optional<Reloc::Model>,std::optional<CodeModel::Model>,CodeGenOptLevel,bool):TargetMachine(t,Layout,triple,cpu,fs,options),Capacity(524288){if(V1UseMachine)V1Machine=std::make_unique<V1Subtarget>(*this);}
 const TargetSubtargetInfo *getSubtargetImpl(const Function &)const override{return V1Machine.get();}
 void configure(std::string entry,uint64_t capacity,bool spillAll,bool calls,bool native,bool global){Entry=std::move(entry);Capacity=capacity;SpillAll=spillAll;Calls=calls;Native=native;Global=global;}
 bool addPassesToEmitFile(PassManagerBase &pm,raw_pwrite_stream &out,raw_pwrite_stream*,CodeGenFileType type,bool,MachineModuleInfoWrapperPass*)override{
   if(type!=CodeGenFileType::AssemblyFile)return true;pm.add(new EmitPass(*this,out,Entry,Capacity,SpillAll,Calls,Native,Global));return false;
 }
};
static void validateMemory(Type *t,const DataLayout &input,const DataLayout &target) {
 if(auto *a=dyn_cast<ArrayType>(t))validateMemory(a->getElementType(),input,target);
 else if(auto *st=dyn_cast<StructType>(t)){require(!st->isOpaque(),"opaque struct unsupported");for(auto *element:st->elements())validateMemory(element,input,target);}
 else if(!vectorF32(t))width(t);
 require(input.getTypeAllocSize(t)==target.getTypeAllocSize(t)&&input.getABITypeAlign(t)==target.getABITypeAlign(t),"input data layout is incompatible with STRATA memory layout");
}
static void validateModuleLayout(Module &module) {
 auto input=module.getDataLayoutStr().empty()?DataLayout(Layout):module.getDataLayout();
 require(input.isLittleEndian()&&input.getPointerSizeInBits()==64,"input requires little-endian 64-bit pointers");
 DataLayout target(Layout);
 require(module.alias_empty()&&module.ifunc_empty(),"global aliases/ifuncs unsupported");
 for(auto &g:module.globals())validateMemory(g.getValueType(),input,target);
 for(auto &f:module)for(auto &block:f)for(auto &i:block){
   if(auto *a=dyn_cast<AllocaInst>(&i))validateMemory(a->getAllocatedType(),input,target);
   if(auto *l=dyn_cast<LoadInst>(&i))validateMemory(l->getType(),input,target);
   if(auto *st=dyn_cast<StoreInst>(&i))validateMemory(st->getValueOperand()->getType(),input,target);
   if(auto *g=dyn_cast<GetElementPtrInst>(&i))validateMemory(g->getSourceElementType(),input,target);
 }
 module.setDataLayout(Layout);module.setTargetTriple(Triple(NativeTriple));
}
static std::unique_ptr<Module> readModule(const char *path,LLVMContext &context) {
 SMDiagnostic diag;auto module=parseIRFile(path,diag,context);
 if(!module){diag.print("strata-llc",errs());throw std::runtime_error("cannot read LLVM module: "+std::string(path));}
 require(!verifyModule(*module,&errs()),"invalid LLVM IR: "+std::string(path));
 if(V1NativeTarget){
   require(module->getTargetTriple().str()==NativeTriple,"native V1 input requires the strata64-unknown-none triple: "+std::string(path));
   require(module->getDataLayoutStr()==Layout,"native V1 input requires the exact STRATA data layout: "+std::string(path));
 }
 validateModuleLayout(*module);
 return module;
}
static unsigned abiExtension(AttributeSet attrs){
 if(attrs.hasAttribute(Attribute::SExt))return 1;
 if(attrs.hasAttribute(Attribute::ZExt))return 2;
 return 0;
}
static unsigned nativeExtension(Type *type,AttributeSet attrs){
 unsigned bits=width(type),extension=abiExtension(attrs);
 if(type->isFloatTy()){require(!extension,"invalid V1 binary32 extension");return 2;}
 if(bits==64)return 0;
 if(bits==1){require(extension!=1,"V1 bool ABI requires zero extension");return 2;}
 require(extension,"V1 narrow call operand requires explicit signext or zeroext");
 return extension;
}
static void checkNativeSignature(const FunctionType &type,AttributeList a,AttributeList b){
 for(unsigned n=0;n<type.getNumParams();n++)
   require(nativeExtension(type.getParamType(n),a.getParamAttrs(n))==
           nativeExtension(type.getParamType(n),b.getParamAttrs(n)),"incompatible V1 argument extension");
 if(!type.getReturnType()->isVoidTy())
   require(nativeExtension(type.getReturnType(),a.getRetAttrs())==
           nativeExtension(type.getReturnType(),b.getRetAttrs()),"incompatible V1 result extension");
}
static void validateNativeCall(const CallBase &call,const Function &callee){
 require(!callee.isVarArg(),"V1 native calls require fixed scalar arguments");
 checkNativeSignature(*callee.getFunctionType(),callee.getAttributes(),call.getAttributes());
}
static void linkModules(int argc,char **argv) {
 require(argc>=4,"usage: strata-llc --link output.ll input.ll...");
 V1NativeTarget=std::string_view(argv[1])=="--link-v1-native-target";
 bool verifyNative=V1NativeTarget||std::string_view(argv[1])=="--link-v1-native";
 V1ScalarAbi=verifyNative;
 LLVMContext context;
 std::vector<std::unique_ptr<Module>> modules;
 struct Signature {Type *type;const Function *function;unsigned convention,addressSpace;};
 std::map<std::string,Signature> signatures;
 for(int n=3;n<argc;n++) {
   auto module=readModule(argv[n],context);
   for(auto &value:module->global_values()) {
     if(value.hasLocalLinkage())continue;
     auto *function=dyn_cast<Function>(&value);
     Signature signature{value.getValueType(),function,function?function->getCallingConv():0,value.getAddressSpace()};
     auto name=value.getName().str();auto found=signatures.find(name);
     if(found!=signatures.end()) {
       const auto &prior=found->second;
       require(prior.type==signature.type&&bool(prior.function)==bool(function)&&prior.convention==signature.convention&&prior.addressSpace==signature.addressSpace,"incompatible external declaration: "+name+" in "+argv[n]);
       if(verifyNative&&function&&!function->isIntrinsic())
         checkNativeSignature(*function->getFunctionType(),prior.function->getAttributes(),function->getAttributes());
     }else signatures[name]=signature;
   }
   modules.push_back(std::move(module));
 }
 auto linked=std::move(modules.front());Linker linker(*linked);
 for(size_t n=1;n<modules.size();n++)require(!linker.linkInModule(std::move(modules[n])),"LLVM translation-unit link failed");
 require(!verifyModule(*linked,&errs()),"invalid linked LLVM module");
 SmallVector<char,0> bytes;raw_svector_ostream buffer(bytes);linked->print(buffer,nullptr);
 std::error_code ec;raw_fd_ostream file(argv[2],ec);require(!bool(ec),"cannot open linked output: "+ec.message());file<<StringRef(bytes.data(),bytes.size());file.flush();require(!file.has_error(),"linked LLVM write failed");
}
static void validateCalls(Function &f,std::set<Function*> &active,std::set<Function*> &done,bool calls=false){
 if(done.count(&f))return;if(active.count(&f)){require(calls,"recursive calls unsupported");return;}active.insert(&f);
 for(auto &block:f){for(auto &i:block){if(auto *call=dyn_cast<CallBase>(&i)){
   require(!isa<InvokeInst>(call)&&!isa<CallBrInst>(call),"exceptional call unsupported");auto *callee=call->getCalledFunction();require(callee,"indirect call unsupported");
   require(!call->hasOperandBundles()||(V1ScalarAbi&&callee->getIntrinsicID()==Intrinsic::assume),"call operand bundles unsupported");
   for(unsigned n=0;n<call->arg_size();n++)for(auto attribute:{Attribute::ByVal,Attribute::StructRet,Attribute::InAlloca,Attribute::ByRef,Attribute::Preallocated})require(!call->paramHasAttr(n,attribute),"aggregate call argument ABI unsupported");
   require(call->getFunctionType()==callee->getFunctionType()&&call->getCallingConv()==callee->getCallingConv(),"incompatible call signature: "+callee->getName().str());
   if(callee->getName()=="__strata_frame_base" || callee->getName()=="__strata_global_end"){require(callee->isDeclaration()&&callee->arg_empty()&&callee->getReturnType()->isIntegerTy(64),"invalid runtime layout intrinsic declaration");continue;}
   if(const auto *builtin=v1Builtin(callee->getName())){validateV1Builtin(*callee,*call,*builtin);continue;}
   if(!callee->isIntrinsic()){require(!callee->isDeclaration(),"unresolved external call: "+callee->getName().str());if(V1ScalarAbi&&calls)validateNativeCall(*call,*callee);validateCalls(*callee,active,done,calls);}
 }}}
 active.erase(&f);done.insert(&f);
}
#include "verify-emission.h"
int main(int argc,char **argv){
 bool fallbackAllowed=false,loopFallbackAllowed=false;
 try{
   if(argc==2&&std::string(argv[1])=="--version"){outs()<<"strata-llc LLVM "<<LLVM_VERSION_STRING<<" typed-ir-backend-v13\n";return 0;}
   if(argc>=2&&(std::string_view(argv[1])=="--link"||std::string_view(argv[1])=="--link-v1-native"||std::string_view(argv[1])=="--link-v1-native-target")){linkModules(argc,argv);return 0;}
   require(argc>=5,"usage: strata-llc input.ll entry output.s local_bytes [--spill-all|--regalloc spill-all|block-local|global] [--calls|--native-calls] [--control-flow baseline|prepared|counted|all] [--loop-exits staged|split] [--v1-loop-opt off|vector|dma|all]");
   bool spillAll=false,calls=false,native=false,global=false,allocationSet=false,controlSet=false,exitsSet=false,loopOptSet=false,driverVerification=false,mc=false;
   for(int n=5;n<argc;n++){std::string flag=argv[n];
     if(flag=="--control-flow"&&!controlSet){require(n+1<argc,"missing control-flow strategy");ControlMode=argv[++n];require(ControlMode=="baseline"||ControlMode=="prepared"||ControlMode=="counted"||ControlMode=="all","unknown control-flow strategy");controlSet=true;}
     else if(flag=="--loop-exits"&&!exitsSet){require(n+1<argc,"missing loop-exit strategy");LoopExits=argv[++n];require(LoopExits=="staged"||LoopExits=="split","unknown loop-exit strategy");exitsSet=true;}
     else if(flag=="--v1-loop-opt"&&!loopOptSet){
       require(n+1<argc,"missing V1 loop optimization mode");
       V1LoopMode=argv[++n];
       require(V1LoopMode=="off"||V1LoopMode=="vector"||V1LoopMode=="dma"||V1LoopMode=="all","unknown V1 loop optimization mode");
       loopOptSet=true;
     }
     else if(flag=="--verify-tool"&&VerifyTool.empty()){require(n+1<argc,"missing verifier executable");VerifyTool=argv[++n];}
     else if(flag=="--verify-profile"&&VerifyProfile.empty()){require(n+1<argc,"missing verification profile");VerifyProfile=argv[++n];}
     else if(flag=="--spill-all"&&!allocationSet){spillAll=true;allocationSet=true;}
     else if(flag=="--regalloc"&&!allocationSet){require(n+1<argc,"missing register-allocation strategy");std::string strategy=argv[++n];require(strategy=="spill-all"||strategy=="block-local"||strategy=="global","unknown register-allocation strategy");spillAll=strategy=="spill-all";global=strategy=="global";allocationSet=true;}
     else if(flag=="--v1-mc-stream"&&!mc)mc=true;
     else if(flag=="--v1-machine-stream"&&!mc){mc=true;V1UseMachine=true;}
     else if(flag=="--v1-scalar-abi"&&!V1ScalarAbi)V1ScalarAbi=true;
     else if(flag=="--v1-driver-verification"&&!driverVerification)driverVerification=true;
     else if(flag=="--v1-native-target"&&!V1NativeTarget)V1NativeTarget=true;
     else if(flag=="--calls"&&!calls)calls=true;
     else if(flag=="--native-calls"&&!calls){calls=true;native=true;}
     else throw std::runtime_error("unknown, conflicting or duplicate backend flag");
   }
   uint64_t capacity=std::stoull(argv[4]);require(capacity>=256&&capacity<=524288&&capacity%32==0,"invalid local capacity");
   require(!V1ScalarAbi||!calls||native,"V1 scalar ABI requires inlining or native calls");
   require(!mc||V1ScalarAbi,"MC stream requires the V1 ABI");
   require(!V1NativeTarget||V1ScalarAbi,"native STRATA target requires the V1 ABI");
   require(V1LoopMode=="off"||V1ScalarAbi,"V1 loop optimization requires the V1 ABI");
   if(mc)MCStream=std::make_unique<V1MCStream>();
   fallbackAllowed=ControlMode!="baseline";
   loopFallbackAllowed=V1LoopMode!="off"&&!driverVerification;
   LLVMContext context;auto module=readModule(argv[1],context);auto *entry=module->getFunction(argv[2]);require(entry&&!entry->isDeclaration(),"entry function missing");std::set<Function*> active,done;validateCalls(*entry,active,done,calls);
   for(auto *function:done)if(!calls&&function!=entry){function->removeFnAttr(Attribute::NoInline);function->removeFnAttr(Attribute::OptimizeNone);function->addFnAttr(Attribute::AlwaysInline);}
   legacy::PassManager prepare;if(!calls)prepare.add(createAlwaysInlinerLegacyPass());prepare.add(createSROAPass());prepare.add(createInstructionCombiningPass());prepare.add(createCFGSimplificationPass());prepare.run(*module);require(!verifyModule(*module,&errs()),"invalid transformed LLVM IR");
   if(V1ScalarAbi||ControlMode=="counted"||ControlMode=="all") {
     LoopAnalysisManager lam;FunctionAnalysisManager fam;CGSCCAnalysisManager cgam;ModuleAnalysisManager mam;PassBuilder pb;
     pb.registerModuleAnalyses(mam);pb.registerCGSCCAnalyses(cgam);pb.registerFunctionAnalyses(fam);pb.registerLoopAnalyses(lam);pb.crossRegisterProxies(lam,fam,cgam,mam);
     const bool vector=V1LoopMode=="vector"||V1LoopMode=="all";
     const bool dma=V1LoopMode=="dma"||V1LoopMode=="all";
     FunctionPassManager normalize;
     if(vector||dma) {
       normalize.addPass(LoopSimplifyPass());
       normalize.addPass(LCSSAPass());
     }
     for(auto &function:*module)if(!function.isDeclaration()) {
       normalize.run(function,fam);
       if(V1ScalarAbi&&done.count(&function))optimizeV1Loops(function,fam,vector,dma,alignToValue(capacity/2,32));
     }
     if(ControlMode=="counted"||ControlMode=="all") {
       FunctionPassManager rotate;
       rotate.addPass(LoopSimplifyPass());
       rotate.addPass(createFunctionToLoopPassAdaptor(LoopRotatePass()));
       rotate.addPass(LCSSAPass());
       for(auto &function:*module)if(!function.isDeclaration())rotate.run(function,fam);
     }
     require(!verifyModule(*module,&errs()),"invalid normalized loop IR");
   }
   TargetRegistry::RegisterTarget(StrataTarget,"strata64","STRATA-64 experimental scalar","STRATA",[](Triple::ArchType arch){return arch==Triple::UnknownArch;});RegisterTargetMachine<StrataTargetMachine> registration(StrataTarget);
   auto tm=std::unique_ptr<TargetMachine>(StrataTarget.createTargetMachine(Triple(NativeTriple),"generic","",TargetOptions{},Reloc::Static,CodeModel::Small));require(bool(tm),"target registration failed");static_cast<StrataTargetMachine*>(tm.get())->configure(argv[2],capacity,spillAll,calls,native,global);
   // Build into a memory stream first: failed lowering never leaves partial assembly.
   SmallVector<char,0> bytes;raw_svector_ostream buffer(bytes);legacy::PassManager emit;
   require(!tm->addPassesToEmitFile(emit,buffer,nullptr,CodeGenFileType::AssemblyFile),"assembly emission unavailable");emit.run(*module);
   StringRef assembly(bytes.data(),bytes.size());
   // V1 field bundles are interpreted only by the V1 driver, which verifies
   // the final relocated STRATA04 bytes before publishing an executable.
   if(!V1ScalarAbi||!assembly.contains("\n{ @v1 "))
     verifyEmission(assembly,capacity,argv[0]);
   std::error_code ec;raw_fd_ostream file(argv[3],ec);require(!bool(ec),"cannot open output: "+ec.message());file<<(MCStream?MCStream->bytes():assembly);file.flush();require(!file.has_error(),"backend output write failed");return 0;
 }catch(const std::exception &error){
   try{
     if(loopFallbackAllowed)
       return retryBackend(argc,argv,"--v1-loop-opt","off","V1 loop optimization fallback to off",error.what());
     if(fallbackAllowed)
       return retryBackend(argc,argv,"--control-flow","baseline","control-flow fallback to baseline",error.what());
   }catch(const std::exception &fallback){
     errs()<<"strata-llc fallback: "<<fallback.what()<<"\n";return 1;
   }
   errs()<<"strata-llc: "<<error.what()<<"\n";return 1;
 }
}
