use strata64::v1::effects::{Binding, Register, ResourceEffect, TagBank, Visibility};
use strata64::v1::{
    Access, Bank, Descriptor, Format, Instruction, Kind, LaneType, Opcode, catalog, decode,
};
fn base(op: Opcode) -> Instruction {
    let s = op.spec();
    let mut rd = 1;
    let mut ra = 2;
    let mut rb = 3;
    for (mask, v) in [(0x3f000, &mut rd), (0xfc0, &mut ra), (63, &mut rb)] {
        if s.reserved & mask != 0 {
            *v = 0;
        }
    }
    let count = (0..=2).find(|n| s.extensions & (1 << n) != 0).unwrap();
    let mut ext = vec![0; count];
    match s.format {
        Format::Cmp | Format::Tbit => rd = 2,
        Format::Mem | Format::Vmem => rb = 0,
        Format::Plogic => {
            if op == Opcode::Pnot {
                rb = 0;
            }
        }
        Format::Scdma => {
            if op == Opcode::ScFlush {
                ra = 0;
            }
        }
        Format::Bitfield => {
            if op == Opcode::Dep {
                ra = 0;
            } else {
                rb = 0;
            }
        }
        Format::Cancel => ra = 0,
        Format::Typed => {
            let ty = (0..10).find(|n| s.types & (1 << n) != 0).unwrap();
            ext[0] = ty;
            if matches!(
                s.kind,
                Kind::Broadcast | Kind::Extract | Kind::Reduction | Kind::VectorUnary
            ) {
                rb = 0;
            }
        }
        _ => {}
    }
    Instruction::new(op, 0, rd, ra, rb, ext).unwrap_or_else(|e| panic!("{}: {e}", s.name))
}
#[test]
fn every_opcode_and_legal_type_mode_roundtrips() {
    let mut variants = 0;
    for s in catalog::OPS {
        let i = base(s.opcode);
        let words = i.encode(true).unwrap();
        let bs = decode(&words).unwrap();
        assert_eq!(bs.len(), 1);
        assert_eq!(bs[0].end, words.len());
        assert_eq!(bs[0].instructions[0], i);
        let text = strata64::v1::assembly::disassemble(&words, Default::default()).unwrap();
        assert_eq!(
            strata64::v1::assembly::assemble(&text, Default::default()).unwrap(),
            words
        );
        variants += 1;
        for ty in 0..10 {
            for mode in 0..16 {
                if s.modes[ty] & (1 << mode) == 0 {
                    continue;
                }
                let mut x = i.clone();
                x.extensions = vec![(ty as u32) | ((mode as u32) << 16)];
                let x =
                    Instruction::new(x.opcode, x.guard, x.rd, x.ra, x.rb, x.extensions).unwrap();
                let result = decode(&x.encode(true).unwrap()).unwrap();
                assert_eq!(result[0].instructions[0], x);
                variants += 1;
            }
        }
    }
    assert_eq!(catalog::OPS.len(), 163);
    for source in 0..10 {
        for destination in 0..10 {
            let i = Instruction::new(Opcode::Vcvt, 0, 1, 2, 0, vec![source | (destination << 4)])
                .unwrap();
            assert_eq!(
                decode(&i.encode(true).unwrap()).unwrap()[0].instructions[0],
                i
            );
            variants += 1;
        }
    }
    assert_eq!(variants, 535);
}
#[test]
fn published_words_and_legacy_namespace_are_distinct() {
    let a = decode(&[0x900050c4]).unwrap();
    assert_eq!(a[0].instructions[0].opcode, Opcode::Add);
    let a = decode(&[0xa3408042]).unwrap();
    assert_eq!(
        a[0].instructions[0].descriptor,
        Descriptor::Typed {
            ty: LaneType::F32,
            aux: 0,
            acc: 0,
            mode: 0,
            explicit: false
        }
    );
    assert_eq!(a[0].instructions[0].encode(false).unwrap(), [0x23408042]);
    let new = Instruction::new(Opcode::Vfma, 0, 1, 2, 3, vec![0x100001 | (4 << 10)])
        .unwrap()
        .encode(true)
        .unwrap();
    assert!(strata64::isa::decode(&new).is_err());
    assert!(strata64::verify::verify(&[0xa3408042]).is_err());
}
#[test]
fn descriptor_limits_and_unused_fields_are_strict() {
    for s in catalog::OPS {
        let i = base(s.opcode);
        assert!(Instruction::new(i.opcode, 16, i.rd, i.ra, i.rb, i.extensions.clone()).is_err());
        for (mask, rd, ra, rb) in [
            (0x3f000, 1, i.ra, i.rb),
            (0xfc0, i.rd, 1, i.rb),
            (63, i.rd, i.ra, 1),
        ] {
            if s.reserved & mask != 0 {
                assert!(
                    Instruction::new(i.opcode, 0, rd, ra, rb, i.extensions.clone()).is_err(),
                    "{}",
                    s.name
                );
            }
        }
        if s.unguarded {
            assert!(Instruction::new(i.opcode, 1, i.rd, i.ra, i.rb, i.extensions.clone()).is_err());
        }
        for n in 0..4 {
            if n > 2 || s.extensions & (1 << n) == 0 {
                assert!(
                    Instruction::new(i.opcode, 0, i.rd, i.ra, i.rb, vec![0; n]).is_err(),
                    "{} L{n}",
                    s.name
                );
            }
        }
    }
    for d in [10, 15, 0x200001, 0x10, 0x400, 0x10000] {
        assert!(Instruction::new(Opcode::Vadd, 0, 1, 2, 3, vec![d]).is_err());
    }
    assert!(Instruction::new(Opcode::Vcmp, 0, 1, 2, 3, vec![1 | (6 << 16)]).is_err());
    assert!(Instruction::new(Opcode::Vext, 0, 1, 2, 0, vec![1 | (8 << 4)]).is_err());
    assert!(Instruction::new(Opcode::Vfma, 0, 1, 2, 3, vec![1 | (32 << 10) | (1 << 20)]).is_err());
    assert!(Instruction::new(Opcode::Vfma, 0, 1, 2, 3, vec![1 | (4 << 10)]).is_err());
    assert!(Instruction::new(Opcode::Extr, 0, 1, 2, 0, vec![63 | (1 << 6)]).is_err());
    assert!(Instruction::new(Opcode::Pnot, 0, 0, 2, 0, vec![]).is_err());
    assert!(Instruction::new(Opcode::TagCancel, 0, 8, 1, 0, vec![]).is_err());
    assert!(Instruction::new(Opcode::ScLdd, 0, 1, 2, 0, vec![]).is_err());
}
#[test]
fn immediate_extension_signed_boundaries_and_forms() {
    for (count, bits) in [(0, 6), (1, 34), (2, 62)] {
        for val in [-(1i64 << (bits - 1)), -1, 0, 1, (1i64 << (bits - 1)) - 1] {
            let ext = (0..count)
                .map(|n| ((val as u64 >> (6 + 28 * n)) & 0xfffffff) as u32)
                .collect();
            let i = Instruction::new(Opcode::Movi, 0, 1, 0, (val as u64 & 63) as u8, ext).unwrap();
            assert_eq!(i.immediate(), Some(val));
            assert_eq!(
                decode(&i.encode(true).unwrap()).unwrap()[0].instructions[0].immediate(),
                Some(val)
            );
        }
    }
    assert_eq!(
        Instruction::new(Opcode::NopN, 0, 0, 0, 0, vec![])
            .unwrap()
            .immediate(),
        Some(0)
    );
    assert!(Instruction::new(Opcode::NopN, 0, 0, 0, 63, vec![]).is_err());
    for val in [-(1i64 << 39), -2049, -1, 0, 2048, (1i64 << 39) - 1] {
        let bits = val as u64;
        let i = Instruction::new(
            Opcode::Bprep,
            0,
            1,
            ((bits >> 6) & 63) as u8,
            (bits & 63) as u8,
            vec![((bits >> 12) & 0xfffffff) as u32],
        )
        .unwrap();
        assert_eq!(i.immediate(), Some(val));
    }
}
#[test]
fn compact_and_extended_memory_and_split_writebacks() {
    let load = Instruction::new(Opcode::Vld, 8, 16, 2, 1, vec![]).unwrap();
    assert_eq!(
        load.descriptor,
        Descriptor::Memory(strata64::v1::MemoryAddress {
            offset: 0,
            post: Some(32)
        })
    );
    let writes: Vec<_> = load
        .accesses()
        .into_iter()
        .filter_map(|a| {
            if let Access::Write(d) = a {
                Some(d)
            } else {
                None
            }
        })
        .collect();
    assert!(
        writes
            .iter()
            .any(|d| d.register == Register::new(Bank::Vector, 16)
                && d.visibility == Visibility::Fixed(3))
    );
    assert!(
        writes
            .iter()
            .any(|d| d.register == Register::new(Bank::Scalar, 2)
                && d.visibility == Visibility::Fixed(1))
    );
    assert!(
        load.accesses()
            .contains(&Access::Read(Register::new(Bank::Rrb, 0)))
    );
    assert!(Instruction::new(Opcode::LdLsd, 0, 2, 2, 1, vec![]).is_err());
    assert!(Instruction::new(Opcode::LdS, 0, 1, 2, 1, vec![]).is_err());
    assert!(Instruction::new(Opcode::Vld, 0, 32, 2, 0, vec![]).is_err());
    assert!(Instruction::new(Opcode::Vld, 0, 1, 2, 1, vec![0]).is_err());
    assert!(Instruction::new(Opcode::Vld, 0, 1, 2, 0, vec![1]).is_err());
    assert!(Instruction::new(Opcode::Vld, 0, 1, 2, 0, vec![1 << 16, 0]).is_err());
    assert_eq!(
        Instruction::new(Opcode::Vld, 0, 1, 2, 0, vec![0, 0xfffffff])
            .unwrap()
            .descriptor,
        Descriptor::Memory(strata64::v1::MemoryAddress {
            offset: -1,
            post: None
        })
    );
}
#[test]
fn implicit_reads_writes_tags_and_rotation_binding() {
    let fma = Instruction::new(
        Opcode::Vfma,
        0,
        24,
        19,
        23,
        vec![1 | (28 << 10) | (1 << 20)],
    )
    .unwrap();
    for r in [19, 23, 28] {
        assert!(
            fma.accesses()
                .contains(&Access::Read(Register::new(Bank::Vector, r)))
        );
    }
    assert!(
        !fma.accesses()
            .contains(&Access::Read(Register::new(Bank::Vector, 24)))
    );
    let loopset = base(Opcode::LoopSet);
    let writes: Vec<_> = loopset
        .accesses()
        .into_iter()
        .filter_map(|a| {
            if let Access::Write(d) = a {
                Some(d)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        writes
            .iter()
            .filter(|d| d.binding == Binding::Physical)
            .count(),
        8
    );
    assert!(
        base(Opcode::BrCtop)
            .accesses()
            .contains(&Access::Read(Register::new(Bank::Ec, 0)))
    );
    assert!(
        base(Opcode::BrRet)
            .accesses()
            .contains(&Access::Read(Register::new(Bank::Branch, 0)))
    );
    let dma =
        Instruction::new(Opcode::DmaGet2d, 0, 1, 2, 3, vec![7 | (4 << 3) | (5 << 9)]).unwrap();
    assert!(
        dma.resources()
            .contains(&ResourceEffect::Allocate(TagBank::Dma, 7))
    );
    for n in [1, 2, 3, 4, 5] {
        assert!(
            dma.accesses()
                .contains(&Access::Read(Register::new(Bank::Scalar, n)))
        );
    }
    for rrb in 0..64 {
        let physical = Register::new(Bank::Vector, 24).physical(rrb);
        assert_eq!(physical.index, 16 + (8 + rrb) % 16);
        assert_eq!(Register::new(Bank::Scalar, 0).physical(rrb).index, 0);
    }
}
#[test]
fn bundle_limits_extensions_and_unknown_encodings() {
    let mut words = Vec::new();
    for op in [
        Opcode::LdLsd,
        Opcode::LdLsd,
        Opcode::Add,
        Opcode::Add,
        Opcode::Vfma,
        Opcode::Vfma,
        Opcode::Hmix,
        Opcode::Br,
    ] {
        let mut i = base(op);
        if op == Opcode::LdLsd {
            i.extensions = vec![0, 0];
            i = Instruction::new(i.opcode, 0, i.rd, i.ra, 0, i.extensions).unwrap();
        }
        words.extend(i.encode(op == Opcode::Br).unwrap());
    }
    assert_eq!(words.len(), 12);
    assert_eq!(decode(&words).unwrap()[0].instructions.len(), 8);
    assert!(decode(&[0xd0000000]).is_err());
    assert!(decode(&[0xe0000000]).is_err());
    assert!(decode(&[0xffffffff]).is_err());
    assert!(decode(&[0x10000000]).is_err());
    assert!(decode(&[0x90000000, 0xd0000000]).is_err());
    let mut bad = base(Opcode::Movi).encode(false).unwrap();
    bad.extend([0x50000000, 0x50000000, 0xd0000000]);
    assert!(decode(&bad).is_err());
    let mut bad = base(Opcode::Add).encode(false).unwrap();
    bad.extend(base(Opcode::LdLsd).encode(true).unwrap());
    assert!(decode(&bad).is_err());
}
#[test]
fn arbitrary_words_never_panic() {
    let mut x = 0xa93b_42e1_d5f6_c781u64;
    for n in 0..20000 {
        let mut words = Vec::new();
        for _ in 0..(n % 16) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            words.push(x as u32);
        }
        let _ = decode(&words);
    }
}

#[test]
fn preparation_lookups_are_explicit_preissue_effects() {
    use ResourceEffect::*;
    let call = base(Opcode::BrCall).resources();
    assert!(call.contains(&ReadPreparation(None)));
    assert!(call.contains(&InvalidatePreparation(0)));
    assert!(
        base(Opcode::BrRet)
            .resources()
            .contains(&ReadPreparation(None))
    );
    assert!(
        Instruction::new(Opcode::BrReg, 0, 7, 0, 0, vec![])
            .unwrap()
            .resources()
            .contains(&ReadPreparation(Some(7)))
    );
    assert!(
        !base(Opcode::Br)
            .resources()
            .iter()
            .any(|e| matches!(e, ReadPreparation(_)))
    );
    assert!(
        !base(Opcode::Bget)
            .resources()
            .iter()
            .any(|e| matches!(e, ReadPreparation(_)))
    );
}
