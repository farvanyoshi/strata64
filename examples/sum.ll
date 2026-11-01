; Portable input to the experimental bridge; explicit CFG and PHI dependencies.
define i64 @sum(i64 %n) {
entry:
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %next, %body ]
  %acc = phi i64 [ 0, %entry ], [ %sum, %body ]
  %test = icmp ult i64 %i, %n
  br i1 %test, label %body, label %done
body:
  %sum = add i64 %acc, %i
  %next = add i64 %i, 1
  br label %loop
done:
  ret i64 %acc
}
