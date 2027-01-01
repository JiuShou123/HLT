// Necessary kind constraints only. A polymorphic callee can have different
// actual kinds at different sites, so propagate requirements *to* callers,
// never propagate a caller's choice back into the shared file.
use super::*;
use hlt_core::syntax::{self, Expr};
use std::collections::{HashMap, HashSet, VecDeque};

type Slot = (Rc<Path>, usize);
#[derive(Default)]
struct Graph {
    edges: HashMap<Slot, Vec<Slot>>,
    demands: VecDeque<(Slot, Kind)>,
    files: VecDeque<Rc<Path>>,
}

impl Graph {
    fn scan(
        &mut self,
        file: &Rc<Path>,
        src: &str,
        options: &hlt_static::Options,
    ) -> Result<(), Error> {
        let m = hlt_static::parse_module(file, src, options)?;
        let ds = syntax::declarations(&m.lines).map_err(|e| format!("{}:{e}", file.display()))?;
        let mut aliases: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut names: HashSet<_> = m.params.iter().map(String::as_str).collect();
        for d in &ds {
            if let Some(id) = d.name {
                if !names.insert(id) {
                    return Err(format!("{}:{}: repeated name {id}", file.display(), d.line).into());
                }
                if syntax::identifier(d.body) {
                    aliases.entry(d.body).or_default().push(id);
                }
            }
        }
        let mut origin = HashMap::new();
        for (i, p) in m.params.iter().enumerate() {
            let mut todo = vec![p.as_str()];
            while let Some(id) = todo.pop() {
                origin.insert(id, i);
                if id == "start" {
                    self.demands.push_back(((file.clone(), i), Kind::Operation));
                }
                if let Some(children) = aliases.remove(id) {
                    todo.extend(children);
                }
            }
        }
        let mut literal: Option<&str> = None;
        for d in ds {
            if literal.is_some_and(|b| std::ptr::eq(b, d.body)) || syntax::natural(d.body) {
                literal = Some(d.body);
                continue;
            }
            let at = || format!("{}:{}", file.display(), d.line);
            let expr = syntax::expression(d.body).map_err(|s| format!("{}: {s}", at()))?;
            let mut work = vec![(&expr, None, None)];
            while let Some((e, required, from)) = work.pop() {
                match e {
                    Expr::Ref(id) => {
                        if !matches!(*id, "NEXT" | "HALT") && !names.contains(id) {
                            return Err(format!("{}: unknown name {id}", at()).into());
                        }
                        if let Some(&i) = origin.get(id) {
                            let slot = (file.clone(), i);
                            if let Some(kind) = required {
                                self.demands.push_back((slot, kind));
                            } else if let Some(child) = from {
                                self.edges.entry(child).or_default().push(slot);
                            }
                        }
                    }
                    Expr::Call(id, args) => {
                        if matches!(*id, "INC" | "DEC" | "FORK") {
                            for (i, arg) in args.iter().enumerate() {
                                let kind = if i == 0 && *id != "FORK" {
                                    Kind::Node
                                } else {
                                    Kind::Operation
                                };
                                work.push((arg, Some(kind), None));
                            }
                        } else {
                            let child = m
                                .imports
                                .get(*id)
                                .ok_or_else(|| format!("{}: unknown module {id}", at()))?;
                            self.files.push_back(child.clone());
                            for (i, arg) in args.iter().enumerate() {
                                work.push((arg, None, Some((child.clone(), i))));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn infer(s: &mut Sources<'_>) -> Result<Vec<Kind>, Error> {
    let mut g = Graph::default();
    g.files.push_back(s.root.clone());
    let mut seen = HashSet::new();
    while let Some(file) = g.files.pop_front() {
        if !seen.insert(file.clone()) {
            continue;
        }
        let src = s.read(&file)?;
        charge(&mut s.work, src.len() + 1)?;
        g.scan(&file, &src, &s.options.files)?;
    }
    let mut known = HashMap::new();
    while let Some((slot, kind)) = g.demands.pop_front() {
        // Conflicting requirements are reported at the offending use by lower.
        if known.contains_key(&slot) {
            continue;
        }
        if let Some(next) = g.edges.remove(&slot) {
            g.demands.extend(next.into_iter().map(|x| (x, kind)));
        }
        known.insert(slot, kind);
    }
    Ok((0..s.names.len())
        .map(|i| {
            known
                .get(&(s.root.clone(), i))
                .copied()
                .unwrap_or(Kind::Unused(i))
        })
        .collect())
}
