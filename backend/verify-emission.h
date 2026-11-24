// Independent final-byte verification for standalone use as well as typed CLI
// compilation. Subprocess arguments are passed directly; no shell is involved.
#pragma once
static std::string VerifyTool,VerifyProfile;
static void verifyEmission(StringRef assembly,uint64_t capacity,const char *executable) {
  std::string tool=VerifyTool;
  if(tool.empty()) {
    auto backend=std::filesystem::absolute(executable);
    auto local=backend.parent_path().parent_path()/"target/debug/strata";
    if(std::filesystem::exists(local))tool=local.string();
    else {auto found=sys::findProgramByName("strata");require(bool(found),"independent verifier unavailable: build cargo binary or use --verify-tool");tool=*found;}
  }
  auto profile=VerifyProfile.empty()?(capacity==1024?"rtl-scalar-core-test":"rtl-scalar-core"):VerifyProfile;
  SmallString<128> source,image,errors;int fd=-1;
  auto cleanup=scope_exit([&]{if(!source.empty())sys::fs::remove(source);if(!image.empty())sys::fs::remove(image);if(!errors.empty())sys::fs::remove(errors);});
  require(!sys::fs::createTemporaryFile("strata-verify","s",fd,source),"cannot create verification source");
  {raw_fd_ostream file(fd,true);file<<assembly;file.close();require(!file.has_error(),"verification source write failed");}
  require(!sys::fs::createTemporaryFile("strata-verify","elf",fd,image),"cannot create verification image");sys::fs::closeFile(fd);
  require(!sys::fs::createTemporaryFile("strata-verify","log",fd,errors),"cannot create verification log");sys::fs::closeFile(fd);
  std::vector<StringRef> args{tool,"asm",source,image,"--profile",profile};
  std::optional<StringRef> redirects[]={std::nullopt,StringRef(""),StringRef(errors)};
  std::string executionError;int status=sys::ExecuteAndWait(tool,args,std::nullopt,redirects,0,0,&executionError);
  auto log=MemoryBuffer::getFile(errors);std::string reason=log?(*log)->getBuffer().str():executionError;
  require(status==0,"independent executable verification failed: "+reason);
}
static int retryBackend(int argc,char **argv,StringRef flag,StringRef mode,
                        StringRef diagnostic,const std::string &reason) {
  std::vector<std::string> storage;bool found=false;
  for(int n=0;n<argc;n++) {storage.emplace_back(argv[n]);if(storage.back()==flag&&n+1<argc){storage.emplace_back(mode.str());n++;found=true;}}
  if(!found){storage.emplace_back(flag.str());storage.emplace_back(mode.str());}
  std::vector<StringRef> args;for(auto &arg:storage)args.emplace_back(arg);
  auto executable=sys::findProgramByName(argv[0]);require(bool(executable),"cannot find backend for fallback");
  int status=sys::ExecuteAndWait(*executable,args);if(status!=0)return status;
  std::string summary=reason;std::replace(summary.begin(),summary.end(),'\n',' ');std::replace(summary.begin(),summary.end(),'\r',' ');
  // Keep binary MC records intact. Diagnostics go to stderr in both formats.
  if (!MCStream) {
    auto source=MemoryBuffer::getFile(argv[3]);require(bool(source),"cannot read baseline fallback");
    std::error_code ec;raw_fd_ostream file(argv[3],ec);require(!bool(ec),"cannot publish baseline fallback");
    file<<"// "<<diagnostic<<": "<<summary<<"\n"<<(*source)->getBuffer();file.flush();require(!file.has_error(),"baseline fallback write failed");
  }
  errs()<<diagnostic<<": "<<summary<<"\n";return 0;
}
