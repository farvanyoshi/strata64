// Parallel reads, scalar local memory, and three-cycle loads.
{ movi r1 = 64 ; movi r2 = 42 }
{ st.lsd [r1] = r2 }
{ ld.lsd r8 = [r1] }
{ nop.n 2 }
{ halt }
