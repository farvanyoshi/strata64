{ movi r1 = -8 }
{ ld.s r2 = [r1] }
{ nop.n 2 }
{ chk.s r2, recover }
{ mov r8 = r2 }
{ br done }
recover:
{ movi r8 = 99 }
done:
{ halt }
