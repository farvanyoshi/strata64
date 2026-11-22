#![no_std]
#[repr(C, align(32))]
pub struct Block([f32; 8]);

#[repr(C)]
struct Input {
    head: Block,
    tail: [f32; 3],
}

#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn products8(out: &mut Block, a: &Block, b: &Block) {
    for i in 0..8 {
        out.0[i] = a.0[i] * b.0[i];
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn entry() -> u64 {
    let n = unsafe { (0x4000 as *const u64).read_volatile() } as usize & 11;
    let a = 0x4100 as *const Input;
    let b = 0x4200 as *const Input;
    let products = 0x4300 as *mut Block;
    let mut sum = 0.0f32;
    if n >= 8 {
        unsafe { products8(&mut *products, &(*a).head, &(*b).head) };
        for i in 0..8 {
            sum += unsafe { (products.cast::<f32>()).add(i).read() };
        }
    }
    let tail = n & 3;
    if n >= 8 {
        for i in 0..3 {
            if i < tail {
                sum += unsafe { (*a).tail[i] * (*b).tail[i] };
            }
        }
    } else {
        for i in 0..3 {
            if i < tail {
                sum += unsafe { (*a).head.0[i] * (*b).head.0[i] };
            }
        }
    }
    u64::from(sum.to_bits())
}
