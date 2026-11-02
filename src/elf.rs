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
    let bundles = isa::decode(words).unwrap_or_default();
    let native = bundles
        .iter()
        .any(|b| b.insts.iter().any(|i| i.op.feature == "native"));
    let extended = bundles.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i.op.feature, "prepared" | "counted"))
    });
    let control = crate::program::ControlFlowMetadata::derive(&bundles).unwrap_or_default();
    let code_offset = if extended {
        (192 + 4
            * (control.call_targets.len()
                + control.continuations.len()
                + control.preparation_targets.len()
                + control.indirect_targets.len()))
        .next_multiple_of(4096)
    } else if native {
        (176 + 4 * (control.call_targets.len() + control.continuations.len()))
            .next_multiple_of(4096)
    } else {
        4096
    };
    let mut b = vec![0u8; code_offset + size];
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
    put64(&mut b, 72, code_offset as u64);
    put64(&mut b, 80, 0);
    put64(&mut b, 88, 0);
    put64(&mut b, 96, size as u64);
    put64(&mut b, 104, size as u64);
    put64(&mut b, 112, 0x1000);
    b[120..128].copy_from_slice(b"STRATA01");
    if native {
        b[120..128].copy_from_slice(b"STRATA02");
        put64(&mut b, 152, 1);
        put64(&mut b, 160, control.call_targets.len() as u64);
        put64(&mut b, 168, control.continuations.len() as u64);
        for (n, pc) in control
            .call_targets
            .iter()
            .chain(control.continuations.iter())
            .enumerate()
        {
            put32(&mut b, 176 + 4 * n, *pc as u32);
        }
    }
    if extended {
        b[120..128].copy_from_slice(b"STRATA03");
        put64(&mut b, 152, 2);
        put64(&mut b, 160, control.call_targets.len() as u64);
        put64(&mut b, 168, control.continuations.len() as u64);
        put64(&mut b, 176, control.preparation_targets.len() as u64);
        put64(&mut b, 184, control.indirect_targets.len() as u64);
        // Clear the old native layout before writing canonical extended tables.
        b[192..code_offset].fill(0);
        for (n, pc) in control
            .call_targets
            .iter()
            .chain(control.continuations.iter())
            .chain(control.preparation_targets.iter())
            .chain(control.indirect_targets.iter())
            .enumerate()
        {
            put32(&mut b, 192 + 4 * n, *pc as u32);
        }
    }
    put64(&mut b, 128, isa::fingerprint());
    put64(&mut b, 136, profile.id());
    if profile != Profile::Reference {
        put64(&mut b, 144, profile.fingerprint());
    }
    for (n, w) in words.iter().enumerate() {
        put32(&mut b, code_offset + n * 4, *w)
    }
    b
}
pub fn unpack(b: &[u8]) -> Result<Vec<u32>> {
    Ok(inspect(b)?.0)
}
pub fn load(b: &[u8]) -> Result<crate::program::VerifiedProgram> {
    let (words, profile) = inspect(b)?;
    crate::program::VerifiedProgram::new(&words, profile)
}
pub fn inspect(b: &[u8]) -> Result<(Vec<u32>, Profile)> {
    if b.len() < 4096
        || b.len() > 1048576
        || b.get(..7) != Some(b"\x7fELF\x02\x01\x01")
        || b.get(16..20) != Some(&[2, 0, 0x64, 0xff])
        || !matches!(
            b.get(120..128),
            Some(b"STRATA01" | b"STRATA02" | b"STRATA03")
        )
    {
        return Err("not a STRATA experimental ELF64 executable".into());
    }
    if get64(b, 128)? != isa::fingerprint() {
        return Err("ISA/machine profile mismatch: rebuild or reschedule executable".into());
    }
    let profile = Profile::from_id(get64(b, 136)?)?;
    let expected_hash = if profile == Profile::Reference {
        0
    } else {
        profile.fingerprint()
    };
    if get64(b, 144)? != expected_hash {
        return Err("target profile mismatch: rebuild executable".into());
    }
    let code = usize::try_from(get64(b, 72)?).map_err(|_| "ELF offset overflow")?;
    let size = usize::try_from(get64(b, 96)?).map_err(|_| "ELF size overflow")?;
    if code < 4096
        || !code.is_multiple_of(4096)
        || code > b.len()
        || size == 0
        || !size.is_multiple_of(4)
        || size > 131072
        || size != b.len() - code
    {
        return Err("invalid code segment offset/length".into());
    }
    let words = b[code..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect::<Vec<_>>();
    profile.verify(&words)?;
    if pack_for(&words, profile) != b {
        return Err("noncanonical ELF layout or missing/invalid control metadata".into());
    }
    Ok((words, profile))
}
