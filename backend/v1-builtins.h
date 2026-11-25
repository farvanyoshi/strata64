// Private ABI for explicit V1 primitives. Scalar argument/result registers are
// scratch, as are v1-v3. Memory operations that return data complete their writes;
// the explicit split DMA operations retain the caller-selected tag.
#pragma once

struct V1Builtin {
  enum Kind { WindowOffset, Fma, VectorFma, Sum, Mac, PanelMac, CopyVector, VarintLen, VarintDecode, Crc, Aes, AesLast, Copy, GetStart, Get2dStart, DmaWait, GlobalReadonly, Load } kind;
  StringRef name, arguments;
  bool scalarResult;
};

static const V1Builtin *v1Builtin(StringRef name) {
  if (!V1ScalarAbi)
    return nullptr;
  static constexpr V1Builtin builtins[] = {
    {V1Builtin::WindowOffset, "__strata_v1_window_offset", "uu",  true},
    {V1Builtin::Fma,          "__strata_v1_f32_fma",       "uuu", true},
    {V1Builtin::VectorFma,    "__strata_v1_f32x8_fma",     "ppp", false},
    {V1Builtin::Sum,          "__strata_v1_f32x8_sum",     "p",   true},
    {V1Builtin::Mac,          "__strata_v1_i32x8_mac",     "ppu", false},
    {V1Builtin::PanelMac,     "__strata_v1_i32x8_panel_mac", "ppuu", false},
    {V1Builtin::CopyVector,   "__strata_v1_copy32",       "pp",  false},
    {V1Builtin::VarintLen,    "__strata_v1_varint_len",    "uu",  true},
    {V1Builtin::VarintDecode, "__strata_v1_varint_decode", "uu",  true},
    {V1Builtin::Crc,          "__strata_v1_crc32c",        "uu",  true},
    {V1Builtin::Aes,          "__strata_v1_aesenc",        "pp",  false},
    {V1Builtin::AesLast,      "__strata_v1_aesenclast",    "pp",  false},
    {V1Builtin::Copy,         "__strata_v1_dma_copy",      "uuu", false},
    {V1Builtin::GetStart,     "__strata_v1_dma_get_start", "puuu", false},
    {V1Builtin::Get2dStart,   "__strata_v1_dma_get2d_start", "puuuuu", false},
    {V1Builtin::DmaWait,      "__strata_v1_dma_wait",      "u",    false},
    {V1Builtin::GlobalReadonly, "__strata_v1_global_readonly", "uu", false},
    {V1Builtin::Load,         "__strata_v1_load_global64", "u",   true},
  };
  for (const auto &builtin : builtins)
    if (builtin.name == name)
      return &builtin;
  return nullptr;
}

static void validateV1Builtin(const Function &callee, const CallBase &call,
                              const V1Builtin &builtin) {
  bool valid = callee.isDeclaration() && !callee.isVarArg() &&
               callee.getCallingConv() == CallingConv::C &&
               call.arg_size() == builtin.arguments.size() &&
               (builtin.scalarResult ? callee.getReturnType()->isIntegerTy(64)
                                     : callee.getReturnType()->isVoidTy());
  if (valid)
    for (unsigned i = 0; i < call.arg_size(); ++i) {
      auto *type = call.getArgOperand(i)->getType();
      valid &= builtin.arguments[i] == 'p'
                 ? type->isPointerTy() && type->getPointerAddressSpace() == 0
                 : type->isIntegerTy(64);
    }
  require(valid && !cast<CallInst>(call).isMustTailCall(),
          "invalid V1 builtin declaration or call: " + callee.getName().str());
}

static bool loweredCall(const Function &callee) {
  auto name = callee.getName();
  return callee.isIntrinsic() || name == "__strata_frame_base" ||
         name == "__strata_global_end" || v1Builtin(name);
}
