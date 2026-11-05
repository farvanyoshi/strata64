//! Bounded comparison refinement. All arithmetic is on bit vectors; signed
//! ordering is obtained by splitting at the sign bit, never by assuming nowrap.
use super::domain::WordRange;
use crate::v1::Opcode;

pub(super) fn refine(op: Opcode, a: WordRange, b: WordRange) -> Option<(WordRange, WordRange)> {
    use Opcode::*;
    let unsigned = match op {
        CmpLt => CmpLtu,
        CmpLe => CmpLeu,
        CmpGt => CmpGtu,
        CmpGe => CmpGeu,
        _ => return unsigned(op, a, b),
    };
    const SIGN: u64 = 1 << 63;
    let parts = |r: WordRange| [r.intersect(0, SIGN - 1), r.intersect(SIGN, u64::MAX)];
    let mut result: Option<(WordRange, WordRange)> = None;
    for x in parts(a).into_iter().flatten() {
        for y in parts(b).into_iter().flatten() {
            let bias =
                |r: WordRange| WordRange::new(r.min() ^ SIGN, r.max() ^ SIGN, r.stride()).unwrap();
            if let Some((p, q)) = self::unsigned(unsigned, bias(x), bias(y)) {
                let pair = (bias(p), bias(q));
                result = Some(match result {
                    None => pair,
                    Some((p, q)) => (p.join(pair.0), q.join(pair.1)),
                });
            }
        }
    }
    result
}
fn unsigned(op: Opcode, a: WordRange, b: WordRange) -> Option<(WordRange, WordRange)> {
    use Opcode::*;
    let (a, b) = match op {
        CmpLtu => (
            a.intersect(0, b.max().checked_sub(1)?),
            b.intersect(a.min().checked_add(1)?, u64::MAX),
        ),
        CmpLeu => (a.intersect(0, b.max()), b.intersect(a.min(), u64::MAX)),
        CmpGtu => return unsigned(CmpLtu, b, a).map(|(b, a)| (a, b)),
        CmpGeu => return unsigned(CmpLeu, b, a).map(|(b, a)| (a, b)),
        CmpEq => (a.intersect(b.min(), b.max()), b.intersect(a.min(), a.max())),
        CmpNe => {
            let exclude = |r: WordRange, n: Option<u64>| match n {
                Some(n) if r.singleton() == Some(n) => None,
                Some(n) if r.min() == n => r.intersect(n.checked_add(1)?, u64::MAX),
                Some(n) if r.max() == n => r.intersect(0, n.checked_sub(1)?),
                _ => Some(r),
            };
            (exclude(a, b.singleton()), exclude(b, a.singleton()))
        }
        _ => (Some(a), Some(b)),
    };
    Some((a?, b?))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_signed_unsigned_relation_oracle() {
        use Opcode::*;
        let words = [
            0,
            1,
            2,
            7,
            (1 << 63) - 1,
            1 << 63,
            (1 << 63) + 1,
            u64::MAX - 1,
            u64::MAX,
        ];
        let ranges: Vec<_> = words
            .iter()
            .flat_map(|a| {
                words.iter().filter(move |b| a <= *b).flat_map(move |b| {
                    [1, 2, 3, 8].map(|stride| WordRange::new(*a, *b, stride).unwrap())
                })
            })
            .collect();
        let mut pairs = 0;
        for op in [
            CmpEq, CmpNe, CmpLt, CmpLe, CmpGt, CmpGe, CmpLtu, CmpLeu, CmpGtu, CmpGeu,
        ] {
            for a in &ranges {
                for b in &ranges {
                    let result = refine(op, *a, *b);
                    for x in words.iter().copied().filter(|x| a.contains(*x)) {
                        for y in words.iter().copied().filter(|y| b.contains(*y)) {
                            let holds = match op {
                                CmpEq => x == y,
                                CmpNe => x != y,
                                CmpLt => (x as i64) < (y as i64),
                                CmpLe => (x as i64) <= (y as i64),
                                CmpGt => (x as i64) > (y as i64),
                                CmpGe => (x as i64) >= (y as i64),
                                CmpLtu => x < y,
                                CmpLeu => x <= y,
                                CmpGtu => x > y,
                                _ => x >= y,
                            };
                            if holds {
                                let (p, q) = result.expect("lost reachable comparison edge");
                                assert!(
                                    p.contains(x) && q.contains(y),
                                    "{op:?} {a:?} {b:?} {x} {y}"
                                );
                            }
                        }
                    }
                    pairs += 1;
                }
            }
        }
        println!("V1_BE_RELATIONS pairs={pairs}");
    }
}
