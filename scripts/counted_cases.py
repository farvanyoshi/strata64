"""Counted-loop fixtures shared by the three-engine conformance harness."""
def cases():
    out=[]
    for n in [0,1,2,31]:
        out.append(('bottom-'+str(n),f'{{ movi r1 = {n} }}\n{{ lc.set LC = r1 }}\nbody: {{ addi r8 = r8, 1 }}\n{{ br.cloop body }}\n{{ lc.get r9 = LC }}\n{{ halt }}'))
    out.append(('self-edge','{ movi r1 = 5 }\n{ lc.set LC = r1 }\nself: { br.cloop self }\n{ halt }'))
    out.append(('maximum-counter','{ br init }\ndone: { lc.get r8 = LC }\n{ halt }\ninit: { movi r1 = -1 }\n{ lc.set LC = r1 }\n{ br.cloop done }\n{ halt }'))
    out.append(('nested','{ movi r1 = 2 }\n{ lc.set LC = r1 }\nouter: { lc.get r5 = LC }\n{ lc.set LC = r1 }\ninner: { addi r8 = r8, 1 }\n{ br.cloop inner }\n{ lc.set LC = r5 }\n{ br.cloop outer }\n{ halt }'))
    out.append(('call-preserved','{ movi r1 = 3 }\n{ lc.set LC = r1 }\nbody: { lc.get r5 = LC }\n{ br.call b0 = leaf }\n{ lc.set LC = r5 }\n{ br.cloop body }\n{ halt }\nleaf: { lc.set LC = r0 }\n{ addi r8 = r8, 1 }\n{ br.ret b0 }'))
    out.append(('prepared-in-loop','{ bprep b1 = leaf }\n{ movi r1 = 6 }\n{ lc.set LC = r1 }\nbody: { lc.get r5 = LC }\n{ br.call b0 = leaf }\n{ lc.set LC = r5 }\n{ br.cloop body }\n{ halt }\nleaf: { addi r8 = r8, 1 }\n{ br.ret b0 }'))
    # More than 128 words must execute correctly, with deterministic partial hits.
    for size in [2,120,127,128,129,144,240]:
        out.append(('size-'+str(size),'{ movi r1 = 2 }\n{ lc.set LC = r1 }\nbody: { addi r8 = r8, 1 }\n'+'{ addi r2 = r2, 1 }\n'*(size-2)+'{ br.cloop body }\n{ halt }'))
    for offset in range(16):
        out.append(('cross-bank-'+str(offset),'{ movi r1 = 3 }\n{ lc.set LC = r1 }\n'+'{ nop.n 1 }\n'*offset+'body: { movi r2 = 8589934592 ; movi r3 = -8589934592 }\n{ addi r8 = r8, 1 }\n{ br.cloop body }\n{ halt }'))
    return out
