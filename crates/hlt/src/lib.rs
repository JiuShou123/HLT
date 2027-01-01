//! Shared compiler and execution entry points for HLT clients.
use hlt_core as core;
pub use hlt_core::{BigUint, Fault as RandomError, Op, Random, SplitMix64, Status, System};
use hlt_dynamic as dynamic;
pub use hlt_dynamic::{Kind as DynamicKind, Options};
use hlt_static as flat;
pub use hlt_static::{Interface, Kind, Options as FileOptions};
use std::{fmt, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Auto,
    Core,
    Static,
    Dynamic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Core,
    Static,
    Dynamic,
}

#[derive(Default)]
pub struct Compiler {
    pub mode: Mode,
    pub options: dynamic::Options,
}
#[derive(Debug)]
pub enum Error {
    Input(String),
    Limit(String),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(s) | Self::Limit(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for Error {}
impl From<dynamic::Error> for Error {
    fn from(e: dynamic::Error) -> Self {
        match e {
            dynamic::Error::Limit(_) => Self::Limit(e.to_string()),
            _ => Self::Input(e.to_string()),
        }
    }
}
pub enum Check {
    Program(Box<Program>),
    StaticInterface(Interface),
    DynamicInterface(Vec<dynamic::Signature>),
}
impl Check {
    pub fn layer(&self) -> Layer {
        match self {
            Self::Program(p) => p.layer(),
            Self::StaticInterface(_) => Layer::Static,
            Self::DynamicInterface(_) => Layer::Dynamic,
        }
    }
}

enum Code {
    Flat(flat::Expansion),
    Dynamic(dynamic::Program),
}
pub struct Program {
    code: Code,
    layer: Layer,
}

pub fn compile(path: impl AsRef<Path>) -> Result<Program, Error> {
    Compiler::default().compile(path, &[])
}
pub fn check(path: impl AsRef<Path>) -> Result<Check, Error> {
    Compiler::default().check(path, None)
}
impl Compiler {
    pub fn compile(&self, path: impl AsRef<Path>, args: &[String]) -> Result<Program, Error> {
        match self.check(path, Some(args))? {
            Check::Program(p) => Ok(*p),
            _ => unreachable!("concrete entry"),
        }
    }
    /// None inspects the signature. Some binds an entry, even for zero arguments.
    pub fn check(&self, path: impl AsRef<Path>, args: Option<&[String]>) -> Result<Check, Error> {
        let path = path.as_ref();
        let opts = &self.options;
        if self.mode == Mode::Core {
            if args.is_some_and(|a| !a.is_empty()) {
                return Err(Error::Input("Core has no arguments".into()));
            }
            let source = std::fs::read_to_string(path)
                .map_err(|e| Error::Input(format!("{}: {e}", path.display())))?;
            let program = core::compile(&source)
                .map_err(|e| Error::Input(format!("{}: {e}", path.display())))?;
            let e = flat::Expansion {
                root: flat::RootLayout::all(&program),
                program,
                source,
                origins: vec![],
            };
            return Ok(Check::Program(Box::new(Program {
                layer: Layer::Core,
                code: Code::Flat(e),
            })));
        }
        if self.mode != Mode::Dynamic {
            match flat::try_entry(path, &opts.files, args) {
                Ok(flat::Check::Interface(i)) => return Ok(Check::StaticInterface(i)),
                Ok(flat::Check::Program(e)) => {
                    let layer = if self.mode == Mode::Auto && e.origins.is_empty() {
                        Layer::Core
                    } else {
                        Layer::Static
                    };
                    return Ok(Check::Program(Box::new(Program {
                        code: Code::Flat(e),
                        layer,
                    })));
                }
                Err(flat::EntryError::Recursive(_)) if self.mode == Mode::Auto => (),
                Err(e) => return Err(Error::Input(e.message())),
            }
        }
        if args.is_none() {
            let sigs = dynamic::inspect(path, opts)?;
            if !sigs.is_empty() {
                return Ok(Check::DynamicInterface(sigs));
            }
        }
        let p = dynamic::compile(path, opts, args.unwrap_or_default())?;
        Ok(Check::Program(Box::new(Program {
            code: Code::Dynamic(p),
            layer: Layer::Dynamic,
        })))
    }
    pub fn expand(&self, path: impl AsRef<Path>) -> Result<String, Error> {
        if self.mode == Mode::Dynamic {
            return Err(Error::Input("Dynamic has no static expansion".into()));
        }
        if self.mode == Mode::Core {
            return Ok(self.compile(path, &[])?.flat().unwrap().source.clone());
        }
        flat::compile_file(path.as_ref(), &self.options.files)
            .map(|e| e.source)
            .map_err(Error::Input)
    }
}

impl Program {
    pub fn layer(&self) -> Layer {
        self.layer
    }
    pub fn flat(&self) -> Option<&flat::Expansion> {
        match &self.code {
            Code::Flat(e) => Some(e),
            _ => None,
        }
    }
    pub fn root_nodes(&self) -> usize {
        match &self.code {
            Code::Flat(e) => e.root.nodes.len(),
            Code::Dynamic(p) => p.root_nodes(),
        }
    }
    pub fn templates(&self) -> Option<usize> {
        match &self.code {
            Code::Flat(_) => None,
            Code::Dynamic(p) => Some(p.templates()),
        }
    }
    pub fn machine(&self) -> Machine<'_> {
        self.start(None, None)
    }
    pub fn seeded(&self, seed: u64) -> Machine<'_> {
        self.start(Some(seed), None)
    }
    pub fn with_random<'a>(&'a self, source: &'a mut dyn Random) -> Machine<'a> {
        self.start(None, Some(source))
    }
    fn start<'a>(&'a self, seed: Option<u64>, source: Option<&'a mut dyn Random>) -> Machine<'a> {
        let engine = match &self.code {
            Code::Flat(e) => Engine::Flat(
                core::Machine::new(&e.program),
                seed.map(core::SplitMix64),
                source,
            ),
            Code::Dynamic(p) => Engine::Dynamic(match (seed, source) {
                (Some(n), _) => dynamic::Machine::seeded(p, n),
                (_, Some(r)) => dynamic::Machine::new(p, r),
                _ => dynamic::Machine::system(p),
            }),
        };
        Machine {
            program: self,
            seed,
            engine,
            limits: Limits::default(),
        }
    }
    pub fn location(&self, line: usize) -> (&Path, usize) {
        self.flat()
            .and_then(|e| e.origins.get(line.wrapping_sub(1)))
            .map_or((Path::new(""), line), |o| (&*o.file, o.line))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub ticks: u64,
    pub steps: u64,
    pub flows: usize,
    pub nodes: usize,
    pub dirty_nodes: usize,
    pub expansion_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        let d = dynamic::Limits::default();
        Self {
            ticks: d.ticks,
            steps: d.steps,
            flows: d.flows,
            nodes: usize::MAX,
            dirty_nodes: d.dirty_nodes,
            expansion_work: d.expansion_work,
        }
    }
}
#[derive(Debug)]
pub enum Fault {
    Core(core::Fault),
    Dynamic(dynamic::Fault),
}
impl Fault {
    pub fn is_random(&self) -> bool {
        matches!(
            self,
            Self::Core(core::Fault::Random) | Self::Dynamic(dynamic::Fault::Random)
        )
    }
}
impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(e) => e.fmt(f),
            Self::Dynamic(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for Fault {}

enum Engine<'a> {
    Flat(
        core::Machine<'a>,
        Option<core::SplitMix64>,
        Option<&'a mut dyn Random>,
    ),
    Dynamic(dynamic::Machine<'a>),
}
pub struct Machine<'a> {
    program: &'a Program,
    seed: Option<u64>,
    engine: Engine<'a>,
    pub limits: Limits,
}
/// Stable within a run. Flat programs index the expanded node table.
/// Dynamic owners are interned instance IDs, not call site numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeId {
    Flat(usize),
    Dynamic { owner: usize, index: usize },
}
pub struct Request<'a> {
    pub file: &'a Path,
    pub line: usize,
    pub inc: bool,
    pub id: NodeId,
    pub name: &'a str,
    pub initial: &'a BigUint,
    pub value: &'a BigUint,
    pub instruction: Option<Op>,
}
impl Machine<'_> {
    pub fn program(&self) -> &Program {
        self.program
    }
    pub fn status(&self) -> Status {
        match &self.engine {
            Engine::Flat(v, ..) => v.status(),
            Engine::Dynamic(v) => v.status(),
        }
    }
    pub fn ticks(&self) -> u64 {
        match &self.engine {
            Engine::Flat(v, ..) => v.ticks(),
            Engine::Dynamic(v) => v.ticks(),
        }
    }
    pub fn steps(&self) -> u64 {
        match &self.engine {
            Engine::Flat(v, ..) => v.steps(),
            Engine::Dynamic(v) => v.steps(),
        }
    }
    pub fn dirty_nodes(&self) -> Option<usize> {
        match &self.engine {
            Engine::Flat(..) => None,
            Engine::Dynamic(v) => Some(v.dirty_nodes()),
        }
    }
    pub fn divergence_origin(&self) -> Option<(&Path, usize)> {
        match &self.engine {
            Engine::Dynamic(v) => v.divergence_origin(),
            Engine::Flat(v, ..) => {
                if let Status::Divergent { line } = v.status() {
                    Some(self.program.location(line))
                } else {
                    None
                }
            }
        }
    }
    /// Restore initial counters and seeded RNG. External sources are caller-owned.
    pub fn reset(&mut self) {
        match &mut self.engine {
            Engine::Flat(vm, rng, _) => {
                *vm = core::Machine::new(&self.program.flat().unwrap().program);
                *rng = self.seed.map(core::SplitMix64);
            }
            Engine::Dynamic(vm) => vm.reset(self.seed),
        }
    }
    pub fn run(&mut self) -> Result<Status, Fault> {
        loop {
            let s = self.step()?;
            if s != Status::Ready {
                return Ok(s);
            }
        }
    }
    pub fn step(&mut self) -> Result<Status, Fault> {
        let l = self.limits;
        match &mut self.engine {
            Engine::Flat(vm, seed, ext) => {
                vm.limits = core::Limits {
                    ticks: l.ticks,
                    steps: l.steps,
                    flows: l.flows,
                    nodes: l.nodes,
                };
                let mut system = core::System;
                let rng: &mut dyn Random = if let Some(r) = seed {
                    r
                } else if let Some(r) = ext {
                    *r
                } else {
                    &mut system
                };
                vm.step(rng).map_err(Fault::Core)
            }
            Engine::Dynamic(vm) => {
                vm.limits = dynamic::Limits {
                    ticks: l.ticks,
                    steps: l.steps,
                    flows: l.flows,
                    dirty_nodes: l.dirty_nodes,
                    expansion_work: l.expansion_work,
                };
                vm.step().map_err(Fault::Dynamic)
            }
        }
    }
    pub fn roots(&self) -> Box<dyn Iterator<Item = (&str, &BigUint)> + '_> {
        match &self.engine {
            Engine::Flat(v, ..) => {
                let e = self.program.flat().unwrap();
                Box::new(
                    e.root
                        .nodes
                        .clone()
                        .map(|i| (e.program.names()[i].as_str(), &v.values()[i])),
                )
            }
            Engine::Dynamic(v) => Box::new(v.roots()),
        }
    }
    /// Default CLI view: all flat values, or external arguments followed by root nodes.
    pub fn nodes(&self) -> Box<dyn Iterator<Item = (&str, &BigUint)> + '_> {
        match &self.engine {
            Engine::Flat(v, ..) => Box::new(
                self.program
                    .flat()
                    .unwrap()
                    .program
                    .names()
                    .iter()
                    .map(String::as_str)
                    .zip(v.values()),
            ),
            Engine::Dynamic(v) => Box::new(v.external().chain(v.roots())),
        }
    }
    pub fn private_dirty(&self) -> Box<dyn Iterator<Item = (Vec<usize>, &str, &BigUint)> + '_> {
        match &self.engine {
            Engine::Flat(..) => Box::new(std::iter::empty()),
            Engine::Dynamic(v) => Box::new(v.iter_private_dirty()),
        }
    }
    pub fn instance_path(&self, owner: usize) -> Option<Vec<usize>> {
        match &self.engine {
            Engine::Flat(..) => None,
            Engine::Dynamic(v) => v.instance_path(owner),
        }
    }
    /// One record per committed request. The last tick remains visible on a fault.
    pub fn requests(&self) -> Box<dyn Iterator<Item = Request<'_>> + '_> {
        match &self.engine {
            Engine::Flat(v, ..) => {
                let p = &self.program.flat().unwrap().program;
                Box::new(v.executed().iter().map(move |&pc| {
                    let (file, line) = self.program.location(p.lines()[pc]);
                    let instruction = p.instructions()[pc];
                    let (i, inc) = match instruction {
                        Op::Inc(i, _) => (i, true),
                        Op::Dec(i, ..) => (i, false),
                        _ => unreachable!(),
                    };
                    Request {
                        file,
                        line,
                        inc,
                        id: NodeId::Flat(i),
                        name: &p.names()[i],
                        initial: &p.initial()[i],
                        value: &v.values()[i],
                        instruction: Some(instruction),
                    }
                }))
            }
            Engine::Dynamic(v) => Box::new(v.requests().map(|r| Request {
                file: r.file,
                line: r.line,
                inc: r.inc,
                id: NodeId::Dynamic {
                    owner: r.owner,
                    index: r.index,
                },
                name: r.name,
                initial: r.initial,
                value: r.value,
                instruction: None,
            })),
        }
    }
}
