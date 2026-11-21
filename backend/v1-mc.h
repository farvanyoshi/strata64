// Bridge from the current scheduled operations to LLVM MC. The Rust V1
// encoder owns instruction bits, relocations and executable verification.
#pragma once

#include <llvm/MC/MCAsmInfo.h>
#include <llvm/MC/MCContext.h>
#include <llvm/MC/MCExpr.h>
#include <llvm/MC/MCInst.h>
#include <llvm/MC/MCSymbol.h>
#include "v1-mc-catalog.h"

class V1MCStream {
  MCAsmInfo AsmInfo;
  MCContext Context{Triple("strata64-unknown-none-elf"), &AsmInfo, nullptr, nullptr};
  std::string Records{"STRMC001"};

  static int64_t number(StringRef token) {
    int64_t value;
    require(!token.getAsInteger(0, value), "invalid scheduled MC integer");
    return value;
  }

  static int64_t reg(StringRef token, char bank) {
    require(token.consume_front(StringRef(&bank, 1)), "invalid scheduled MC register");
    return number(token);
  }

public:
  MCContext &context() { return Context; }

  // The selector still describes operations with the old emitter's syntax.
  // Convert each scheduled operation here before crossing the driver boundary.
  MCInst lower(StringRef text) {
    MCInst inst;
    text = text.trim();
    int64_t guard = 0, rd = 0, ra = 0, rb = 0;
    SmallVector<int64_t, 2> extensions;
    StringRef symbol;
    if (text.consume_front("(")) {
      auto [predicate, rest] = text.split(')');
      guard = reg(predicate, 'p');
      text = rest.trim();
    }
    bool fields = text.consume_front("@v1 ");
    auto parts = text.split(' ');
    StringRef name = parts.first, args = parts.second;
    if (fields) {
      auto [operands, ext] = args.split('[');
      SmallVector<StringRef, 3> split;
      operands.split(split, ',');
      require(split.size() == 3, "expected three scheduled MC fields");
      rd = number(split[0].trim());
      ra = number(split[1].trim());
      rb = number(split[2].trim());
      if (!ext.empty()) {
        ext = ext.trim();
        require(ext.consume_back("]"), "unterminated scheduled MC descriptor");
        split.clear();
        ext.split(split, ',');
        for (StringRef lane : split) extensions.push_back(number(lane.trim()));
      }
    } else {
      std::string clean = args.str();
      for (char &ch : clean)
        if (ch == '=' || ch == ',' || ch == '[' || ch == ']') ch = ' ';
      SmallVector<StringRef, 4> words;
      StringRef(clean).split(words, ' ', -1, false);
      auto size = [&](unsigned n) {
        require(words.size() == n, "unexpected operand count in scheduled MC " + name.str());
      };
      auto r = [&](unsigned i) { return reg(words[i], 'r'); };
      if (name == "br" || name == "br.cloop") {
        size(1); symbol = words[0];
      } else if (name == "br.call" || name == "bprep") {
        size(2); rd = reg(words[0], 'b'); symbol = words[1];
        if (name == "bprep") extensions.push_back(0);
      } else if (name == "br.ret" || name == "br.reg") {
        size(1); rd = reg(words[0], 'b');
      } else if (name == "bget") {
        size(2); rd = r(0); ra = reg(words[1], 'b');
      } else if (name == "bset") {
        size(2); rd = reg(words[0], 'b'); ra = r(1);
      } else if (name == "lc.get") {
        size(2); rd = r(0);
      } else if (name == "lc.set") {
        size(2); ra = r(1);
      } else if (name == "movi" || name == "addi" || name == "nop.n") {
        unsigned count = name == "movi" ? 2 : name == "addi" ? 3 : 1;
        size(count);
        if (count >= 2) rd = r(0);
        if (count == 3) ra = r(1);
        auto value = number(words.back());
        rb = uint64_t(value) & 63;
        if (value < -32 || value >= 32)
          extensions.push_back((uint64_t(value) >> 6) & 0x0fffffff);
        if (value < -(int64_t(1) << 33) || value >= (int64_t(1) << 33))
          extensions.push_back((uint64_t(value) >> 34) & 0x0fffffff);
      } else if (name.starts_with("cmp.")) {
        size(4); rd = reg(words[0], 'p'); ra = r(2); rb = r(3);
        require(reg(words[1], 'p') == rd + 1, "invalid MC predicate pair");
      } else if (name.starts_with("st.")) {
        size(2); ra = r(0); rd = r(1);
      } else if (name == "halt") {
        size(0);
      } else if (name.starts_with("ld.") || name == "mov" || name == "clz" ||
                 name == "ctz" || name == "popc") {
        size(2); rd = r(0); ra = r(1);
        if (name == "ld.lsw") name = "ld.lsw.u";
      } else {
        size(3); rd = r(0); ra = r(1); rb = r(2);
      }
      if (!symbol.empty())
        inst.addOperand(MCOperand::createExpr(MCSymbolRefExpr::create(
            Context.getOrCreateSymbol(symbol), Context)));
    }
    auto found = llvm::find(V1MCNames, name);
    require(found != std::end(V1MCNames), "unknown scheduled MC opcode " + name.str());
    inst.setOpcode(found - std::begin(V1MCNames));
    for (auto field : {guard, rd, ra, rb}) inst.addOperand(MCOperand::createImm(field));
    for (auto word : extensions) inst.addOperand(MCOperand::createImm(word));
    return inst;
  }

private:
  void byte(int64_t value) {
    require(value >= 0 && value <= 255, "scheduled MC byte out of range");
    Records.push_back(static_cast<char>(value));
  }

  void name(StringRef value) {
    byte(value.size());
    Records.append(value.data(), value.size());
  }

  void instruction(const MCInst &inst) {
    byte(inst.getOpcode());
    bool hasSymbol = inst.getOperand(0).isExpr();
    unsigned start = hasSymbol ? 1 : 0;
    for (unsigned i = 0; i < 4; ++i) byte(inst.getOperand(start+i).getImm());
    byte(inst.getNumOperands()-start-4);
    for (unsigned i = start+4; i < inst.getNumOperands(); ++i) {
      auto word = inst.getOperand(i).getImm();
      require(word >= 0 && word <= 0x0fffffff, "scheduled MC extension out of range");
      for (unsigned shift = 0; shift < 32; shift += 8) byte((word >> shift) & 255);
    }
    if (hasSymbol)
      name(cast<MCSymbolRefExpr>(inst.getOperand(0).getExpr())->getSymbol().getName());
    else byte(0);
  }

public:
  V1MCStream() {
    for (unsigned byte : V1MCCatalogHash) this->byte(byte);
  }

  void label(StringRef label) {
    byte(1);
    name(Context.getOrCreateSymbol(label)->getName());
  }

  void bundle(StringRef body) {
    SmallVector<StringRef, 8> operations;
    body.split(operations, ';');
    SmallVector<MCInst, 8> instructions;
    for (auto op : operations) instructions.push_back(lower(op));
    packet(instructions);
  }

  void packet(ArrayRef<MCInst> instructions) {
    byte(2);
    byte(instructions.size());
    for (const auto &inst : instructions) instruction(inst);
  }

  StringRef bytes() const { return Records; }
};
