use crate::{Expansion, Op};

// Reverse elimination. A FORK is finite only after *both* edges are
// accounted for. Parallel edges must be counted twice. Never follow
// successors of INC or DEC, even when they loop back to a FORK.
pub(super) fn classify(code: &[Op]) -> (Vec<Expansion>, Vec<u128>, Vec<usize>) {
    let mut parents = vec![Vec::new(); code.len()];
    let mut known = Vec::new();
    let mut result = vec![Expansion::Divergent; code.len()];
    // Saturation stays strictly above every representable flow or step limit.
    // Counts for divergent entries are unused.
    let mut counts = vec![0u128; code.len()];
    let mut roots: Vec<_> = (0..code.len()).collect();
    let mut remaining = vec![2u8; code.len()];
    for (pc, &op) in code.iter().enumerate() {
        match op {
            Op::Fork(a, b) => {
                parents[a].push(pc);
                parents[b].push(pc);
                continue;
            }
            Op::Halt => result[pc] = Expansion::Empty,
            Op::Inc(..) | Op::Dec(..) => {
                counts[pc] = 1;
                result[pc] = Expansion::Requests;
            }
        }
        known.push(pc);
    }
    while let Some(child) = known.pop() {
        for &pc in &parents[child] {
            remaining[pc] -= 1;
            if remaining[pc] == 0 {
                let Op::Fork(a, b) = code[pc] else {
                    unreachable!()
                };
                counts[pc] = counts[a].saturating_add(counts[b]);
                result[pc] = if counts[pc] == 0 {
                    Expansion::Empty
                } else {
                    // Skip chains of one live branch, but keep a fork even
                    // when both live branches reach the same instruction.
                    if counts[a] == 0 {
                        roots[pc] = roots[b];
                    } else if counts[b] == 0 {
                        roots[pc] = roots[a];
                    }
                    Expansion::Requests
                };
                known.push(pc);
            }
        }
    }
    (result, counts, roots)
}

#[test]
fn skip_empty_branches_but_keep_duplicate_requests() {
    let code = [
        Op::Halt,
        Op::Inc(0, 0),
        Op::Fork(0, 0),
        Op::Fork(2, 1),
        Op::Fork(3, 0),
        Op::Fork(4, 4),
        Op::Fork(0, 5),
    ];
    let (_, counts, roots) = classify(&code);
    assert_eq!(&roots[3..], &[1, 1, 5, 5]);
    assert_eq!(&counts[3..], &[1, 1, 2, 2]);
}
