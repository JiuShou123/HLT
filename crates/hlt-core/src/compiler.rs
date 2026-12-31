use crate::{BigUint, Op, Program, analysis};
use std::{collections::HashMap, fmt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub message: String,
}
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for Diagnostic {}
pub(crate) fn err(line: usize, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        line,
        message: message.into(),
    }
}

use crate::syntax::{self, Expr};

struct Lower<'a> {
    nodes: &'a HashMap<&'a str, usize>,
    labels: &'a HashMap<&'a str, usize>,
    next: Option<usize>,
    line: usize,
    code: &'a mut Vec<Op>,
    lines: &'a mut Vec<usize>,
}
impl Lower<'_> {
    fn store(&mut self, op: Op, slot: Option<usize>) -> usize {
        if let Some(i) = slot {
            self.code[i] = op;
            i
        } else {
            self.code.push(op);
            self.lines.push(self.line);
            self.code.len() - 1
        }
    }

    // Keep leaf order stable for seeded arbitration. A unary fork remains
    // a control operation, even for start=FORK(start).
    fn fork(&mut self, args: &[Expr<'_>], slot: Option<usize>) -> Result<usize, String> {
        if args.is_empty() {
            return Ok(0);
        }
        let op = if args.len() == 1 {
            Op::Fork(self.lower(&args[0], None)?, 0)
        } else {
            let (l, r) = args.split_at(args.len() / 2);
            let mut branch = |xs: &[Expr<'_>]| {
                if xs.len() == 1 {
                    self.lower(&xs[0], None)
                } else {
                    self.fork(xs, None)
                }
            };
            Op::Fork(branch(l)?, branch(r)?)
        };
        Ok(self.store(op, slot))
    }

    fn lower(&mut self, e: &Expr<'_>, slot: Option<usize>) -> Result<usize, String> {
        match e {
            Expr::Ref("HALT") => Ok(0),
            Expr::Ref("NEXT") => self
                .next
                .ok_or_else(|| "NEXT has no following operation".into()),
            Expr::Ref(id) => self
                .labels
                .get(id)
                .copied()
                .ok_or_else(|| format!("expected operation, got {id}")),
            Expr::Call("FORK", args) => self.fork(args, slot),
            Expr::Call(id @ ("INC" | "DEC"), args) => {
                let [Expr::Ref(x), yes, rest @ ..] = args.as_slice() else {
                    return Err(format!("invalid {id} arguments"));
                };
                let &i = self
                    .nodes
                    .get(x)
                    .ok_or_else(|| format!("expected node, got {x}"))?;
                let a = self.lower(yes, None)?;
                let op = match (*id, rest) {
                    ("INC", []) => Op::Inc(i, a),
                    ("DEC", []) => Op::Dec(i, a, a),
                    ("DEC", [no]) => Op::Dec(i, a, self.lower(no, None)?),
                    _ => return Err(format!("invalid {id} arity")),
                };
                Ok(self.store(op, slot))
            }
            Expr::Call(id, _) => Err(format!("unsupported call {id} in Core")),
        }
    }
}

// Resolve pure labels iteratively. A cycle of aliases defines no operation.
fn resolve(alias: &mut [usize], lines: &[usize]) -> Result<(), Diagnostic> {
    let mut visiting = vec![false; alias.len()];
    for start in 1..alias.len() {
        let mut path = vec![];
        let mut i = start;
        while alias[i] != i {
            if visiting[i] {
                return Err(err(lines[i], "cyclic alias"));
            }
            visiting[i] = true;
            path.push(i);
            i = alias[i];
        }
        for j in path {
            alias[j] = i;
            visiting[j] = false;
        }
    }
    Ok(())
}

/// Compile one UTF-8 source unit. No file resolver or dynamic scope exists.
pub fn compile(source: &str) -> Result<Program, Diagnostic> {
    let logical = syntax::lines(source)?;
    let decls = syntax::declarations(&logical)?;
    let nodes = syntax::node_bindings(&decls, HashMap::new())?;
    let mut names = Vec::new();
    let mut aliases = Vec::new();
    let mut initial: Vec<BigUint> = Vec::new();
    let mut previous_literal: Option<&str> = None;
    let mut labels = HashMap::new();
    let mut lines = vec![0];
    let mut bodies = Vec::new();
    for d in decls {
        if let Some(id) = d.name {
            if let Some(&i) = nodes.get(id) {
                if syntax::natural(d.body) {
                    names.push(id.to_owned());
                    // A,B,...=n shares the same source slice. Parse it once,
                    // then clone the value into independent counters.
                    let value = if previous_literal.is_some_and(|s| std::ptr::eq(s, d.body)) {
                        initial.last().unwrap().clone()
                    } else {
                        previous_literal = Some(d.body);
                        d.body
                            .parse::<BigUint>()
                            .map_err(|_| err(d.line, "invalid natural number"))?
                    };
                    initial.push(value);
                } else {
                    aliases.push((id.to_owned(), i))
                }
                continue;
            }
            labels.insert(id, lines.len());
        }
        lines.push(d.line);
        bodies.push(d.body);
    }
    let mut code = vec![Op::Halt; lines.len()];
    let mut alias: Vec<_> = (0..lines.len()).collect();
    for (j, body) in bodies.iter().enumerate() {
        let slot = j + 1;
        let line = lines[slot];
        let expr = syntax::expression(body).map_err(|msg| err(line, msg))?;
        let pc = Lower {
            nodes: &nodes,
            labels: &labels,
            next: (slot < bodies.len()).then_some(slot + 1),
            line,
            code: &mut code,
            lines: &mut lines,
        }
        .lower(&expr, Some(slot))
        .map_err(|msg| err(line, msg))?;
        if pc == slot && matches!(expr, Expr::Ref(_)) {
            return Err(err(line, "cyclic alias"));
        }
        alias[slot] = pc;
    }
    let &start = labels.get("start").ok_or_else(|| err(1, "missing start"))?;
    resolve(&mut alias, &lines)?;
    let target = |i: usize| alias.get(i).copied().unwrap_or(i);
    for op in &mut code {
        match op {
            Op::Halt => (),
            Op::Inc(_, a) => *a = target(*a),
            Op::Dec(_, a, b) | Op::Fork(a, b) => {
                *a = target(*a);
                *b = target(*b)
            }
        }
    }
    // Alias slots are never executed. Mirror their targets for graph inspection.
    for (slot, &pc) in alias.iter().enumerate() {
        code[slot] = code[pc];
    }
    let (expansion, request_counts, request_roots) = analysis::classify(&code);
    Ok(Program {
        names,
        aliases,
        initial,
        entry: target(start),
        code,
        lines,
        expansion: expansion.into_boxed_slice(),
        request_counts: request_counts.into_boxed_slice(),
        request_roots: request_roots.into_boxed_slice(),
    })
}
