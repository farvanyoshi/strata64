{ ldg.async t0 = [r0] }
{ movi r1 = 7 }
{ ldg.wait r8 = t0 }
{ add r8 = r8, r1 }
{ halt }
