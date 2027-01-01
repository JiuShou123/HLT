mod constraints;
use super::*;
use hlt_core::syntax::{self, Expr};
use hlt_static::{argument_values, parse_module, read_module};
use std::{
    collections::{HashMap, VecDeque},
    fmt,
};

pub struct Options {
    pub files: hlt_static::Options,
    pub max_analysis: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            files: hlt_static::Options::default(),
            max_analysis: 8_000_000,
        }
    }
}
#[derive(Debug)]
pub enum Error {
    Input(String),
    Limit(&'static str),
    Missing(usize, String),
}
impl From<String> for Error {
    fn from(s: String) -> Self {
        Self::Input(s)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(s) => f.write_str(s),
            Self::Limit(s) => write!(f, "dynamic {s} limit"),
            Self::Missing(_, s) => write!(f, "missing argument {s}"),
        }
    }
}
impl std::error::Error for Error {}
pub(crate) fn charge(left: &mut usize, n: usize) -> Result<(), Error> {
    *left = left.checked_sub(n).ok_or(Error::Limit("analysis"))?;
    Ok(())
}

type Key = (Rc<Path>, Vec<Kind>);
struct Sources<'a> {
    options: &'a Options,
    files: HashMap<Rc<Path>, Rc<String>>,
    remaining: usize,
    work: usize,
    root: Rc<Path>,
    names: Vec<String>,
}
impl<'a> Sources<'a> {
    fn load(path: &Path, options: &'a Options) -> Result<Self, Error> {
        let root = hlt_static::canonical_entry(path)?;
        let mut s = Self {
            options,
            files: HashMap::new(),
            remaining: options.files.max_bytes,
            work: options.max_analysis,
            root: root.clone(),
            names: vec![],
        };
        let src = s.read(&root)?;
        if src.len() >= s.work {
            return Err(Error::Limit("analysis"));
        }
        s.names = parse_module(&root, &src, &options.files)?.params;
        Ok(s)
    }
    fn read(&mut self, file: &Rc<Path>) -> Result<Rc<String>, Error> {
        if let Some(src) = self.files.get(file) {
            return Ok(src.clone());
        }
        let src = Rc::new(read_module(file, self.remaining).map_err(|s| {
            if s.contains("byte limit") {
                Error::Limit("source byte")
            } else {
                Error::Input(format!("{}: {s}", file.display()))
            }
        })?);
        self.remaining -= src.len();
        self.files.insert(file.clone(), src.clone());
        Ok(src)
    }
    fn build(&mut self, kinds: Vec<Kind>) -> Result<Vec<Template>, Error> {
        let mut queue = Queue::default();
        queue.insert((self.root.clone(), kinds));
        let mut templates = vec![];
        while let Some((file, signature)) = queue.todo.pop_front() {
            if templates.len() >= self.options.files.max_instances {
                return Err(Error::Limit("template"));
            }
            let src = self.read(&file)?;
            charge(&mut self.work, src.len() + 1)?;
            let module = parse_module(&file, &src, &self.options.files)?;
            let result = lower(&file, module, &signature, &mut queue, &self.names);
            templates.push(result.map_err(|e| match e {
                Error::Input(s) => Error::Input(format!("{}: {s}", file.display())),
                e => e,
            })?);
        }
        summary::solve(&mut templates, &mut self.work)?;
        Ok(templates)
    }
}

#[derive(Default)]
struct Queue {
    ids: HashMap<Key, usize>,
    todo: VecDeque<Key>,
}
impl Queue {
    fn insert(&mut self, key: Key) -> usize {
        let next = self.ids.len();
        // Specialization depends only on kinds. Keep an original representative
        // in the queue: if any wildcard is consumed it raises Missing, and the
        // next build splits that root parameter before reusing this template.
        let mut normalized = key.clone();
        for k in &mut normalized.1 {
            if matches!(k, Kind::Unused(_)) {
                *k = Kind::Unused(0);
            }
        }
        *self.ids.entry(normalized).or_insert_with(|| {
            self.todo.push_back(key);
            next
        })
    }
}

pub fn compile(path: &Path, options: &Options, args: &[String]) -> Result<Program, Error> {
    let mut s = Sources::load(path, options)?;
    let vals = argument_values(&s.names, args)?;
    let mut external = vec![];
    let mut root_args = vec![];
    let mut kinds = vec![];
    let mut ids = HashMap::new();
    for (i, (name, v)) in s.names.iter().zip(&vals).enumerate() {
        ids.insert(name.as_str(), i);
        let a = match v {
            Some((n, true)) if syntax::natural(n) => {
                let id = external.len();
                external.push((
                    name.clone(),
                    n.parse().map_err(|_| "invalid natural".to_string())?,
                ));
                Arg::Node(Node::Local(id))
            }
            Some((_, false)) => Arg::Op(0),
            _ => Arg::Missing(i),
        };
        kinds.push(match v {
            None => Kind::Unused(i),
            Some((_, true)) => Kind::Node,
            _ => Kind::Operation,
        });
        root_args.push(a);
    }
    // argument_values already rejected cycles and dangling targets.
    for (i, kind) in kinds.iter().enumerate() {
        if *kind != Kind::Node {
            continue;
        }
        let mut j = i;
        let mut chain = vec![];
        while let Arg::Missing(_) = root_args[j] {
            chain.push(j);
            j = ids[vals[j].unwrap().0];
        }
        for k in chain {
            root_args[k] = root_args[j]
        }
    }
    let templates = s.build(kinds)?;
    Ok(Program {
        templates,
        external,
        root_args,
    })
}

pub struct Signature {
    pub parameters: Vec<(String, Kind)>,
    pub private_nodes: usize,
    /// None is unconditional divergence. Otherwise these operation arguments
    /// must have finite zero-time expansions.
    pub requires: Option<Vec<String>>,
}
/// Split a signature only when a symbol is used. Forwarded but ignored
/// arguments stay wildcards. An exhausted analysis never means "invalid".
pub fn inspect(path: &Path, options: &Options) -> Result<Vec<Signature>, Error> {
    let mut s = Sources::load(path, options)?;
    if s.names.is_empty() {
        return Ok(vec![]);
    }
    let mut todo = vec![constraints::infer(&mut s)?];
    let mut out = vec![];
    let mut last = None;
    while let Some(mut k) = todo.pop() {
        charge(&mut s.work, k.len())?;
        match s.build(k.clone()) {
            Err(Error::Missing(i, _)) => {
                k[i] = Kind::Operation;
                todo.push(k.clone());
                k[i] = Kind::Node;
                todo.push(k);
            }
            Err(e @ Error::Limit(_)) => return Err(e),
            Err(e) => last = Some(e),
            Ok(ts) => {
                let t = &ts[0];
                let requires = t.summary[t.entry]
                    .as_ref()
                    .map(|c| c.terms.keys().map(|&i| s.names[i].clone()).collect());
                out.push(Signature {
                    parameters: s.names.iter().cloned().zip(k).collect(),
                    private_nodes: t.locals.len(),
                    requires,
                });
            }
        }
    }
    if out.is_empty() {
        return Err(last.unwrap());
    }
    Ok(out)
}

fn lower(
    file: &Rc<Path>,
    module: hlt_static::Module<'_>,
    kinds: &[Kind],
    queue: &mut Queue,
    root: &[String],
) -> Result<Template, Error> {
    if module.params.len() != kinds.len() {
        return Err(format!(
            "expected {} arguments, got {}",
            module.params.len(),
            kinds.len()
        )
        .into());
    }
    let ds = syntax::declarations(&module.lines).map_err(|e| e.to_string())?;
    let mut symbols = HashMap::new();
    let mut nodes = vec![];
    let mut t = Template {
        file: file.clone(),
        entry: 0,
        locals: vec![],
        ops: vec![Op::Halt],
        lines: vec![0],
        sites: vec![],
        summary: vec![],
    };
    for (i, (name, kind)) in module.params.iter().zip(kinds).enumerate() {
        let arg = match *kind {
            Kind::Node => {
                nodes.push(Node::Param(i));
                Arg::Node(Node::Param(i))
            }
            Kind::Operation => {
                t.ops.push(Op::Param(i));
                t.lines.push(module.header.line);
                Arg::Op(t.ops.len() - 1)
            }
            Kind::Unused(id) => Arg::Missing(id),
        };
        symbols.insert(name.as_str(), arg);
    }
    // A direct alias counts as a use even if its declaration follows an
    // instruction referring to it. Split the unknown kind before assigning
    // control slots, otherwise a forward node alias looks like an operation.
    for d in &ds {
        if syntax::identifier(d.body)
            && let Some(&Arg::Missing(i)) = symbols.get(d.body)
        {
            return Err(Error::Missing(i, root[i].clone()));
        }
    }
    let external = module
        .params
        .iter()
        .zip(kinds)
        .filter(|(_, k)| **k == Kind::Node)
        .enumerate()
        .map(|(i, (n, _))| (n.as_str(), i))
        .collect();
    let bindings = syntax::node_bindings(&ds, external).map_err(|e| e.to_string())?;
    let mut previous: Option<(&str, Rc<BigUint>)> = None;
    for d in &ds {
        if let Some(name) = d.name {
            if symbols.contains_key(name) {
                return Err(format!("line {}: parameter redeclared: {name}", d.line).into());
            }
            let initial = if let Some((body, value)) = &previous
                && std::ptr::eq(*body, d.body)
            {
                value.clone()
            } else if syntax::natural(d.body) {
                let value = Rc::new(
                    d.body
                        .parse::<BigUint>()
                        .map_err(|_| "invalid initial value".to_owned())?,
                );
                previous = Some((d.body, value.clone()));
                value
            } else {
                continue;
            };
            nodes.push(Node::Local(t.locals.len()));
            t.locals.push((name.to_owned(), initial));
        }
    }
    let mut slots = vec![];
    for d in &ds {
        if let Some(id) = d.name
            && let Some(&index) = bindings.get(id)
        {
            symbols.insert(id, Arg::Node(nodes[index]));
            continue;
        }
        let pc = t.ops.len();
        t.ops.push(Op::Halt);
        t.lines.push(d.line);
        slots.push((pc, d));
        if let Some(id) = d.name {
            symbols.insert(id, Arg::Op(pc));
        }
    }
    let Some(&Arg::Op(entry)) = symbols.get("start") else {
        return Err("missing start".to_string().into());
    };
    t.entry = entry;
    for (i, &(pc, d)) in slots.iter().enumerate() {
        let expr = syntax::expression(d.body).map_err(|s| format!("line {}: {s}", d.line))?;
        let mut ctx = Context {
            t: &mut t,
            symbols: &symbols,
            imports: &module.imports,
            queue,
            root,
            line: d.line,
            next: slots.get(i + 1).map(|s| s.0),
        };
        let target = ctx
            .expr(&expr)
            .and_then(|a| ctx.operation(a))
            .map_err(|e| match e {
                Error::Input(s) => Error::Input(format!("line {}: {s}", d.line)),
                e => e,
            })?;
        t.ops[pc] = Op::Jump(target);
    }
    // Resolve only local jumps. A call crosses an instance boundary.
    let mut seen = vec![false; t.ops.len()];
    for (start, _) in slots {
        let mut pc = start;
        let mut chain = vec![];
        while let Op::Jump(next) = t.ops[pc] {
            if seen[pc] {
                return Err(format!("line {}: cyclic alias", t.lines[pc]).into());
            }
            seen[pc] = true;
            chain.push(pc);
            pc = next;
        }
        for j in chain {
            t.ops[j] = Op::Jump(pc);
            seen[j] = false;
        }
    }
    Ok(t)
}

struct Context<'a> {
    t: &'a mut Template,
    symbols: &'a HashMap<&'a str, Arg>,
    imports: &'a HashMap<String, Rc<Path>>,
    queue: &'a mut Queue,
    root: &'a [String],
    line: usize,
    next: Option<usize>,
}
impl Context<'_> {
    fn operation(&self, a: Arg) -> Result<usize, Error> {
        match a {
            Arg::Op(pc) => Ok(pc),
            Arg::Missing(i) => Err(Error::Missing(i, self.root[i].clone())),
            _ => Err("expected operation".to_string().into()),
        }
    }
    fn expr(&mut self, e: &Expr<'_>) -> Result<Arg, Error> {
        let Expr::Call(id, args) = e else {
            let Expr::Ref(name) = *e else { unreachable!() };
            return match name {
                "HALT" => Ok(Arg::Op(0)),
                "NEXT" => {
                    Ok(Arg::Op(self.next.ok_or_else(|| {
                        "NEXT has no following operation".to_string()
                    })?))
                }
                _ => Ok(*self
                    .symbols
                    .get(name)
                    .ok_or_else(|| format!("unknown name {name}"))?),
            };
        };
        let args = args
            .iter()
            .map(|e| self.expr(e))
            .collect::<Result<Vec<_>, _>>()?;
        let op = match *id {
            "FORK" => Op::Fork(
                args.into_iter()
                    .map(|a| self.operation(a))
                    .collect::<Result<_, _>>()?,
            ),
            "INC" | "DEC" => {
                let Some((first, rest)) = args.split_first() else {
                    return Err(format!("invalid {id} arguments").into());
                };
                let node = match *first {
                    Arg::Node(n) => n,
                    Arg::Missing(i) => return Err(Error::Missing(i, self.root[i].clone())),
                    _ => return Err(format!("expected node in {id}").into()),
                };
                match (*id, rest) {
                    ("INC", [a]) => Op::Inc(node, self.operation(*a)?),
                    ("DEC", [a]) => {
                        let k = self.operation(*a)?;
                        Op::Dec(node, k, k)
                    }
                    ("DEC", [a, b]) => Op::Dec(node, self.operation(*a)?, self.operation(*b)?),
                    _ => return Err(format!("invalid {id} arity").into()),
                }
            }
            _ => {
                let file = self
                    .imports
                    .get(*id)
                    .ok_or_else(|| format!("unknown module {id}"))?;
                let signature = args
                    .iter()
                    .map(|a| match *a {
                        Arg::Op(_) => Kind::Operation,
                        Arg::Node(_) => Kind::Node,
                        Arg::Missing(i) => Kind::Unused(i),
                    })
                    .collect();
                let template = self.queue.insert((file.clone(), signature));
                self.t.sites.push(Site { template, args });
                Op::Call(self.t.sites.len() - 1)
            }
        };
        let pc = self.t.ops.len();
        self.t.ops.push(op);
        self.t.lines.push(self.line);
        Ok(Arg::Op(pc))
    }
}
