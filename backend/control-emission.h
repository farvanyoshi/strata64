// Private structured assembly emission. Placement never crosses a label or a
// previous transfer and never moves an existing operation or adds maturation nops.
#pragma once
struct EmittedLine {
  enum Kind { Bundle, Label } kind;
  std::string text;
  std::optional<uint64_t> frameOffset = std::nullopt;
};
class ControlEmission {
  std::vector<EmittedLine> Lines;
  static std::string operation(std::string text) {
    if(!text.empty()&&text[0]=='(')text=text.substr(text.find(')')+2);
    if(text.compare(0,4,"@v1 ")==0)text=text.substr(4);
    return text.substr(0,text.find(' '));
  }
  static bool transfer(const std::string &op) {return op=="br"||op=="br.call"||op=="br.ret"||op=="br.cloop"||op=="halt"||op=="dma.wait"||op=="ldg.wait";}
  static bool blocksPreparation(const std::string &text) {
    if(text.compare(0,4,"@v1 ")==0)return true;
    if(text.find(" ; bprep ")!=std::string::npos)return true;
    auto op=operation(text);return transfer(op)||op=="nop.n"||op=="lc.set";
  }
  static uint64_t cycles(const std::string &text) {return operation(text)=="nop.n"?std::stoull(text.substr(text.find_last_of(' ')+1)):1;}
  bool place(size_t begin,size_t end,unsigned reg,const std::string &target) {
    uint64_t distance=0;
    for(size_t n=end;n>begin;) {
      --n;distance+=cycles(Lines[n].text);
      if(distance>=4&&!blocksPreparation(Lines[n].text)) {
        Lines[n].text+=" ; bprep b"+std::to_string(reg)+" = "+target;return true;
      }
    }
    return false;
  }
public:
  void emit(const std::string &text){Lines.push_back({EmittedLine::Bundle,text});}
  void frameAddress(uint64_t offset) {
    Lines.push_back({EmittedLine::Bundle,"addi r60 = r7, "+std::to_string(offset),offset});
  }
  void label(const std::string &text){Lines.push_back({EmittedLine::Label,text});}
  void write(raw_ostream &out,bool prepared,Function &function,const TargetMachine &target,uint64_t frame) {
    if(V1UseMachine) {
      V1MachineStream machine(*MCStream,function,target,frame);
      for(const auto &line:Lines) {
        if (line.kind==EmittedLine::Label) machine.label(line.text);
        else if (line.frameOffset) machine.frameAddress(*line.frameOffset);
        else machine.bundle(line.text);
      }
      machine.lowerFrameAddresses();
      if(prepared)machine.prepare();
      machine.write();
    }
    // Keep the historical assembly view for the existing compatibility check.
    if(prepared) {
      size_t begin=0;
      for(size_t n=0;n<Lines.size();n++) {
        if(Lines[n].kind==EmittedLine::Label){begin=n+1;continue;}
        auto text=Lines[n].text;auto op=operation(text);
        if(op=="br.call") {
          auto target=text.substr(text.find(" = ")+3);
          // Destination wins if there is capacity for only one preparation.
          place(begin,n,1,target);
          if(n+1<Lines.size()&&Lines[n+1].kind==EmittedLine::Label)place(begin,n,2,Lines[n+1].text);
        } else if(op=="br") {
          auto target=text.substr(text.find_last_of(' ')+1);
          if(place(begin,n,3,target)) {
            auto guard=text[0]=='('?text.substr(0,text.find(')')+2):std::string();
            Lines[n].text=guard+"br.reg b3";
          }
        }
        if(transfer(op))begin=n+1;
      }
    }
    for(const auto &line:Lines) {
      if(line.kind==EmittedLine::Label) {
        if(MCStream&&!V1UseMachine)MCStream->label(line.text);
        out<<line.text<<":\n";
      } else {
        if(MCStream&&!V1UseMachine)MCStream->bundle(line.text);
        out<<"{ "<<line.text<<" }\n";
      }
    }
  }
};
