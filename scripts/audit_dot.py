#!/usr/bin/env python3
"""Independent mathematical audit of PDF §14, not encoded vector ISA execution.
Each vector lane is the exact integer 1; no floating-point implementation is tested.
"""
def dot(trips):
    assert trips > 0
    registers=[991]*32
    pending=[]
    cycle=0
    rrb=0
    stages=[True]+[False]*7
    def phys(n): return n if n<16 else 16+(n-16+rrb)%16
    def settle():
        nonlocal pending
        due=[x for x in pending if x[0]<=cycle]
        pending=[x for x in pending if x[0]>cycle]
        for _,reg,value in due:registers[reg]=value
    def advance(n):
        nonlocal cycle
        for _ in range(n):cycle+=1;settle()
    def write(reg,value,latency):pending.append((cycle+latency,phys(reg),value))
    write(22,0,1);write(23,0,1);advance(1)
    write(24,0,1);write(25,0,1);advance(2)
    lc,ec=trips-1,4
    loads=fmas=0
    while True:
        if stages[0]:write(16,1,3);write(20,1,3);loads+=1
        if stages[3]:
            write(24,registers[phys(19)]*registers[phys(23)]+registers[phys(28)],4);fmas+=1
        if lc>0:lc-=1;rotate=True;new=True
        elif ec>1:ec-=1;rotate=True;new=False
        else:rotate=False;new=False
        if rotate:rrb=(rrb-1)%64;stages=[new]+stages[:-1]
        advance(1)
        if not rotate:break
    advance(3)
    write(24,registers[phys(24)]+registers[phys(25)],4)
    write(26,registers[phys(26)]+registers[phys(27)],4);advance(4)
    write(24,registers[phys(24)]+registers[phys(26)],4);advance(4)
    result=registers[phys(24)]*8;advance(4)
    advance(1) # prepared return
    assert loads==fmas==trips,(trips,loads,fmas)
    assert result==trips*8,(trips,result)
    assert cycle==trips+22,(trips,cycle)
    return cycle
for n in [1,2,3,4,5,8,16,512,1024]:dot(n)
assert dot(512)==534
print('PASS: PDF dot-product rotation/seeds and N+22 cycles for nine positive trip counts; zero trips require a guard')
