#![no_std]

macro_rules! map {
    ($name:ident, $op:tt, $destination:expr) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name() -> u64 {
            let n = unsafe { (0x4000 as *const u64).read_volatile() } & 31;
            let a = 0x4100 as *const f32;
            let b = 0x4200 as *const f32;
            let out = $destination as *mut f32;
            let mut i = 0;
            while i < n {
                unsafe {
                    out.add(i as usize).write(a.add(i as usize).read() $op b.add(i as usize).read());
                }
                i += 1;
            }
            n
        }
    };
}
map!(map_add, +, 0x4400);
map!(map_sub, -, 0x4400);
map!(map_mul, *, 0x4400);
map!(misaligned, *, 0x4404);
map!(overlap, *, 0x4120);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn dot() -> u64 {
    let n = unsafe { (0x4000 as *const u64).read_volatile() } & 31;
    let a = 0x4100 as *const f32;
    let b = 0x4200 as *const f32;
    let mut sum = 0.0f32;
    let mut i = 0;
    while i < n {
        sum += unsafe { a.add(i as usize).read() * b.add(i as usize).read() };
        i += 1;
    }
    u64::from(sum.to_bits())
}
