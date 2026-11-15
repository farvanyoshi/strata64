use super::*;

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut IssuePacket) -> IssueResult<()> {
    use Opcode::*;
    let (a, a_poison) = memory::read_vector(e, i.ra)?;
    let (b, b_poison) = memory::read_vector(e, if i.opcode == Sha256r { i.rd } else { i.rb })?;
    let poison = a_poison || b_poison;
    let result = if poison {
        [0; 4]
    } else {
        match i.opcode {
            Aesenc | Aesenclast | Aesdec | Aesdeclast => aes(a, b, i.opcode),
            Sha256r => sha_steps(b, a),
            Sha256msg => sha_expand(a, b),
            _ => unreachable!("crypto opcode"),
        }
    };
    out.write(
        e,
        e.context.mapped(Bank::Vector, i.rd),
        result,
        poison,
        i.latency().unwrap(),
    )
}

const fn gf(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0;
    while b != 0 {
        out ^= a & 0u8.wrapping_sub(b & 1);
        a = (a << 1) ^ (0x1b & 0u8.wrapping_sub(a >> 7));
        b >>= 1;
    }
    out
}

const fn sboxes() -> [[u8; 256]; 2] {
    let mut boxes = [[0; 256]; 2];
    let mut x = 0;
    while x < 256 {
        let mut factor = x as u8;
        let mut power = 254;
        let mut inverse = 1;
        while power != 0 {
            if power & 1 == 1 {
                inverse = gf(inverse, factor);
            }
            power >>= 1;
            factor = gf(factor, factor);
        }
        let s = 0x63
            ^ inverse
            ^ inverse.rotate_left(1)
            ^ inverse.rotate_left(2)
            ^ inverse.rotate_left(3)
            ^ inverse.rotate_left(4);
        boxes[0][x] = s;
        boxes[1][s as usize] = x as u8;
        x += 1;
    }
    boxes
}

const SBOX: [[u8; 256]; 2] = sboxes();

fn aes(a: [u64; 4], b: [u64; 4], op: Opcode) -> [u64; 4] {
    let inverse = matches!(op, Opcode::Aesdec | Opcode::Aesdeclast);
    let last = matches!(op, Opcode::Aesdeclast | Opcode::Aesenclast);
    let bytes = |v: &[u64; 4], i: usize| (v[i / 8] >> (8 * (i % 8))) as u8;
    let coeffs: [u8; 4] = if inverse {
        [14, 11, 13, 9]
    } else {
        [2, 3, 1, 1]
    };
    let mut result = [0u64; 4];
    for block in [0, 16] {
        for col in 0..4 {
            let column: [u8; 4] = std::array::from_fn(|row| {
                let input_col = (col + if inverse { 4 - row } else { row }) % 4;
                let input = bytes(&a, block + input_col * 4 + row);
                SBOX[usize::from(inverse)][usize::from(input)]
            });
            for row in 0..4 {
                let index = block + 4 * col + row;
                let mixed = if last {
                    column[row]
                } else {
                    (0..4).fold(0, |acc, n| acc ^ gf(coeffs[n], column[(row + n) % 4]))
                };
                result[index / 8] |= u64::from(mixed ^ bytes(&b, index)) << (8 * (index % 8));
            }
        }
    }
    result
}

fn word32(words: [u64; 4], index: usize) -> u32 {
    (words[index / 2] >> (32 * (index % 2))) as u32
}

fn pack32(words: [u32; 8]) -> [u64; 4] {
    std::array::from_fn(|i| u64::from(words[2 * i]) | u64::from(words[2 * i + 1]) << 32)
}

fn sha_steps(previous: [u64; 4], kw: [u64; 4]) -> [u64; 4] {
    let mut state: [u32; 8] = std::array::from_fn(|i| word32(previous, i));
    for round in 0..2 {
        let [a, b, c, d, e, f, g, h] = state;
        let upper = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = g ^ (e & (f ^ g));
        let first = [h, upper, choose, word32(kw, round)]
            .into_iter()
            .fold(0u32, u32::wrapping_add);
        let lower = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) | ((a | b) & c);
        state.rotate_right(1);
        state[0] = first.wrapping_add(lower).wrapping_add(majority);
        state[4] = first.wrapping_add(d);
    }
    pack32(state)
}

fn sha_expand(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    let mut words = [0u32; 24];
    for n in 0..8 {
        words[n] = word32(a, n);
        words[n + 8] = word32(b, n);
    }
    for n in 16..24 {
        let x = words[n - 2];
        let y = words[n - 15];
        let s0 = y.rotate_right(7) ^ y.rotate_right(18) ^ (y >> 3);
        let s1 = x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10);
        words[n] = words[n - 16]
            .wrapping_add(s0)
            .wrapping_add(words[n - 7])
            .wrapping_add(s1);
    }
    pack32(words[16..].try_into().unwrap())
}
