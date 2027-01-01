use super::*;
use hlt_core::{Random, SplitMix64, select_winners};
use std::{collections::HashMap, fmt};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub ticks: u64,
    pub steps: u64,
    pub flows: usize,
    pub dirty_nodes: usize,
    pub expansion_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        let l = hlt_core::Limits::default();
        Self {
            ticks: l.ticks,
            steps: l.steps,
            flows: l.flows,
            dirty_nodes: usize::MAX,
            expansion_work: 1_000_000,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Ticks,
    Steps,
    Flows,
    DirtyNodes,
    Work,
    Random,
    Allocation,
}
impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ticks => "tick limit",
            Self::Steps => "step limit",
            Self::Flows => "flow limit",
            Self::DirtyNodes => "dirty node limit",
            Self::Work => "expansion work limit",
            Self::Random => "random source failure",
            Self::Allocation => "host allocation failure",
        })
    }
}
impl std::error::Error for Fault {}

/// Buffer words from a non-rewindable source until a whole tick commits.
struct Replay<'a> {
    source: &'a mut dyn Random,
    words: Vec<u64>,
    pos: usize,
    allocation_failed: bool,
}
impl Random for Replay<'_> {
    fn word(&mut self) -> Result<u64, hlt_core::Fault> {
        if self.pos == self.words.len() {
            if self.words.try_reserve(1).is_err() {
                self.allocation_failed = true;
                return Err(hlt_core::Fault::Allocation);
            }
            self.words.push(self.source.word()?);
        }
        self.pos += 1;
        Ok(self.words[self.pos - 1])
    }
}
enum Source<'a> {
    System,
    Seed(SplitMix64),
    External(Replay<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Counter(usize, usize);
const EXTERNAL: usize = usize::MAX;
#[derive(Clone, Copy, Debug)]
struct Target(usize, usize);
struct Environment {
    nodes: Vec<Option<Counter>>,
    ops: Vec<Option<Target>>,
    counts: Vec<Option<u128>>,
}
impl Environment {
    fn new(n: usize) -> Self {
        Self {
            nodes: vec![None; n],
            ops: vec![None; n],
            counts: vec![None; n],
        }
    }
    fn node(&self, owner: usize, x: Node) -> Counter {
        match x {
            Node::Local(i) => Counter(owner, i),
            Node::Param(i) => self.nodes[i].unwrap(),
        }
    }
}
struct Address {
    depth: usize,
    parent: Option<(usize, usize)>,
    template: usize,
    env: Option<Environment>,
}
struct Tree<'a> {
    p: &'a Program,
    addresses: Vec<Address>,
    // Canonical prefix IDs, independent of the disposable environment cache.
    children: HashMap<(usize, usize), usize>,
}
impl<'a> Tree<'a> {
    fn new(p: &'a Program) -> Self {
        let mut tree = Self {
            p,
            addresses: vec![Address {
                depth: 0,
                parent: None,
                template: 0,
                env: None,
            }],
            children: HashMap::new(),
        };
        tree.restore(0);
        tree
    }
    fn template(&self, u: usize) -> &Template {
        &self.p.templates[self.addresses[u].template]
    }
    fn env(&self, u: usize) -> &Environment {
        self.addresses[u].env.as_ref().unwrap()
    }
    fn count(&self, Target(u, pc): Target) -> Option<u128> {
        self.template(u).summary[pc]
            .as_ref()?
            .eval(&self.env(u).counts)
    }
    fn bind(&self, u: usize) -> Environment {
        let Some((parent, j)) = self.addresses[u].parent else {
            let mut env = Environment::new(self.p.root_args.len());
            for (i, arg) in self.p.root_args.iter().enumerate() {
                match arg {
                    Arg::Node(Node::Local(k)) => env.nodes[i] = Some(Counter(EXTERNAL, *k)),
                    Arg::Op(_) => {
                        env.ops[i] = Some(Target(0, 0));
                        env.counts[i] = Some(0);
                    }
                    _ => (),
                }
            }
            return env;
        };
        let args = &self.template(parent).sites[j].args;
        let mut env = Environment::new(args.len());
        for (i, arg) in args.iter().enumerate() {
            match *arg {
                Arg::Node(n) => env.nodes[i] = Some(self.env(parent).node(parent, n)),
                Arg::Op(pc) => {
                    // A forwarded continuation keeps its lexical owner. Looking up its
                    // cardinality is not executing it: unused divergent actuals are legal.
                    let target = Target(parent, pc);
                    env.ops[i] = Some(target);
                    env.counts[i] = self.count(target);
                }
                Arg::Missing(_) => (),
            }
        }
        env
    }
    fn restore(&mut self, mut u: usize) {
        let mut chain = vec![];
        while self.addresses[u].env.is_none() {
            chain.push(u);
            let Some((v, _)) = self.addresses[u].parent else {
                break;
            };
            u = v;
        }
        for i in chain.into_iter().rev() {
            self.addresses[i].env = Some(self.bind(i));
        }
    }
    fn child(&mut self, u: usize, j: usize) -> Result<usize, Fault> {
        let key = (u, j);
        if let Some(&id) = self.children.get(&key) {
            self.restore(id);
            return Ok(id);
        }
        let id = self.addresses.len();
        let template = self.template(u).sites[j].template;
        self.addresses
            .try_reserve(1)
            .map_err(|_| Fault::Allocation)?;
        self.children
            .try_reserve(1)
            .map_err(|_| Fault::Allocation)?;
        self.addresses.push(Address {
            depth: self.addresses[u].depth + 1,
            parent: Some(key),
            template,
            env: None,
        });
        self.children.insert(key, id);
        self.restore(id);
        Ok(id)
    }
    fn decl(&self, Counter(u, k): Counter) -> (&str, &BigUint) {
        if u == EXTERNAL {
            (&self.p.external[k].0, &self.p.external[k].1)
        } else {
            (&self.template(u).locals[k].0, &self.template(u).locals[k].1)
        }
    }
    fn path(&self, mut u: usize) -> Vec<usize> {
        let mut path = vec![];
        while let Some((v, j)) = self.addresses[u].parent {
            path.push(j);
            u = v
        }
        path.reverse();
        path
    }
    // Static numbers instances breadth first, not in first-visit order.
    // Shared prefixes stay interned. At equal depth the two children of
    // the lowest common ancestor determine lexicographic order.
    fn compare(
        &self,
        Counter(mut u, k): Counter,
        Counter(mut v, l): Counter,
    ) -> std::cmp::Ordering {
        if u == v {
            return k.cmp(&l);
        }
        if u == EXTERNAL || v == EXTERNAL {
            return v.cmp(&u);
        }
        let depth = self.addresses[u].depth.cmp(&self.addresses[v].depth);
        if !depth.is_eq() {
            return depth;
        }
        loop {
            let (a, i) = self.addresses[u].parent.unwrap();
            let (b, j) = self.addresses[v].parent.unwrap();
            if a == b {
                return i.cmp(&j);
            }
            (u, v) = (a, b);
        }
    }
}

#[derive(Default)]
struct Group {
    inc: usize,
    take: Vec<usize>,
    wins: usize,
}
struct Batch {
    next: Vec<Target>,
    yes: Vec<Target>,
    changes: Vec<(Counter, Option<BigUint>)>,
    races: Vec<(Counter, Group)>,
}
impl Batch {
    fn arbitrate(&mut self, rng: &mut dyn Random) -> Result<(), Fault> {
        for (_, g) in &mut self.races {
            select_winners(&mut g.take, g.wins, rng).map_err(|_| Fault::Random)?;
            for &j in &g.take[..g.wins] {
                self.next[j] = self.yes[j];
            }
        }
        Ok(())
    }
}
fn buffer<T>(n: usize) -> Result<Vec<T>, Fault> {
    let mut v = vec![];
    v.try_reserve_exact(n).map_err(|_| Fault::Allocation)?;
    Ok(v)
}

pub struct Request<'a> {
    pub file: &'a Path,
    pub line: usize,
    pub inc: bool,
    pub owner: usize,
    pub index: usize,
    pub name: &'a str,
    pub initial: &'a BigUint,
    pub value: &'a BigUint,
}
pub struct Machine<'a> {
    tree: Tree<'a>,
    frontier: Vec<Target>,
    executed: Vec<Target>,
    dirty: HashMap<Counter, BigUint>,
    ticks: u64,
    steps: u64,
    rng: Source<'a>,
    pub limits: Limits,
}
impl<'a> Machine<'a> {
    pub fn system(p: &'a Program) -> Self {
        Self::init(p, Source::System)
    }
    pub fn seeded(p: &'a Program, seed: u64) -> Self {
        Self::init(p, Source::Seed(SplitMix64(seed)))
    }
    pub fn new(p: &'a Program, rng: &'a mut dyn Random) -> Self {
        Self::init(
            p,
            Source::External(Replay {
                source: rng,
                words: vec![],
                pos: 0,
                allocation_failed: false,
            }),
        )
    }
    fn init(p: &'a Program, rng: Source<'a>) -> Self {
        Self {
            tree: Tree::new(p),
            frontier: vec![Target(0, p.templates[0].entry)],
            executed: vec![],
            dirty: HashMap::new(),
            ticks: 0,
            steps: 0,
            rng,
            limits: Limits::default(),
        }
    }
    pub fn ticks(&self) -> u64 {
        self.ticks
    }
    pub fn steps(&self) -> u64 {
        self.steps
    }
    pub fn dirty_nodes(&self) -> usize {
        self.dirty.len()
    }
    pub fn discard_random_buffer(&mut self) {
        if let Source::External(r) = &mut self.rng {
            r.words.clear();
            r.pos = 0;
        }
    }
    /// Drop all derived bindings, then restore only the current frontier's ancestry.
    pub fn clear_cache(&mut self) {
        for a in &mut self.tree.addresses {
            a.env = None
        }
        for target in &self.frontier {
            self.tree.restore(target.0)
        }
    }
    fn value(&self, x: Counter) -> &BigUint {
        self.dirty.get(&x).unwrap_or_else(|| self.tree.decl(x).1)
    }
    pub fn roots(&self) -> impl Iterator<Item = (&str, &BigUint)> {
        self.tree
            .template(0)
            .locals
            .iter()
            .enumerate()
            .map(|(i, (n, _))| (n.as_str(), self.value(Counter(0, i))))
    }
    pub fn external(&self) -> impl Iterator<Item = (&str, &BigUint)> {
        self.tree
            .p
            .external
            .iter()
            .enumerate()
            .map(|(i, (n, _))| (n.as_str(), self.value(Counter(EXTERNAL, i))))
    }
    /// Collect all addresses. Prefer iter_private_dirty for deeply nested programs.
    pub fn private_dirty(&self) -> Vec<(Vec<usize>, &str, &BigUint)> {
        self.iter_private_dirty().collect()
    }
    /// Only materialize the current path, in Static instance order.
    pub fn iter_private_dirty(&self) -> impl Iterator<Item = (Vec<usize>, &str, &BigUint)> {
        let mut xs: Vec<_> = self
            .dirty
            .keys()
            .copied()
            .filter(|c| c.0 != 0 && c.0 != EXTERNAL)
            .collect();
        xs.sort_unstable_by(|&a, &b| self.tree.compare(a, b));
        xs.into_iter()
            .map(|x| (self.tree.path(x.0), self.tree.decl(x).0, self.value(x)))
    }
    /// Last committed requests, including unsuccessful DEC and repeated targets.
    pub fn requests(&self) -> impl Iterator<Item = Request<'_>> {
        self.executed.iter().map(|&Target(u, pc)| {
            let t = self.tree.template(u);
            let (n, inc) = match t.ops[pc] {
                Op::Inc(n, _) => (n, true),
                Op::Dec(n, ..) => (n, false),
                _ => unreachable!(),
            };
            let counter = self.tree.env(u).node(u, n);
            let (name, initial) = self.tree.decl(counter);
            Request {
                file: &t.file,
                line: t.lines[pc],
                inc,
                owner: counter.0,
                index: counter.1,
                name,
                initial,
                value: self.value(counter),
            }
        })
    }
    /// Obtain a path lazily, once per observed instance. External arguments
    /// occupy a separate address space from root declarations.
    pub fn instance_path(&self, owner: usize) -> Option<Vec<usize>> {
        (owner < self.tree.addresses.len()).then(|| self.tree.path(owner))
    }
    pub fn executed(&self) -> impl Iterator<Item = (&Path, usize, &'static str)> {
        self.executed.iter().map(|&Target(u, p)| {
            let t = self.tree.template(u);
            (
                &*t.file,
                t.lines[p],
                if matches!(t.ops[p], Op::Inc(..)) {
                    "INC"
                } else {
                    "DEC"
                },
            )
        })
    }
    fn size(&self) -> Result<u128, Status> {
        let mut n = 0u128;
        for &x in &self.frontier {
            let Some(k) = self.tree.count(x) else {
                return Err(Status::Divergent {
                    line: self.tree.template(x.0).lines[x.1],
                });
            };
            n = n.saturating_add(k);
        }
        if n == 0 { Err(Status::Halted) } else { Ok(n) }
    }
    /// First divergent frontier position, not necessarily the cycle itself.
    pub fn divergence_origin(&self) -> Option<(&Path, usize)> {
        let x = self
            .frontier
            .iter()
            .find(|&&x| self.tree.count(x).is_none())?;
        let t = self.tree.template(x.0);
        Some((&t.file, t.lines[x.1]))
    }
    pub fn status(&self) -> Status {
        self.size().err().unwrap_or(Status::Ready)
    }
    fn collect_requests(&mut self, n: usize) -> Result<Vec<Target>, Fault> {
        if n > self.limits.expansion_work {
            return Err(Fault::Work);
        }
        let mut result = buffer(n)?;
        let mut todo = buffer(self.frontier.len())?;
        todo.extend(self.frontier.iter().rev().copied());
        let mut left = self.limits.expansion_work;
        while let Some(x @ Target(u, pc)) = todo.pop() {
            left = left.checked_sub(1).ok_or(Fault::Work)?;
            if self.tree.count(x) == Some(0) {
                continue;
            }
            match &self.tree.template(u).ops[pc] {
                Op::Halt => unreachable!(),
                Op::Inc(..) | Op::Dec(..) => result.push(x),
                Op::Jump(p) => todo.push(Target(u, *p)),
                Op::Param(i) => todo.push(self.tree.env(u).ops[*i].unwrap()),
                Op::Fork(ps) => {
                    if ps.len() > left {
                        return Err(Fault::Work);
                    }
                    todo.try_reserve(ps.len()).map_err(|_| Fault::Allocation)?;
                    todo.extend(ps.iter().rev().map(|&p| Target(u, p)));
                }
                Op::Call(j) => {
                    let child = self.tree.child(u, *j)?;
                    todo.push(Target(child, self.tree.template(child).entry))
                }
            }
        }
        debug_assert_eq!(result.len(), n);
        Ok(result)
    }
    fn prepare(&self, requests: &[Target]) -> Result<Batch, Fault> {
        let mut next = buffer(requests.len())?;
        let mut yes = buffer(requests.len())?;
        let mut groups = HashMap::<Counter, Group>::new();
        groups
            .try_reserve(requests.len())
            .map_err(|_| Fault::Allocation)?;
        for (i, &Target(u, pc)) in requests.iter().enumerate() {
            let env = self.tree.env(u);
            match self.tree.template(u).ops[pc] {
                Op::Inc(n, k) => {
                    groups.entry(env.node(u, n)).or_default().inc += 1;
                    next.push(Target(u, k));
                    yes.push(Target(u, k));
                }
                Op::Dec(n, a, b) => {
                    let g = groups.entry(env.node(u, n)).or_default();
                    g.take.try_reserve(1).map_err(|_| Fault::Allocation)?;
                    g.take.push(i);
                    yes.push(Target(u, a));
                    next.push(Target(u, b));
                }
                _ => unreachable!(),
            }
        }
        let mut changes = buffer(groups.len())?;
        let mut races = buffer(groups.len())?;
        let mut dirty = self.dirty.len();
        for (x, mut g) in groups {
            let old = self.value(x);
            g.wins = usize::try_from(old).unwrap_or(usize::MAX).min(g.take.len());
            let value = old - g.wins + g.inc;
            let changed = &value != self.tree.decl(x).1;
            dirty -= usize::from(self.dirty.contains_key(&x));
            dirty += usize::from(changed);
            changes.push((x, changed.then_some(value)));
            if g.wins == g.take.len() {
                for j in g.take {
                    next[j] = yes[j]
                }
            } else if g.wins > 0 {
                races.push((x, g))
            }
        }
        if dirty > self.limits.dirty_nodes {
            return Err(Fault::DirtyNodes);
        }
        races.sort_unstable_by(|a, b| self.tree.compare(a.0, b.0));
        Ok(Batch {
            next,
            yes,
            changes,
            races,
        })
    }
    pub fn step(&mut self) -> Result<Status, Fault> {
        let n = match self.size() {
            Ok(n) => n,
            Err(status) => return Ok(status),
        };
        if self.ticks >= self.limits.ticks {
            return Err(Fault::Ticks);
        }
        if n > self.limits.flows as u128 {
            return Err(Fault::Flows);
        }
        if n > u128::from(self.limits.steps.saturating_sub(self.steps)) {
            return Err(Fault::Steps);
        }
        let requests = self.collect_requests(n as usize)?;
        let mut batch = self.prepare(&requests)?;
        self.dirty
            .try_reserve(batch.changes.len())
            .map_err(|_| Fault::Allocation)?;
        match &mut self.rng {
            Source::System => batch.arbitrate(&mut hlt_core::System)?,
            Source::Seed(r) => {
                let mut temp = *r;
                batch.arbitrate(&mut temp)?;
                *r = temp;
            }
            Source::External(r) => {
                r.pos = 0;
                r.allocation_failed = false;
                if let Err(e) = batch.arbitrate(r) {
                    return Err(if r.allocation_failed {
                        Fault::Allocation
                    } else {
                        e
                    });
                }
                r.words.clear();
                r.pos = 0;
            }
        }
        for (x, v) in batch.changes {
            if let Some(v) = v {
                self.dirty.insert(x, v);
            } else {
                self.dirty.remove(&x);
            }
        }
        self.frontier = batch.next;
        self.executed = requests;
        self.ticks += 1;
        self.steps += n as u64;
        Ok(self.status())
    }
}

impl Machine<'_> {
    pub fn reset(&mut self, seed: Option<u64>) {
        let mut source = std::mem::replace(&mut self.rng, Source::System);
        if let Some(s) = seed {
            source = Source::Seed(SplitMix64(s));
        } else if let Source::External(r) = &mut source {
            r.words.clear();
            r.pos = 0;
            r.allocation_failed = false;
        }
        let limits = self.limits;
        *self = Self::init(self.tree.p, source);
        self.limits = limits;
    }
}
