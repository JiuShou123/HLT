use crate::{BigUint, Op, Program, analysis};
use std::{
    collections::{HashMap, HashSet},
    fmt,
};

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
fn err(line: usize, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        line,
        message: message.into(),
    }
}

fn name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}
fn reserved(s: &str) -> bool {
    matches!(
        s,
        "HALT"
            | "NEXT"
            | "INC"
            | "DEC"
            | "FORK"
            | "USE"
            | "ARRAY"
            | "DATA"
            | "KEY"
            | "DISPLAY"
            | "JMP"
            | "JZ"
            | "JN"
            | "INT"
            | "MOD"
    )
}

struct Parser<'a> {
    rest: &'a str,
    nodes: &'a HashMap<&'a str, usize>,
    labels: &'a HashMap<&'a str, usize>,
    next: Option<usize>,
    line: usize,
    code: &'a mut Vec<Op>,
    lines: &'a mut Vec<usize>,
}
impl<'a> Parser<'a> {
    fn eat(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(r) = self.rest.strip_prefix(c) {
            self.rest = r;
            true
        } else {
            false
        }
    }
    fn need(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(format!("expected '{c}' near {}", self.rest))
        }
    }
    fn token(&mut self) -> Result<&'a str, String> {
        let s = self.rest.trim_start();
        let n = s
            .find(|c: char| c != '_' && !c.is_alphanumeric() && !c.is_alphabetic())
            .unwrap_or(s.len());
        let token = &s[..n];
        if !name(token) {
            return Err(format!("expected an identifier near {s}"));
        }
        self.rest = &s[n..];
        Ok(token)
    }
    fn expr(&mut self, depth: usize, slot: Option<usize>) -> Result<usize, String> {
        if depth > 32 {
            return Err("nesting exceeds 32".into());
        }
        let id = self.token()?;
        if !self.eat('(') {
            return match id {
                "HALT" => Ok(0),
                "NEXT" => self
                    .next
                    .ok_or_else(|| "NEXT has no following operation".into()),
                _ => self
                    .labels
                    .get(id)
                    .copied()
                    .ok_or_else(|| format!("unknown operation {id}")),
            };
        }
        let op = match id {
            "FORK" => {
                let a = self.expr(depth + 1, None)?;
                self.need(',')?;
                Op::Fork(a, self.expr(depth + 1, None)?)
            }
            "INC" | "DEC" => {
                let x = self.token()?;
                let &i = self
                    .nodes
                    .get(x)
                    .ok_or_else(|| format!("unknown node {x}"))?;
                self.need(',')?;
                let a = self.expr(depth + 1, None)?;
                if id == "INC" {
                    Op::Inc(i, a)
                } else {
                    let b = if self.eat(',') {
                        self.expr(depth + 1, None)?
                    } else {
                        a
                    };
                    Op::Dec(i, a, b)
                }
            }
            _ => return Err(format!("unsupported call {id} in static Core")),
        };
        self.need(')')?;
        Ok(if let Some(i) = slot {
            self.code[i] = op;
            i
        } else {
            self.code.push(op);
            self.lines.push(self.line);
            self.code.len() - 1
        })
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
    let mut nodes = HashMap::new();
    let mut labels = HashMap::new();
    let mut declared = HashSet::new();
    let mut names = Vec::new();
    let mut initial = Vec::new();
    let mut bodies = vec![];
    let mut lines = vec![0]; // shared HALT target
    for (idx, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = idx + 1;
        let s = raw
            .split('#')
            .next()
            .unwrap()
            .split("//")
            .next()
            .unwrap()
            .trim();
        if s.is_empty() {
            continue;
        }
        let body = if let Some((lhs, rhs)) = s.split_once('=') {
            let id = lhs.trim();
            let body = rhs.trim();
            if !name(id) || reserved(id) || !declared.insert(id) {
                return Err(err(
                    line,
                    format!("invalid, reserved or repeated name {id}"),
                ));
            }
            if !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit()) {
                if id == "start" {
                    return Err(err(line, "start must be an operation"));
                }
                nodes.insert(id, names.len());
                names.push(id.to_owned());
                initial.push(
                    body.parse::<BigUint>()
                        .map_err(|_| err(line, "invalid natural number"))?,
                );
                continue;
            }
            labels.insert(id, lines.len());
            body
        } else {
            if !s.contains('(') && s != "HALT" {
                return Err(err(line, "expected an assignment or instruction"));
            }
            s
        };
        bodies.push(body);
        lines.push(line);
    }
    let mut code = vec![Op::Halt; lines.len()];
    let mut alias: Vec<_> = (0..lines.len()).collect();
    for (j, body) in bodies.iter().enumerate() {
        let slot = j + 1;
        let line = lines[slot];
        let mut parser = Parser {
            rest: body,
            nodes: &nodes,
            labels: &labels,
            next: (slot < bodies.len()).then_some(slot + 1),
            code: &mut code,
            lines: &mut lines,
            line,
        };
        let pc = parser.expr(0, Some(slot)).map_err(|msg| err(line, msg))?;
        if !parser.rest.trim().is_empty() {
            return Err(err(line, format!("unexpected text {}", parser.rest)));
        }
        if pc == slot && !body.contains('(') {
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
    let (expansion, request_counts) = analysis::classify(&code);
    Ok(Program {
        names,
        initial,
        entry: target(start),
        code,
        lines,
        expansion,
        request_counts,
    })
}
