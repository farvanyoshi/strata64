use super::*;
use crate::v1::{Descriptor, LaneType};

pub(super) fn supports(i: &Instruction) -> bool {
    use Opcode::*;
    matches!(
        i.opcode,
        Fadd | Fsub
            | Fmul
            | Fma
            | Vperm
            | Vfindb
            | Vcmpeqb
            | Vmatchlen
            | Vdot8I32
            | VdotbF32
            | Aesenc
            | Aesenclast
            | Aesdec
            | Aesdeclast
            | Sha256r
            | Sha256msg
            | Vcvt
            | Vadd
            | Vsub
            | Vmul
            | Vmin
            | Vmax
            | Vabs
            | Vcmp
            | Vsel
            | Vbcast
            | Vext
            | VredAdd
            | VredMax
            | Vfma
            | Vand
            | Vor
            | Vxor
            | Vshl
            | Vshr
            | Vsra
            | Vrcp
            | Vrsq
            | Vexp2
    )
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    use Opcode::*;
    let c = e.context;
    let at = e.visible(i);
    let write_vector = |out: &mut Changes, value, poison| {
        out.write(
            c,
            c.physical(Bank::Vector, i.rd),
            if poison { [0; 4] } else { value },
            poison,
            at,
        )
    };
    let write_word = |out: &mut Changes, value, poison| {
        out.scalar(c, i.rd, integer::result(poison, || value), at)
    };
    match i.opcode {
        Fadd | Fsub | Fmul | Fma => {
            let Descriptor::Typed {
                ty, acc, explicit, ..
            } = i.descriptor
            else {
                unreachable!()
            };
            let a = c.word(i.ra)?;
            let b = c.word(i.rb)?;
            let accum = if i.opcode == Fma {
                c.word(if explicit { acc } else { i.rd })?
            } else {
                Word::default()
            };
            return out.scalar(
                c,
                i.rd,
                integer::result(a.poison || b.poison || accum.poison, || {
                    float::arithmetic(i.opcode, ty, a.bits, b.bits, accum.bits)
                }),
                at,
            );
        }
        Vbcast => {
            let Descriptor::Typed { ty, .. } = i.descriptor else {
                unreachable!()
            };
            let word = c.word(i.ra)?;
            return write_vector(out, vector(ty.bits(), |_| word.bits), word.poison);
        }
        Vcvt => {
            let Descriptor::Convert {
                source,
                destination,
            } = i.descriptor
            else {
                unreachable!()
            };
            let (a, poison) = c.vector(i.ra)?;
            let n = 256 / usize::from(source.bits());
            return write_vector(
                out,
                vector(destination.bits(), |j| {
                    if j < n {
                        float::convert(source, destination, lane(&a, source.bits(), j))
                    } else {
                        0
                    }
                }),
                poison,
            );
        }
        _ => {}
    }
    let (a, ap) = c.vector(i.ra)?;
    match i.opcode {
        Vfindb => {
            let b = c.word(i.rb)?;
            let result = (0..32)
                .find(|&n| lane(&a, 8, n) == b.bits & 255)
                .unwrap_or(32);
            return write_word(out, result as u64, ap || b.poison);
        }
        Sha256r => {
            let (old, poison) = c.vector(i.rd)?;
            return write_vector(out, sha_rounds(&old, &a), ap || poison);
        }
        _ => {}
    }
    if let Descriptor::Typed {
        ty,
        aux,
        acc,
        mode,
        explicit,
    } = i.descriptor
    {
        let width = ty.bits();
        let get_a = |n| lane(&a, width, n);
        match i.opcode {
            Vext => return write_word(out, get_a(usize::from(aux)), ap),
            Vexp2 => {
                return write_vector(
                    out,
                    vector(width, |n| float::approximate(exp2::round(get_a(n)))),
                    ap,
                );
            }
            Vrcp | Vrsq => {
                return write_vector(
                    out,
                    vector(width, |n| float::reciprocal(i.opcode, get_a(n))),
                    ap,
                );
            }
            Vabs => {
                return write_vector(
                    out,
                    vector(width, |n| {
                        let v = get_a(n);
                        if ty.floating() {
                            float::abs(ty, v)
                        } else if ty.signed() {
                            (signed_lane(v, ty) as i64).unsigned_abs()
                        } else {
                            v
                        }
                    }),
                    ap,
                );
            }
            VredAdd | VredMax => {
                let mut values: Vec<_> = (0..256 / usize::from(width)).map(get_a).collect();
                while values.len() > 1 {
                    values = values
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&[a, b]| match (i.opcode, ty.floating()) {
                            (VredAdd, true) => float::arithmetic(VredAdd, ty, a, b, 0),
                            (VredAdd, false) => a.wrapping_add(b) & mask(width),
                            (_, true) => float::minmax(ty, a, b, false),
                            (_, false) => minmax(a, b, ty, false),
                        })
                        .collect();
                }
                return write_word(out, values[0], ap);
            }
            _ => {}
        }
        let (b, bp) = c.vector(i.rb)?;
        if i.opcode == Vsel {
            let select = c.word(acc)?;
            return write_vector(
                out,
                vector(width, |n| {
                    if select.bits >> n & 1 != 0 {
                        get_a(n)
                    } else {
                        lane(&b, width, n)
                    }
                }),
                ap || bp || select.poison,
            );
        }
        if i.opcode == Vcmp {
            let mut bits = 0;
            for n in 0..256 / usize::from(width) {
                let (a, b) = (get_a(n), lane(&b, width, n));
                let yes = if ty.floating() {
                    float::compare(mode, ty, a, b)
                } else {
                    let pair = if ty.signed() && mode < 6 {
                        (signed_lane(a, ty), signed_lane(b, ty))
                    } else {
                        (a, b)
                    };
                    integer::condition(mode, pair.0, pair.1, ty.signed())
                };
                bits |= u64::from(yes) << n;
            }
            return write_word(out, bits, ap || bp);
        }
        let (acc, cp) = if matches!(i.opcode, Vfma | Vdot8I32 | VdotbF32) {
            c.vector(if explicit { acc } else { i.rd })?
        } else {
            ([0; 4], false)
        };
        return write_vector(
            out,
            vector(width, |n| {
                let x = get_a(n);
                let y = lane(&b, width, n);
                match i.opcode {
                    Vadd | Vsub | Vmul | Vfma if ty.floating() => {
                        float::arithmetic(i.opcode, ty, x, y, lane(&acc, width, n))
                    }
                    Vmin | Vmax if ty.floating() => float::minmax(ty, x, y, i.opcode == Vmin),
                    VdotbF32 => float::dot(
                        [lane(&a, 16, 2 * n), lane(&a, 16, 2 * n + 1)],
                        [lane(&b, 16, 2 * n), lane(&b, 16, 2 * n + 1)],
                        lane(&acc, 32, n),
                    ),
                    Vadd => x.wrapping_add(y),
                    Vsub => x.wrapping_sub(y),
                    Vmul => x.wrapping_mul(y),
                    Vfma => x.wrapping_mul(y).wrapping_add(lane(&acc, width, n)),
                    Vmin => minmax(x, y, ty, true),
                    Vmax => minmax(x, y, ty, false),
                    Vand => x & y,
                    Vor => x | y,
                    Vxor => x ^ y,
                    Vshl => x << (y % u64::from(width)),
                    Vshr => x >> (y % u64::from(width)),
                    Vsra if ty.signed() => {
                        ((signed_lane(x, ty) as i64) >> (y % u64::from(width))) as u64
                    }
                    Vsra => x >> (y % u64::from(width)),
                    Vdot8I32 => (0..4).fold(lane(&acc, 32, n), |sum, j| {
                        let x = lane(&a, 8, 4 * n + j);
                        let x = if mode == 1 { x as i64 } else { x as i8 as i64 };
                        let y = lane(&b, 8, 4 * n + j) as i8 as i64;
                        sum.wrapping_add((x * y) as u64)
                    }),
                    _ => unreachable!(),
                }
            }),
            ap || bp || cp,
        );
    }
    let (b, bp) = c.vector(i.rb)?;
    match i.opcode {
        Vperm => write_vector(
            out,
            vector(8, |n| {
                let index = lane(&b, 8, n) as usize;
                if index < 32 { lane(&a, 8, index) } else { 0 }
            }),
            ap || bp,
        ),
        Vcmpeqb => write_word(
            out,
            (0..32).fold(0, |m, n| {
                m | (u64::from(lane(&a, 8, n) == lane(&b, 8, n)) << n)
            }),
            ap || bp,
        ),
        Vmatchlen => write_word(
            out,
            (0..32)
                .find(|&n| lane(&a, 8, n) != lane(&b, 8, n))
                .unwrap_or(32) as u64,
            ap || bp,
        ),
        Aesenc | Aesenclast | Aesdec | Aesdeclast => {
            write_vector(out, aes(i.opcode, &a, &b), ap || bp)
        }
        Sha256msg => write_vector(out, sha_msg(&a, &b), ap || bp),
        _ => unreachable!(),
    }
}

fn mask(width: u8) -> u64 {
    u64::MAX >> (64 - width)
}
fn lane(data: &[u64; 4], width: u8, n: usize) -> u64 {
    let bit = n * usize::from(width);
    (data[bit / 64] >> (bit % 64)) & mask(width)
}
fn vector(width: u8, mut value: impl FnMut(usize) -> u64) -> [u64; 4] {
    let mut words = [0; 4];
    for n in 0..256 / usize::from(width) {
        let bit = n * usize::from(width);
        words[bit / 64] |= (value(n) & mask(width)) << (bit % 64);
    }
    words
}
fn signed_lane(bits: u64, ty: LaneType) -> u64 {
    if ty.signed() {
        let shift = 64 - ty.bits();
        (((bits << shift) as i64) >> shift) as u64
    } else {
        bits
    }
}
fn minmax(a: u64, b: u64, ty: LaneType, min: bool) -> u64 {
    let less = if ty.signed() {
        (signed_lane(a, ty) as i64) < (signed_lane(b, ty) as i64)
    } else {
        a < b
    };
    if min == less { a } else { b }
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0;
    while b != 0 {
        if b & 1 != 0 {
            out ^= a;
        }
        a = (a << 1) ^ if a & 128 != 0 { 0x1b } else { 0 };
        b >>= 1;
    }
    out
}
fn gf_inverse(a: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    let mut inverse = 1;
    let mut base = a;
    for bit in 0..8 {
        if 254 & (1 << bit) != 0 {
            inverse = gf_mul(inverse, base);
        }
        base = gf_mul(base, base);
    }
    inverse
}
fn sbox(byte: u8, inverse: bool) -> u8 {
    if inverse {
        gf_inverse(byte.rotate_left(1) ^ byte.rotate_left(3) ^ byte.rotate_left(6) ^ 0x05)
    } else {
        let b = gf_inverse(byte);
        b ^ b.rotate_left(1) ^ b.rotate_left(2) ^ b.rotate_left(3) ^ b.rotate_left(4) ^ 0x63
    }
}

fn aes(op: Opcode, a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let inverse = matches!(op, Opcode::Aesdec | Opcode::Aesdeclast);
    let last = matches!(op, Opcode::Aesenclast | Opcode::Aesdeclast);
    let mut data = [0u8; 32];
    for half in 0..2 {
        let offset = half * 16;
        for column in 0..4 {
            let shifted: [u8; 4] = std::array::from_fn(|row| {
                let source = if inverse {
                    (column + 4 - row) % 4
                } else {
                    (column + row) % 4
                };
                sbox(lane(a, 8, offset + source * 4 + row) as u8, inverse)
            });
            for row in 0..4 {
                let matrix = if inverse {
                    [14, 11, 13, 9]
                } else {
                    [2, 3, 1, 1]
                };
                let result = if last {
                    shifted[row]
                } else {
                    (0..4).fold(0, |r, n| r ^ gf_mul(shifted[(row + n) % 4], matrix[n]))
                };
                let n = offset + column * 4 + row;
                data[n] = result ^ lane(b, 8, n) as u8;
            }
        }
    }
    vector(8, |n| u64::from(data[n]))
}

fn sha_rounds(old: &[u64; 4], kw: &[u64; 4]) -> [u64; 4] {
    let mut s: [u32; 8] = std::array::from_fn(|n| lane(old, 32, n) as u32);
    for round in 0..2 {
        let [a, b, c, d, e, f, g, h] = s;
        let sigma0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let sigma1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t1 = h
            .wrapping_add(sigma1)
            .wrapping_add(ch)
            .wrapping_add(lane(kw, 32, round) as u32);
        s = [
            t1.wrapping_add(sigma0).wrapping_add(maj),
            a,
            b,
            c,
            d.wrapping_add(t1),
            e,
            f,
            g,
        ];
    }
    vector(32, |n| u64::from(s[n]))
}
fn sha_msg(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut w = [0u32; 24];
    for n in 0..8 {
        w[n] = lane(a, 32, n) as u32;
        w[n + 8] = lane(b, 32, n) as u32;
    }
    for n in 16..24 {
        let x = w[n - 15];
        let y = w[n - 2];
        w[n] = (y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10))
            .wrapping_add(w[n - 7])
            .wrapping_add(x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3))
            .wrapping_add(w[n - 16]);
    }
    vector(32, |n| u64::from(w[n + 16]))
}
