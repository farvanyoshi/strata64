//! Standalone conformance probe, built by test_prepared.py against the library.
use strata64::{asm, interpreter::{Interpreter,Options}, sim::{Machine,Config}};
fn main(){
 let a:Vec<_>=std::env::args().collect();let code=asm::assemble(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
 let repair=a.get(2).map(|x|x.parse::<u8>().unwrap());
 let mut m=Machine::new(Config::default());let mut i=Interpreter::new(Options::default());m.ls.resize(1024,0);i.ls.resize(1024,0);
 assert!(m.run(&code).is_err());assert!(i.run(&code).is_err());assert_eq!(m.fault,i.fault);assert_eq!(m.prepared_snapshot(),i.prepared_snapshot());
 let f=m.fault.clone().unwrap();println!("TRAP {} {} {}",f.pc,f.issue_cycle,f.ready_cycle);println!("CAUSE {}",f.cause as u8);
 if let Some(register)=repair {m.service_fault(|m|{m.repair_register(register,0).unwrap();if a.len()>3 {m.repair_counter(0).unwrap();}}).unwrap();i.service_fault(|m|{m.repair_register(register,0).unwrap();if a.len()>3 {m.repair_counter(0).unwrap();}}).unwrap();m.resume(&code).unwrap();i.resume(&code).unwrap();}
 assert_eq!(m.r,i.r);assert_eq!(m.b,i.b);assert_eq!(m.ls,i.ls);assert_eq!(m.cycle,i.cycle);assert_eq!(m.fetch,i.fetch);assert_eq!(m.prepared_snapshot(),i.prepared_snapshot());
 println!("CYCLES {}",m.cycle);for (n,v) in m.r.iter().enumerate(){println!("REG {n} {v}");}for (n,v) in m.b.iter().enumerate(){println!("BREG {n} {v}");}
 for (n,v) in m.ls.chunks_exact(8).enumerate(){println!("MEM {n} {}",u64::from_le_bytes(v.try_into().unwrap()));}
 println!("FETCHES {} {} {}",m.fetch.primary,m.fetch.preparation,m.fetch.loop_hits);
 for (n,p) in m.prepared_snapshot().iter().enumerate(){println!("PREP {n} {} {} {} {}",u8::from(p.target.is_some()),p.target.unwrap_or(0),p.remaining,p.length);for(w,v)in p.words.iter().enumerate(){println!("PWORD {n} {w} {v}");}}
 println!("LC {}",m.lc);let l=m.loop_snapshot();println!("LOOP {} {} {} {}",u8::from(l.started),u8::from(l.interval.is_some()),l.interval.unwrap_or_default().0,l.interval.unwrap_or_default().1);for(n,t)in l.tags.iter().enumerate(){println!("LWORD {n} {} {} {}",u8::from(t.is_some()),t.unwrap_or_default(),l.words[n]);}
 for t in m.trace {if t.writes.is_empty(){println!("ISSUE {} {}",t.cycle,t.pc);}}
}
