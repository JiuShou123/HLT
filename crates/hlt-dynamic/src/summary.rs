//! A finite expansion is a sum of constant requests and occurrences of
//! formal continuations. Its support is exactly the demand set. None is
//! bottom (no finite proof); Some(zero) is a proof of an empty expansion.
//! All coefficients saturate above any possible machine flow budget.
use super::*;
use compiler::charge;
use std::collections::{BTreeMap, VecDeque};

#[derive(Default, Debug, Clone)]
pub(super) struct Counts {
    base: u128,
    pub terms: BTreeMap<usize, u128>,
}
impl Counts {
    fn add(&mut self, other: &Self, k: u128, left: &mut usize) -> Result<(), Error> {
        charge(left, 1 + other.terms.len())?;
        self.base = self.base.saturating_add(other.base.saturating_mul(k));
        for (&i, &x) in &other.terms {
            let e = self.terms.entry(i).or_default();
            *e = e.saturating_add(x.saturating_mul(k));
        }
        Ok(())
    }
    pub fn eval(&self, values: &[Option<u128>]) -> Option<u128> {
        self.terms.iter().try_fold(self.base, |n, (&i, &k)| {
            Some(n.saturating_add(k.saturating_mul(values[i]?)))
        })
    }
}

type Id = (usize, usize);

// As soon as every demanded operand has a finite proof its coefficients
// are final. Never wait on unused actuals (in particular ignore(omega)).
fn derive(ts: &[Template], (file, pc): Id, left: &mut usize) -> Result<Option<Counts>, Error> {
    let t = &ts[file];
    let mut c = Counts::default();
    let mut add = |p: usize, k| -> Result<bool, Error> {
        let Some(v) = &t.summary[p] else {
            return Ok(false);
        };
        c.add(v, k, left)?;
        Ok(true)
    };
    match &t.ops[pc] {
        Op::Halt => (),
        Op::Inc(..) | Op::Dec(..) => c.base = 1,
        Op::Param(i) => {
            c.terms.insert(*i, 1);
        }
        Op::Jump(p) => {
            if !add(*p, 1)? {
                return Ok(None);
            }
        }
        Op::Fork(ps) => {
            for p in ps {
                if !add(*p, 1)? {
                    return Ok(None);
                }
            }
        }
        Op::Call(j) => {
            let site = &t.sites[*j];
            let target = &ts[site.template];
            let Some(s) = &target.summary[target.entry] else {
                return Ok(None);
            };
            for (&i, &n) in &s.terms {
                let Arg::Op(p) = site.args[i] else {
                    unreachable!()
                };
                if !add(p, n)? {
                    return Ok(None);
                }
            }
            c.base = c.base.saturating_add(s.base);
        }
    }
    Ok(Some(c))
}

pub(super) fn solve(ts: &mut [Template], left: &mut usize) -> Result<(), Error> {
    let mut users = vec![];
    let mut todo = VecDeque::new();
    for t in ts.iter_mut() {
        t.summary = vec![None; t.ops.len()];
        users.push(vec![vec![]; t.ops.len()]);
    }
    for (i, t) in ts.iter().enumerate() {
        for (pc, op) in t.ops.iter().enumerate() {
            let id = (i, pc);
            todo.push_back(id);
            match op {
                Op::Jump(p) => users[i][*p].push(id),
                Op::Fork(ps) => {
                    for p in ps {
                        users[i][*p].push(id)
                    }
                }
                Op::Call(j) => {
                    let s = &t.sites[*j];
                    users[s.template][ts[s.template].entry].push(id);
                    for arg in &s.args {
                        if let Arg::Op(p) = arg {
                            users[i][*p].push(id)
                        }
                    }
                }
                _ => (),
            }
        }
    }
    let mut queued: Vec<_> = ts.iter().map(|t| vec![true; t.ops.len()]).collect();
    while let Some((i, p)) = todo.pop_front() {
        charge(left, 1)?;
        queued[i][p] = false;
        if let Some(c) = derive(ts, (i, p), left)? {
            ts[i].summary[p] = Some(c);
            for &(f, q) in &users[i][p] {
                if ts[f].summary[q].is_none() && !queued[f][q] {
                    queued[f][q] = true;
                    todo.push_back((f, q))
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Independent exhaustive boolean evaluator. A template has two formal
    // continuations and one recursive call. Compare every expression and all
    // four valuations, including non-strict calls and cyclic dependencies.
    #[test]
    fn all_small_recursive_truth_tables() {
        for entry in 0..7 {
            for a in 0..7 {
                for b in 0..7 {
                    for c in 0..7 {
                        for d in 0..7 {
                            let mut t = Template {
                                file: Path::new("test").into(),
                                entry,
                                locals: vec![],
                                lines: vec![],
                                ops: vec![
                                    Op::Halt,
                                    Op::Param(0),
                                    Op::Param(1),
                                    Op::Inc(Node::Local(0), 6),
                                    Op::Fork(vec![a, b]),
                                    Op::Call(0),
                                    Op::Fork(vec![4, 5]),
                                ],
                                sites: vec![Site {
                                    template: 0,
                                    args: vec![Arg::Op(c), Arg::Op(d)],
                                }],
                                summary: vec![],
                            };
                            solve(std::slice::from_mut(&mut t), &mut 10_000).unwrap();
                            let mut table = [[false; 7]; 4];
                            loop {
                                let old = table;
                                for (v, row) in old.iter().enumerate() {
                                    let args = usize::from(row[c]) + 2 * usize::from(row[d]);
                                    table[v] = [
                                        true,
                                        v & 1 != 0,
                                        v & 2 != 0,
                                        true,
                                        row[a] && row[b],
                                        old[args][entry],
                                        row[4] && row[5],
                                    ];
                                }
                                if table == old {
                                    break;
                                }
                            }
                            for (v, row) in table.iter().enumerate() {
                                let args = [(v & 1 != 0).then_some(1), (v & 2 != 0).then_some(1)];
                                for (i, s) in t.summary.iter().enumerate() {
                                    assert_eq!(
                                        s.as_ref().and_then(|s| s.eval(&args)).is_some(),
                                        row[i],
                                        "{a} {b} {c} {d} v={v} pc={i}"
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
