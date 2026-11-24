// Included by v1-loop-opt.h after the shared local-array and loop analysis.
struct V1PanelProduct {
  CallInst *read;
  Value *shift;
  Value *coefficient;

  static std::optional<V1PanelProduct> match(Value *value, const V1UnitLoop &loop,
                                             SmallPtrSetImpl<Instruction *> &used) {
    auto *mul = dyn_cast<BinaryOperator>(value);
    if (!mul || mul->getOpcode() != Instruction::Mul || !mul->getType()->isIntegerTy(32) ||
        mul->hasNoUnsignedWrap() || mul->hasNoSignedWrap())
      return {};
    auto *coefficient = mul->getOperand(0);
    auto *lane = mul->getOperand(1);
    auto invariant = [&](Value *v) {
      auto *instruction = dyn_cast<Instruction>(v);
      return !instruction || instruction->getParent() != loop.body;
    };
    if (invariant(lane))
      std::swap(lane, coefficient);
    if (!invariant(coefficient))
      return {};
    auto *truncate = dyn_cast<TruncInst>(lane);
    auto *shift = truncate ? dyn_cast<BinaryOperator>(truncate->getOperand(0)) : nullptr;
    auto *read = shift ? dyn_cast<CallInst>(shift->getOperand(0)) : nullptr;
    if (!shift || shift->getOpcode() != Instruction::LShr || shift->isExact() ||
        !read || read->getParent() != loop.body || !read->getCalledFunction() ||
        read->getCalledFunction()->getName() != "__strata_v1_load_global64")
      return {};
    used.insert(mul);
    used.insert(truncate);
    used.insert(shift);
    used.insert(read);
    return V1PanelProduct{read, shift->getOperand(1), coefficient};
  }
};

// Check each lane of the bounded matrix. LLVM can express the packed address
// with shifts and disjoint ORs instead of division, remainder and addition.
static std::optional<APInt> panelInteger(Value *v, const V1UnitLoop &loop, unsigned lane,
                                         SmallPtrSetImpl<Instruction *> &used, unsigned depth = 0) {
  if (depth == 12)
    return {};
  if (auto *constant = dyn_cast<ConstantInt>(v))
    return constant->getValue();
  if (v == loop.index)
    return APInt(64, lane);
  auto *op = dyn_cast<BinaryOperator>(v);
  if (!op || op->getParent() != loop.body || !op->getType()->isIntegerTy(64))
    return {};
  auto left = panelInteger(op->getOperand(0), loop, lane, used, depth + 1);
  auto right = panelInteger(op->getOperand(1), loop, lane, used, depth + 1);
  if (!left || !right || left->getBitWidth() != 64 || right->getBitWidth() != 64)
    return {};
  used.insert(op);
  bool wrap = false, signedWrap = false;
  APInt result(64, 0);
  switch (op->getOpcode()) {
  case Instruction::And: return *left & *right;
  case Instruction::Or:
    if (cast<PossiblyDisjointInst>(op)->isDisjoint() && left->intersects(*right))
      return {};
    return *left | *right;
  case Instruction::LShr:
    if (right->uge(64) || (op->isExact() && left->countr_zero() < right->getZExtValue()))
      return {};
    return left->lshr(*right);
  case Instruction::Shl:
    if (right->uge(64))
      return {};
    result = left->ushl_ov(*right, wrap);
    if (op->hasNoSignedWrap())
      (void)left->sshl_ov(*right, signedWrap);
    break;
  case Instruction::Add:
    result = left->uadd_ov(*right, wrap);
    if (op->hasNoSignedWrap())
      (void)left->sadd_ov(*right, signedWrap);
    break;
  case Instruction::Mul:
    result = left->umul_ov(*right, wrap);
    if (op->hasNoSignedWrap())
      (void)left->smul_ov(*right, signedWrap);
    break;
  default: return {};
  }
  if (wrap || signedWrap)
    return {};
  return result;
}

static void boundPanelReads(const V1UnitLoop &loop) {
  for (auto &instruction : *loop.body) {
    auto *call = dyn_cast<CallInst>(&instruction);
    if (!call || !call->getCalledFunction() ||
        call->getCalledFunction()->getName() != "__strata_v1_load_global64")
      continue;
    uint64_t mask = 0;
    SmallPtrSet<Instruction *, 16> uses;
    bool known = true;
    for (unsigned lane = 0; lane < loop.maximum; ++lane) {
      auto address = panelInteger(call->getArgOperand(0), loop, lane, uses);
      if (!address) {
        known = false;
        break;
      }
      mask |= address->getZExtValue();
    }
    if (known) {
      // Every source bit observed across the proved lane interval is retained.
      IRBuilder<> builder(call);
      auto *masked = builder.CreateAnd(call->getArgOperand(0), builder.getInt64(mask));
      call->setArgOperand(0, masked);
    }
  }
}

static StoreInst *matrixStore(const V1UnitLoop &loop) {
  StoreInst *result = nullptr;
  for (auto &i : *loop.body)
    if (auto *store = dyn_cast<StoreInst>(&i)) {
      if (result || !store->isSimple() || !store->getValueOperand()->getType()->isIntegerTy(32))
        return nullptr;
      result = store;
    }
  return result;
}

struct V1PanelLoop {
  V1Array output;
  uint64_t base;
  Value *coefficients[2];
};

static std::optional<V1PanelLoop> matchPanelLoop(const V1UnitLoop &loop, StoreInst &store,
                                                 const V1Array &output) {
  auto *sum = dyn_cast<BinaryOperator>(store.getValueOperand());
  if (!sum || sum->getOpcode() != Instruction::Add || sum->hasNoUnsignedWrap() ||
      sum->hasNoSignedWrap() || output.alignment < Align(32))
    return {};
  for (auto &phi : loop.body->phis())
    if (&phi != loop.index)
      return {};
  auto *branch = cast<BranchInst>(loop.body->getTerminator());
  SmallPtrSet<Instruction *, 32> used{branch, loop.index, cast<Instruction>(branch->getCondition()),
                                    cast<Instruction>(loop.index->getIncomingValueForBlock(loop.body)),
                                    &store, output.element, sum};
  auto a = V1PanelProduct::match(sum->getOperand(0), loop, used);
  auto b = V1PanelProduct::match(sum->getOperand(1), loop, used);
  if (!a || !b || a->read == b->read)
    return {};
  auto first = panelInteger(a->read->getArgOperand(0), loop, 0, used);
  auto second = panelInteger(b->read->getArgOperand(0), loop, 0, used);
  if (!first || !second)
    return {};
  if (first->ugt(*second)) {
    std::swap(a, b);
    std::swap(first, second);
  }
  const uint64_t base = first->getZExtValue();
  const uint64_t bytes = 64 * ((loop.maximum + 7) / 8);
  if (base % 8 || base >= V1ReferenceDramBytes || bytes > V1ReferenceDramBytes - base)
    return {};
  for (unsigned lane = 0; lane < loop.maximum; ++lane) {
    for (unsigned row = 0; row < 2; ++row) {
      const auto &product = row == 0 ? *a : *b;
      auto address = panelInteger(product.read->getArgOperand(0), loop, lane, used);
      auto shift = panelInteger(product.shift, loop, lane, used);
      uint64_t expected = base + 64 * (lane / 8) + 32 * row + 4 * (lane % 8 & ~1u);
      if (!address || *address != expected || !shift || *shift != 32 * (lane % 2))
        return {};
    }
  }
  for (auto &i : *loop.body) {
    if (!used.contains(&i))
      return {};
    for (auto *user : i.users())
      if (cast<Instruction>(user)->getParent() != loop.body)
        return {};
  }
  return V1PanelLoop{output, base, {a->coefficient, b->coefficient}};
}

static bool coversPanelRange(const V1UnitLoop &loop, uint64_t base, DominatorTree &dominators) {
  const uint64_t bytes = 64 * ((loop.maximum + 7) / 8);
  for (auto &i : instructions(*loop.body->getParent())) {
    auto *call = dyn_cast<CallInst>(&i);
    if (!call || !call->getCalledFunction() ||
        call->getCalledFunction()->getName() != "__strata_v1_global_readonly" ||
        !dominators.dominates(call, loop.entry->getTerminator()))
      continue;
    auto *start = dyn_cast<ConstantInt>(call->getArgOperand(0));
    auto *size = dyn_cast<ConstantInt>(call->getArgOperand(1));
    if (!start || !size)
      continue;
    uint64_t begin = start->getZExtValue(), length = size->getZExtValue();
    if (begin <= base && length <= V1ReferenceDramBytes - begin &&
        base - begin <= length && bytes <= length - (base - begin))
      return true;
  }
  return false;
}

static void emitPanelLoop(const V1UnitLoop &loop, const V1PanelLoop &matrix) {
  auto &function = *loop.body->getParent();
  auto &module = *function.getParent();
  IRBuilder<> builder(&function.getEntryBlock(), function.getEntryBlock().getFirstInsertionPt());
  auto *pointer = builder.getPtrTy();
  auto *u64 = builder.getInt64Ty();
  auto builtin = [&](StringRef name, ArrayRef<Type *> args) {
    auto *type = FunctionType::get(builder.getVoidTy(), args, false);
    if (auto *decl = module.getFunction(name))
      require(decl->getFunctionType() == type && decl->isDeclaration() &&
              decl->getCallingConv() == CallingConv::C, "conflicting V1 DMA declaration");
    return module.getOrInsertFunction(name, type);
  };
  auto get = builtin("__strata_v1_dma_get_start", {pointer, u64, u64, u64});
  auto wait = builtin("__strata_v1_dma_wait", {u64});
  auto mac = builtin("__strata_v1_i32x8_panel_mac", {pointer, pointer, u64, u64});
  auto copy = builtin("__strata_v1_copy32", {pointer, pointer});
  auto scratch = [&](unsigned bytes, StringRef name) {
    auto *slot = builder.CreateAlloca(ArrayType::get(builder.getInt8Ty(), bytes), nullptr, name);
    slot->setAlignment(Align(32));
    return slot;
  };
  auto *left = scratch(64, "strata.panel.0");
  auto *right = scratch(64, "strata.panel.1");
  Value *panels[] = {left, right};
  auto *accumulator = scratch(32, "strata.panel.sum");

  auto block = [&](StringRef name) {
    return BasicBlock::Create(function.getContext(), name, &function, loop.body);
  };
  auto *start = block("strata.panel.start");
  auto *done = block("strata.panel.done");
  auto *entry = loop.entry->getTerminator();
  for (unsigned i = 0; i < entry->getNumSuccessors(); ++i)
    if (entry->getSuccessor(i) == loop.body)
      entry->setSuccessor(i, start);
  for (auto &phi : loop.exit->phis())
    phi.addIncoming(phi.getIncomingValueForBlock(loop.body), done);
  builder.SetInsertPoint(done);
  builder.CreateBr(loop.exit);

  auto issue = [&](unsigned panel) {
    builder.CreateCall(get, {panels[panel % 2], builder.getInt64(matrix.base + 64 * panel),
                            builder.getInt64(64), builder.getInt64(panel % 2)});
  };
  auto compute = [&](unsigned panel) {
    builder.CreateCall(mac, {accumulator, panels[panel % 2],
        builder.CreateZExt(matrix.coefficients[0], u64),
        builder.CreateZExt(matrix.coefficients[1], u64)});
  };
  auto *storeLast = block("strata.panel.store.last");
  builder.SetInsertPoint(storeLast);
  auto *lastBase = builder.CreatePHI(pointer, 3);
  auto *lastColumn = builder.CreatePHI(u64, 3);
  auto *copyLast = block("strata.panel.copy.last");
  auto *tailEntry = block("strata.panel.tail.entry");
  auto *remaining = builder.CreateSub(loop.count, lastColumn);
  builder.CreateCondBr(builder.CreateICmpEQ(remaining, builder.getInt64(8)), copyLast, tailEntry);
  builder.SetInsertPoint(copyLast);
  builder.CreateCall(copy, {lastBase, accumulator});
  builder.CreateBr(done);

  auto *tail = block("strata.panel.tail");
  builder.SetInsertPoint(tailEntry);
  auto *tailCount = builder.CreateAnd(remaining, builder.getInt64(7));
  builder.CreateCondBr(builder.CreateICmpNE(tailCount, builder.getInt64(0)), tail, done);
  builder.SetInsertPoint(tail);
  auto *index = builder.CreatePHI(u64, 2);
  index->addIncoming(builder.getInt64(0), tailEntry);
  auto *bounded = builder.CreateAnd(index, builder.getInt64(7));
  auto *from = builder.CreateGEP(builder.getInt32Ty(), accumulator, bounded);
  auto *to = builder.CreateGEP(builder.getInt32Ty(), lastBase, bounded);
  auto *word = builder.CreateAlignedLoad(builder.getInt32Ty(), from, Align(4));
  builder.CreateAlignedStore(word, to, Align(4));
  auto *advanceIndex = builder.CreateAdd(index, builder.getInt64(1));
  index->addIncoming(advanceIndex, tail);
  builder.CreateCondBr(builder.CreateICmpULT(advanceIndex, tailCount), tail, done);

  unsigned count = (loop.maximum + 7) / 8;
  builder.SetInsertPoint(start);
  issue(0);
  for (unsigned panel = 0; panel < count; ++panel) {
    const unsigned column = 8 * panel;
    builder.CreateCall(wait, {builder.getInt64(panel % 2)});
    BasicBlock *next = nullptr;
    if (panel + 1 < count) {
      auto *advance = block("strata.panel.prefetch");
      auto *last = block("strata.panel.last");
      next = block("strata.panel.next");
      builder.CreateCondBr(builder.CreateICmpUGT(loop.count, builder.getInt64(column + 8)),
                           advance, last);
      builder.SetInsertPoint(advance);
      issue(panel + 1);
      compute(panel);
      builder.CreateCall(copy, {arrayAt(builder, matrix.output, column), accumulator});
      builder.CreateBr(next);
      builder.SetInsertPoint(last);
    }
    compute(panel);
    lastBase->addIncoming(arrayAt(builder, matrix.output, column), builder.GetInsertBlock());
    lastColumn->addIncoming(builder.getInt64(column), builder.GetInsertBlock());
    builder.CreateBr(storeLast);
    if (next)
      builder.SetInsertPoint(next);
  }
}
