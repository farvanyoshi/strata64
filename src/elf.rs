//! Minimal ELF64 executable container. Private machine ID and loadable metadata;
//! deliberately not a general-purpose or relocatable ELF linker.
use crate::{Result, isa, profile::Profile};
fn put16(b: &mut [u8], n: usize, v: u16) {
    b[n..n + 2].copy_from_slice(&v.to_le_bytes())
}
fn put32(b: &mut [u8], n: usize, v: u32) {
    b[n..n + 4].copy_from_slice(&v.to_le_bytes())
}
fn put64(b: &mut [u8], n: usize, v: u64) {
    b[n..n + 8].copy_from_slice(&v.to_le_bytes())
}
fn get64(b: &[u8], n: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(
        b.get(n..n + 8).ok_or("truncated ELF")?.try_into().unwrap(),
    ))
}
pub fn pack(words: &[u32]) -> Vec<u8> {
    pack_for(words, Profile::Reference)
}
pub fn pack_for(words: &[u32], profile: Profile) -> Vec<u8> {
    let size = words.len() * 4;
    let mut b = vec![0u8; 0x1000 + size];
    b[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    put16(&mut b, 16, 2);
    put16(&mut b, 18, 0xff64);
    put32(&mut b, 20, 1);
    put64(&mut b, 24, 0);
    put64(&mut b, 32, 64);
    put16(&mut b, 52, 64);
    put16(&mut b, 54, 56);
    put16(&mut b, 56, 1);
    put32(&mut b, 64, 1);
    put32(&mut b, 68, 5);
    put64(&mut b, 72, 0x1000);
    put64(&mut b, 80, 0);
    put64(&mut b, 88, 0);
    put64(&mut b, 96, size as u64);
    put64(&mut b, 104, size as u64);
    put64(&mut b, 112, 0x1000);
    b[120..128].copy_from_slice(b"STRATA01");
    put64(&mut b, 128, isa::fingerprint());
    put64(&mut b, 136, profile.id());
    if profile != Profile::Reference {
        put64(&mut b, 144, profile.fingerprint());
    }
    for (n, w) in words.iter().enumerate() {
        put32(&mut b, 0x1000 + n * 4, *w)
    }
    b
}
pub fn unpack(b: &[u8]) -> Result<Vec<u32>> {
    Ok(inspect(b)?.0)
}
pub fn inspect(b: &[u8]) -> Result<(Vec<u32>, Profile)> {
    if b.len() < 0x1000
        || b.get(..7) != Some(b"\x7fELF\x02\x01\x01")
        || b.get(16..20) != Some(&[2, 0, 0x64, 0xff])
        || b.get(120..128) != Some(b"STRATA01")
    {
        return Err("not a STRATA experimental ELF64 executable".into());
    }
    if get64(b, 128)? != isa::fingerprint() {
        return Err("ISA/machine profile mismatch: reschedule executable".into());
    }
    let expected = pack(&[]);
    if b[..96] != expected[..96]
        || b[112..128] != expected[112..128]
        || get64(b, 96)? != get64(b, 104)?
    {
        return Err("unsupported or malformed ELF layout".into());
    }
    let size = usize::try_from(get64(b, 96)?).map_err(|_| "ELF size overflow")?;
    if size == 0 || size % 4 != 0 || size > 131072 || size != b.len() - 0x1000 {
        return Err("invalid code segment length".into());
    }
    let profile = Profile::from_id(get64(b, 136)?)?;
    let expected_fingerprint = if profile == Profile::Reference {
        0
    } else {
        profile.fingerprint()
    };
    if get64(b, 144)? != expected_fingerprint {
        return Err("target profile mismatch: recompile or reschedule executable".into());
    }
    if b[152..0x1000].iter().any(|x| *x != 0) {
        return Err("unknown nonzero ELF metadata".into());
    }
    let words = b[0x1000..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|x| u32::from_le_bytes(*x))
        .collect::<Vec<_>>();
    profile.verify(&words)?;
    Ok((words, profile))
}
