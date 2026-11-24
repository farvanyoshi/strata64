// STRATA V1 loop transforms. The independent image verifier checks the result.
#pragma once

namespace {

struct V1UnitLoop {
  BasicBlock *body;
  BasicBlock *entry;
  BasicBlock *exit;
  PHINode *index;
  Value *count;
  uint64_t maximum;

  static std::optional<V1UnitLoop> analyze(Loop &loop, ScalarEvolution &se) {
    auto *body = loop.getHeader();
    auto *entry = loop.getLoopPredecessor();
    auto *exit = loop.getUniqueExitBlock();
    auto *branch = dyn_cast<BranchInst>(body->getTerminator());
    if (!entry || !exit || loop.getNumBlocks() != 1 || !branch || !branch->isConditional())
      return {};
    auto *test = dyn_cast<ICmpInst>(branch->getCondition());
    if (!test || !test->getOperand(0)->getType()->isIntegerTy(64))
      return {};
    auto keepGoing = branch->getSuccessor(0) == body ? test->getPredicate()
                                                     : test->getInversePredicate();
    for (auto &phi : body->phis()) {
      auto *recurrence = dyn_cast<SCEVAddRecExpr>(se.getSCEV(&phi));
      if (!phi.getType()->isIntegerTy(64) || !recurrence || recurrence->getLoop() != &loop ||
          !recurrence->getStart()->isZero() || !recurrence->getStepRecurrence(se)->isOne())
        continue;
      auto *next = phi.getIncomingValueForBlock(body);
      bool nextFirst = test->getOperand(0) == next;
      if (!nextFirst && test->getOperand(1) != next)
        continue;
      auto pred = nextFirst ? keepGoing : ICmpInst::getSwappedPredicate(keepGoing);
      auto *count = test->getOperand(nextFirst ? 1 : 0);
      if ((pred != ICmpInst::ICMP_NE && pred != ICmpInst::ICMP_ULT) ||
          !loop.isLoopInvariant(count))
        continue;
      auto *bound = se.getSCEV(count);
      auto maximum = se.getUnsignedRangeMax(bound);
      if (maximum.isZero() || maximum.ugt(32))
        continue;
      if (se.getUnsignedRangeMin(bound).isZero() &&
          !se.isLoopEntryGuardedByCond(&loop, ICmpInst::ICMP_NE,
                                       bound, se.getZero(count->getType())))
        continue;
      return V1UnitLoop{body, entry, exit, &phi, count, maximum.getZExtValue()};
    }
    return {};
  }
};

struct V1Array {
  Value *base;
  GetElementPtrInst *element;
  std::optional<uint64_t> address;
  Align alignment;
};

static std::optional<uint64_t> absolutePointer(Value *value) {
  auto *expression = dyn_cast<ConstantExpr>(value);
  if (!expression || expression->getOpcode() != Instruction::IntToPtr)
    return {};
  if (auto *constant = dyn_cast<ConstantInt>(expression->getOperand(0));
      constant && constant->getType()->isIntegerTy(64))
    return constant->getZExtValue();
  return {};
}

static std::optional<V1Array> localArray(Value *pointer, const V1UnitLoop &loop,
                                         uint64_t arena, const DataLayout &layout) {
  auto *gep = dyn_cast<GetElementPtrInst>(pointer);
  if (!gep || gep->getParent() != loop.body || gep->getPointerAddressSpace() != 0)
    return {};
  SmallMapVector<Value *, APInt, 4> terms;
  APInt offset(64, 0);
  if (!gep->collectOffset(layout, 64, terms, offset) || !offset.isZero() ||
      terms.size() != 1 || terms.front().first != loop.index || terms.front().second != 4)
    return {};
  auto *base = gep->getPointerOperand();
  uint64_t bytes = 4 * loop.maximum;
  if (auto address = absolutePointer(base)) {
    if (*address && *address < arena && bytes <= arena - *address)
      return V1Array{base, gep, address, commonAlignment(Align(32), *address)};
  } else if (auto *global = dyn_cast<GlobalVariable>(base)) {
    if (global->hasInitializer() && !global->isThreadLocal() &&
        layout.getTypeAllocSize(global->getValueType()).getKnownMinValue() >= bytes)
      return V1Array{base, gep, {}, std::max(Align(8), global->getAlign().valueOrOne())};
  }
  return {};
}

static bool disjointArrays(const V1Array &left, const V1Array &right, uint64_t bytes,
                            AAResults &aa) {
  if (left.address && right.address)
    return *left.address + bytes <= *right.address || *right.address + bytes <= *left.address;
  return !left.address && !right.address &&
         aa.alias(MemoryLocation(left.base, bytes), MemoryLocation(right.base, bytes)) ==
             AliasResult::NoAlias;
}

struct V1FloatLoop {
  BinaryOperator *arithmetic;
  PHINode *accumulator;
  BinaryOperator *sum;
  std::vector<V1Array> arrays;

  static std::optional<V1FloatLoop> analyze(const V1UnitLoop &loop, uint64_t arena) {
    auto &layout = loop.body->getModule()->getDataLayout();
    LoadInst *inputs[2]{};
    StoreInst *store = nullptr;
    PHINode *acc = nullptr;
    BinaryOperator *result = nullptr;
    BinaryOperator *sum = nullptr;
    unsigned loads = 0;
    for (auto &i : *loop.body) {
      if (auto *load = dyn_cast<LoadInst>(&i)) {
        if (loads == 2 || !load->isSimple() || !load->getType()->isFloatTy())
          return {};
        inputs[loads++] = load;
      } else if (auto *s = dyn_cast<StoreInst>(&i)) {
        if (store || !s->isSimple() || !s->getValueOperand()->getType()->isFloatTy())
          return {};
        store = s;
      } else if (i.getType()->isFloatTy()) {
        if (auto *phi = dyn_cast<PHINode>(&i)) {
          if (acc)
            return {};
          acc = phi;
        } else if (auto *op = dyn_cast<BinaryOperator>(&i)) {
          if (op->getFastMathFlags().any())
            return {};
          if (!result)
            result = op;
          else if (!sum)
            sum = op;
          else
            return {};
        } else {
          return {};
        }
      } else if (i.mayHaveSideEffects() && !i.isTerminator()) {
        return {};
      }
    }
    if (loads != 2 || !result ||
        (result->getOpcode() != Instruction::FAdd && result->getOpcode() != Instruction::FSub &&
         result->getOpcode() != Instruction::FMul))
      return {};
    auto *left = dyn_cast<LoadInst>(result->getOperand(0));
    auto *right = dyn_cast<LoadInst>(result->getOperand(1));
    if (!left || !right || left == right || left->getParent() != loop.body ||
        right->getParent() != loop.body || !left->hasOneUse() || !right->hasOneUse() ||
        !result->hasOneUse())
      return {};
    std::vector<V1Array> arrays;
    for (auto *load : {left, right}) {
      auto array = localArray(load->getPointerOperand(), loop, arena, layout);
      if (!array)
        return {};
      arrays.push_back(*array);
    }
    if (store) {
      if (acc || sum || store->getValueOperand() != result)
        return {};
      auto array = localArray(store->getPointerOperand(), loop, arena, layout);
      if (!array)
        return {};
      arrays.push_back(*array);
    } else {
      if (!acc || !sum || result->getOpcode() != Instruction::FMul ||
          sum->getOpcode() != Instruction::FAdd || sum->getOperand(0) != acc ||
          sum->getOperand(1) != result || acc->getIncomingValueForBlock(loop.body) != sum ||
          !acc->hasOneUse())
        return {};
    }
    SmallPtrSet<Instruction *, 16> supported{loop.body->getTerminator(), loop.index, left, right, result};
    supported.insert(cast<Instruction>(loop.index->getIncomingValueForBlock(loop.body)));
    supported.insert(cast<Instruction>(cast<BranchInst>(loop.body->getTerminator())->getCondition()));
    for (const auto &array : arrays)
      supported.insert(array.element);
    if (store)
      supported.insert(store);
    else {
      supported.insert(acc);
      supported.insert(sum);
    }
    if (llvm::any_of(*loop.body, [&](Instruction &i) { return !supported.contains(&i); }))
      return {};
    return V1FloatLoop{result, acc, sum, std::move(arrays)};
  }
};

// This equivalent mask gives the encoded scalar loop a finite address range,
// even after the verifier widens induction values on repeated backedges.
static void boundLocalIndices(const V1UnitLoop &loop, ArrayRef<V1Array> arrays) {
  const uint64_t mask = PowerOf2Ceil(loop.maximum) - 1;
  IRBuilder<> builder(loop.body, loop.body->getFirstNonPHIIt());
  auto *index = builder.CreateAnd(loop.index, builder.getInt64(mask), "strata.local.index");
  for (auto &array : arrays)
    for (auto &operand : array.element->indices())
      if (operand.get() == loop.index)
        operand.set(index);
}

static Value *arrayAt(IRBuilder<> &builder, const V1Array &array, unsigned lane) {
  if (array.address)
    return ConstantExpr::getIntToPtr(builder.getInt64(*array.address + 4 * lane),
                                     builder.getPtrTy());
  return builder.CreateGEP(builder.getInt8Ty(), array.base, builder.getInt64(4 * lane));
}

static StringRef vectorizeBinary32(const V1UnitLoop &loop, const V1FloatLoop &fp, AAResults &aa) {
  auto &function = *loop.body->getParent();
  if (function.hasFnAttribute(Attribute::StrictFP) ||
      function.getDenormalMode(APFloat::IEEEsingle()) != DenormalMode::getIEEE())
    return "requires the default IEEE binary32 environment";
  if (loop.maximum < 8)
    return "maximum trip count is below eight";
  const bool dot = fp.accumulator != nullptr;
  if (llvm::any_of(fp.arrays, [](const V1Array &array) { return array.alignment < Align(32); }))
    return "requires 32-byte aligned arrays";
  if (!dot && (!disjointArrays(fp.arrays[2], fp.arrays[0], 4 * loop.maximum, aa) ||
               !disjointArrays(fp.arrays[2], fp.arrays[1], 4 * loop.maximum, aa)))
    return "destination may overlap a source";
  for (auto &phi : loop.body->phis())
    if (&phi != loop.index && &phi != fp.accumulator)
      return "unsupported loop-carried value";
  for (auto &i : *loop.body)
    for (auto *user : i.users())
      if (auto *use = dyn_cast<Instruction>(user); use && use->getParent() != loop.body &&
          (&i != fp.sum || use->getParent() != loop.exit || !isa<PHINode>(use)))
        return "unsupported live-out value";
  for (auto &phi : loop.exit->phis())
    if (auto *i = dyn_cast<Instruction>(phi.getIncomingValueForBlock(loop.body));
        i && i->getParent() == loop.body && i != fp.sum)
      return "unsupported exit value";

  auto &context = function.getContext();
  auto block = [&](StringRef name) {
    return BasicBlock::Create(context, name, &function, loop.body);
  };
  auto *guard = block("strata.vector.guard");
  auto *tail = block("strata.vector.tail");
  auto *initial = dot ? fp.accumulator->getIncomingValueForBlock(loop.entry) : nullptr;
  auto *entry = loop.entry->getTerminator();
  for (unsigned successor = 0; successor < entry->getNumSuccessors(); ++successor)
    if (entry->getSuccessor(successor) == loop.body)
      entry->setSuccessor(successor, guard);
  IRBuilder<> tailBuilder(tail);
  auto *index = tailBuilder.CreatePHI(tailBuilder.getInt64Ty(), loop.maximum / 8 + 1);
  auto *acc = dot ? tailBuilder.CreatePHI(tailBuilder.getFloatTy(), loop.maximum / 8 + 1) : nullptr;
  if (acc)
    for (auto &phi : loop.exit->phis()) {
      auto *value = phi.getIncomingValueForBlock(loop.body);
      phi.addIncoming(value == fp.sum ? acc : value, tail);
    }
  else
    for (auto &phi : loop.exit->phis())
      phi.addIncoming(phi.getIncomingValueForBlock(loop.body), tail);
  for (auto &phi : loop.body->phis()) {
    phi.setIncomingBlock(phi.getBasicBlockIndex(loop.entry), tail);
    phi.setIncomingValueForBlock(tail, &phi == loop.index ? index : acc);
  }
  tailBuilder.CreateCondBr(tailBuilder.CreateICmpULT(index, loop.count), loop.body, loop.exit);

  IRBuilder<> builder(guard);
  auto *vector = FixedVectorType::get(builder.getFloatTy(), 8);
  Value *value = initial;
  for (unsigned start = 0; start + 8 <= loop.maximum; start += 8) {
    auto *group = block("strata.vector.group");
    index->addIncoming(builder.getInt64(start), builder.GetInsertBlock());
    if (acc)
      acc->addIncoming(value, builder.GetInsertBlock());
    builder.CreateCondBr(builder.CreateICmpUGE(loop.count, builder.getInt64(start + 8)), group, tail);
    builder.SetInsertPoint(group);
    auto *left = builder.CreateAlignedLoad(vector, arrayAt(builder, fp.arrays[0], start), Align(32));
    auto *right = builder.CreateAlignedLoad(vector, arrayAt(builder, fp.arrays[1], start), Align(32));
    auto *lanes = builder.CreateBinOp(fp.arithmetic->getOpcode(), left, right);
    if (dot) {
      for (unsigned lane = 0; lane < 8; ++lane)
        value = builder.CreateFAdd(value, builder.CreateExtractElement(lanes, builder.getInt32(lane)));
    } else {
      builder.CreateAlignedStore(lanes, arrayAt(builder, fp.arrays[2], start), Align(32));
    }
  }
  index->addIncoming(builder.getInt64(loop.maximum / 8 * 8), builder.GetInsertBlock());
  if (acc)
    acc->addIncoming(value, builder.GetInsertBlock());
  builder.CreateBr(tail);
  return {};
}

#include "v1-dma-loop.h"

static void optimizeV1Loops(Function &function, FunctionAnalysisManager &analyses,
                             bool vector, bool dma, uint64_t arena) {
  bool replaced = false;
  for (auto &block : function) {
    auto &loops = analyses.getResult<LoopAnalysis>(function);
    auto *loop = loops.getLoopFor(&block);
    if (!loop || loop->getHeader() != &block)
      continue;
    auto shape = V1UnitLoop::analyze(*loop, analyses.getResult<ScalarEvolutionAnalysis>(function));
    if (!shape)
      continue;
    auto fp = V1FloatLoop::analyze(*shape, arena);
    if (!fp) {
      auto *store = matrixStore(*shape);
      if (!store || !llvm::any_of(*shape->body, [](Instruction &i) {
            auto *call = dyn_cast<CallInst>(&i);
            auto *callee = call ? call->getCalledFunction() : nullptr;
            return callee && callee->getName() == "__strata_v1_load_global64";
          }))
        continue;
      auto output = localArray(store->getPointerOperand(), *shape, arena,
                               function.getParent()->getDataLayout());
      if (!output)
        continue;
      auto &se = analyses.getResult<ScalarEvolutionAnalysis>(function);
      if (shape->maximum > 24 &&
          se.isLoopEntryGuardedByCond(loop, ICmpInst::ICMP_ULE, se.getSCEV(shape->count),
                                    se.getConstant(shape->count->getType(), 24)))
        shape->maximum = 24;
      auto matrix = shape->maximum <= 24 ? matchPanelLoop(*shape, *store, *output) : std::nullopt;
      if (dma && matrix &&
          coversPanelRange(*shape, matrix->base, analyses.getResult<DominatorTreeAnalysis>(function))) {
        emitPanelLoop(*shape, *matrix);
        replaced = true;
        errs() << "V1 DMA selected " << function.getName() << "\n";
      } else {
        if (dma)
          errs() << "V1 DMA retained scalar " << function.getName()
                 << (matrix ? " (missing or insufficient immutable input range)\n"
                            : " (unsupported packed matrix loop)\n");
        boundPanelReads(*shape);
        // Use the same proved lane range for the scalar global address and
        // destination. Keep the actual induction update and latch intact.
        IRBuilder<> builder(shape->body, shape->body->getFirstNonPHIIt());
        auto *mask = builder.getInt64(PowerOf2Ceil(shape->maximum) - 1);
        auto *bounded = builder.CreateAnd(shape->index, mask, "strata.panel.index");
        auto *next = shape->index->getIncomingValueForBlock(shape->body);
        shape->index->replaceUsesWithIf(bounded, [&](Use &use) {
          auto *i = dyn_cast<Instruction>(use.getUser());
          return i && i->getParent() == shape->body && i != bounded && i != next &&
                 i != output->element;
        });
        builder.SetInsertPoint(output->element);
        auto *local = builder.CreateAnd(shape->index, mask, "strata.panel.output.index");
        for (auto &operand : output->element->indices())
          if (operand.get() == shape->index)
            operand.set(local);
      }
      analyses.invalidate(function, PreservedAnalyses::none());
      continue;
    }
    if (vector) {
      auto reason = vectorizeBinary32(*shape, *fp, analyses.getResult<AAManager>(function));
      errs() << "V1 vector " << (reason.empty() ? "selected " : "retained scalar ")
             << function.getName();
      if (!reason.empty())
        errs() << " (" << reason << ")";
      errs() << "\n";
    }
    boundLocalIndices(*shape, fp->arrays);
    analyses.invalidate(function, PreservedAnalyses::none());
  }
  if (replaced) {
    EliminateUnreachableBlocks(function);
    analyses.invalidate(function, PreservedAnalyses::none());
  }
}
} // namespace
