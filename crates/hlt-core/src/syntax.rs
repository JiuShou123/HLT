//! Shared, filesystem-independent syntax for Core and Static.
use crate::Diagnostic;
use crate::compiler::err;
use std::{borrow::Cow, collections::HashMap};

pub fn identifier(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
        && !matches!(s, "HALT" | "NEXT" | "INC" | "DEC" | "FORK")
}

pub fn natural(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

pub struct Line<'a> {
    pub number: usize,
    pub text: Cow<'a, str>,
}

/// Keep ordinary single-line sources borrowed, including large node lists.
pub fn lines(source: &str) -> Result<Vec<Line<'_>>, Diagnostic> {
    let mut out = Vec::new();
    let mut pending: Option<Line<'_>> = None;
    let mut depth = 0usize;
    for (idx, raw) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let text = raw
            .split('#')
            .next()
            .unwrap()
            .split("//")
            .next()
            .unwrap()
            .trim();
        if text.is_empty() {
            continue;
        }
        for c in text.bytes() {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or_else(|| err(idx + 1, "unexpected ')'"))?
                }
                _ => (),
            }
        }
        let line = if let Some(mut l) = pending.take() {
            let s = l.text.to_mut();
            s.push(' ');
            s.push_str(text);
            l
        } else {
            Line {
                number: idx + 1,
                text: Cow::Borrowed(text),
            }
        };
        if depth != 0 || text.ends_with(['=', ',']) {
            pending = Some(line);
        } else {
            out.push(line)
        }
    }
    if let Some(l) = pending {
        return Err(err(l.number, "incomplete statement"));
    }
    Ok(out)
}

#[derive(Clone, Copy)]
pub struct Decl<'a> {
    pub line: usize,
    pub name: Option<&'a str>,
    pub body: &'a str,
}

pub fn declarations<'a>(lines: &'a [Line<'_>]) -> Result<Vec<Decl<'a>>, Diagnostic> {
    let mut out = Vec::with_capacity(lines.len());
    for l in lines {
        let line = l.number;
        let Some((lhs, rhs)) = l.text.split_once('=') else {
            if !l.text.contains('(') && l.text != "HALT" {
                return Err(err(line, "expected an assignment or instruction"));
            }
            out.push(Decl {
                line,
                name: None,
                body: &l.text,
            });
            continue;
        };
        let body = rhs.trim();
        if !lhs.contains(',') {
            out.push(Decl {
                line,
                name: Some(lhs.trim()),
                body,
            });
        } else {
            let values: Vec<_> = body.split(',').map(str::trim).collect();
            if !values.iter().all(|s| natural(s))
                || (values.len() != 1 && values.len() != lhs.split(',').count())
            {
                return Err(err(line, "expected one initial value or one per node"));
            }
            for (i, id) in lhs.split(',').enumerate() {
                out.push(Decl {
                    line,
                    name: Some(id.trim()),
                    body: values[if values.len() == 1 { 0 } else { i }],
                });
            }
        }
    }
    Ok(out)
}

/// Propagate node identity backwards through forward and chained aliases.
/// Remaining names denote control positions and participate in NEXT ordering.
pub fn node_bindings<'a>(
    decls: &[Decl<'a>],
    mut nodes: HashMap<&'a str, usize>,
) -> Result<HashMap<&'a str, usize>, Diagnostic> {
    let mut parents: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut seen: std::collections::HashSet<_> = nodes.keys().copied().collect();
    let mut index = nodes.len();
    let mut last_literal: Option<&str> = None;
    for d in decls {
        let Some(id) = d.name else { continue };
        if !identifier(id) || !seen.insert(id) {
            return Err(err(
                d.line,
                format!("invalid, reserved or repeated name {id}"),
            ));
        }
        if last_literal.is_some_and(|b| std::ptr::eq(b, d.body)) || natural(d.body) {
            last_literal = Some(d.body);
            nodes.insert(id, index);
            index += 1;
        } else if identifier(d.body) {
            parents.entry(d.body).or_default().push(id);
        }
    }
    if !parents.is_empty() {
        let mut todo: Vec<_> = nodes.keys().copied().collect();
        while let Some(name) = todo.pop() {
            if let Some(aliases) = parents.remove(name) {
                for a in aliases {
                    nodes.insert(a, nodes[name]);
                    todo.push(a);
                }
            }
        }
    }
    if nodes.contains_key("start") {
        return Err(err(
            decls
                .iter()
                .find(|d| d.name == Some("start"))
                .map_or(1, |d| d.line),
            "start must be an operation",
        ));
    }
    Ok(nodes)
}

#[derive(Debug)]
pub enum Expr<'a> {
    Ref(&'a str),
    Call(&'a str, Vec<Expr<'a>>),
}
pub fn expression(s: &str) -> Result<Expr<'_>, String> {
    fn parse<'a>(s: &mut &'a str, depth: usize) -> Result<Expr<'a>, String> {
        if depth > 32 {
            return Err("nesting exceeds 32".into());
        }
        let text = s.trim_start();
        let n = text
            .find(|c: char| c != '_' && !c.is_alphanumeric() && !c.is_alphabetic())
            .unwrap_or(text.len());
        let id = &text[..n];
        if !id.starts_with(|c: char| c == '_' || c.is_alphabetic()) {
            return Err(format!("expected identifier near {text}"));
        }
        *s = text[n..].trim_start();
        let Some(rest) = s.strip_prefix('(') else {
            return Ok(Expr::Ref(id));
        };
        *s = rest.trim_start();
        let mut args = Vec::new();
        if !s.starts_with(')') {
            loop {
                args.push(parse(s, depth + 1)?);
                let Some(rest) = s.strip_prefix(',') else {
                    break;
                };
                *s = rest;
            }
        }
        *s = s
            .strip_prefix(')')
            .ok_or_else(|| format!("expected ')' near {s}"))?
            .trim_start();
        Ok(Expr::Call(id, args))
    }
    let mut rest = s;
    let e = parse(&mut rest, 0)?;
    if !rest.is_empty() {
        return Err(format!("unexpected text {rest}"));
    }
    Ok(e)
}
