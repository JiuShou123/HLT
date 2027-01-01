//! Static file expansion. Every occurrence gets a private namespace, never a
//! runtime frame. The resulting text is compiled and executed by hlt-core.
mod entry;
use entry::{Inputs, Mode};
pub use entry::{Interface, Kind};
use hlt_core::{
    Program,
    syntax::{self, Expr},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Debug)]
pub struct Origin {
    pub file: Rc<Path>,
    pub line: usize,
}

pub struct Expansion {
    pub source: String,
    pub program: Program,
    /// One entry per emitted line (zero-based). Core line numbers start at 1.
    pub origins: Vec<Origin>,
    pub root: Box<RootLayout>,
}

pub struct RootLayout {
    /// Root declarations follow entry inputs and precede all child instances.
    pub nodes: std::ops::Range<usize>,
    /// Root-local aliases in Program::aliases(), excluding argument aliases.
    pub aliases: std::ops::Range<usize>,
}

impl RootLayout {
    pub fn all(program: &Program) -> Box<Self> {
        Box::new(Self {
            nodes: 0..program.names().len(),
            aliases: 0..program.aliases().len(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub library: Option<PathBuf>,
    pub max_instances: usize,
    pub max_bytes: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            library: std::env::var_os("HLT_LIB").map(Into::into),
            max_instances: 16384,
            max_bytes: 32 << 20,
        }
    }
}

#[derive(Clone)]
struct Binding {
    text: String,
    node: bool,
    parameter: Option<usize>,
}
impl Binding {
    fn op(text: String) -> Self {
        Self {
            text,
            node: false,
            parameter: None,
        }
    }
}

struct Instance {
    file: Rc<Path>,
    prefix: String,
    actuals: Vec<Binding>,
    // Only the lexical expansion ancestry matters, not the caller's continuations.
    parent: Option<usize>,
    site: Option<Origin>,
}
struct Builder<'a> {
    recursive: bool,
    options: &'a Options,
    mode: Mode<'a>,
    inputs: Inputs,
    files: HashMap<Rc<Path>, Rc<String>>,
    queue: VecDeque<Instance>,
    ancestry: Vec<(Rc<Path>, Option<usize>)>,
    namespace: String,
    output: String,
    origins: Vec<Origin>,
    bytes: usize,
    root_nodes: std::ops::Range<usize>,
    root_aliases: std::ops::Range<usize>,
}

fn located(origin: &Origin, msg: impl std::fmt::Display) -> String {
    format!("{}:{}: {msg}", origin.file.display(), origin.line)
}

fn directive<'a>(text: &'a str, keyword: &str) -> Option<&'a str> {
    text.strip_prefix(keyword)?
        .trim_start()
        .strip_prefix('(')?
        .strip_suffix(')')
        .map(str::trim)
}

fn resolve(base: &Path, spec: &str, options: &Options) -> Result<(String, Rc<Path>), String> {
    // Path normalizes a final slash or ".". Appending the extension then
    // silently changes the directory name (even the caller's parent).
    if matches!(
        spec.rsplit(std::path::is_separator).next(),
        Some("" | "." | "..")
    ) {
        return Err(format!("expected a file name in USE({spec})"));
    }
    let mut path = if let Some(rest) = spec.strip_prefix("~/") {
        options
            .library
            .as_ref()
            .ok_or("set HLT_LIB for ~/ imports")?
            .join(rest)
    } else {
        base.parent().unwrap().join(spec)
    };
    if path.extension().is_none() {
        path.set_extension("hlt");
    }
    let name = path
        .file_stem()
        .and_then(|n| n.to_str())
        .filter(|n| syntax::identifier(n))
        .ok_or_else(|| format!("invalid module name {spec}"))?
        .to_string();
    if name == "USE" {
        return Err("USE is reserved for imports and cannot be a module name".into());
    }
    if !path.is_file() || path.extension().is_none_or(|ext| ext != "hlt") {
        return Err(format!("expected .hlt file: {}", path.display()));
    }
    Ok((name, path.canonicalize().map_err(|e| e.to_string())?.into()))
}

fn read_import(path: &Path, remaining: usize) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let limit = remaining as u64;
    if file.metadata().map_err(|e| e.to_string())?.len() > limit {
        return Err("static expansion byte limit exceeded".into());
    }
    // Also bound the actual read if the file grows after metadata().
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > remaining {
        return Err("static expansion byte limit exceeded".into());
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

struct Scope {
    index: usize,
    imports: HashMap<String, Rc<Path>>,
    symbols: HashMap<String, Binding>,
    next: Option<String>,
    origin: Origin,
}

fn operand_kind(id: &str, index: usize) -> Kind {
    if index == 0 && id != "FORK" {
        Kind::Node
    } else {
        Kind::Operation
    }
}

impl Builder<'_> {
    fn charge(&mut self, n: usize) -> Result<(), String> {
        self.bytes = self
            .bytes
            .checked_add(n)
            .filter(|&v| v <= self.options.max_bytes)
            .ok_or("static expansion byte limit exceeded")?;
        Ok(())
    }
    fn emit(&mut self, origin: &Origin, name: &str, body: &str) -> Result<(), String> {
        self.charge(name.len() + body.len() + 4)?;
        self.output.push_str(name);
        self.output.push_str(" = ");
        self.output.push_str(body);
        self.output.push('\n');
        self.origins.push(origin.clone());
        Ok(())
    }

    fn enqueue(
        &mut self,
        scope: &Scope,
        file: &Rc<Path>,
        args: Vec<Binding>,
    ) -> Result<Binding, String> {
        let mut parent = Some(scope.index);
        while let Some(i) = parent {
            let (ancestor, prev) = &self.ancestry[i];
            if ancestor == file {
                self.recursive = true;
                return Err(format!("recursive expansion of {}", file.display()));
            }
            parent = *prev;
        }
        let id = self.ancestry.len() + self.queue.len();
        if id >= self.options.max_instances {
            return Err("static instance limit exceeded".into());
        }
        let prefix = format!("{}i{id}_", self.namespace);
        let target = Binding::op(format!("{prefix}start"));
        self.queue.push_back(Instance {
            file: file.clone(),
            prefix,
            actuals: args,
            parent: Some(scope.index),
            site: Some(scope.origin.clone()),
        });
        Ok(target)
    }

    // Infer only parameter constraints. NEXT always denotes an operation,
    // but its concrete target depends on which aliases turn out to be nodes.
    fn infer(&mut self, scope: &Scope, expr: &Expr<'_>) -> Result<Binding, String> {
        let op = || Binding::op(String::new());
        match expr {
            Expr::Ref("HALT" | "NEXT") => Ok(op()),
            Expr::Ref(id) => {
                let b = scope
                    .symbols
                    .get(*id)
                    .ok_or_else(|| format!("unknown name {id}"))?;
                Ok(Binding {
                    node: b.node,
                    parameter: b.parameter,
                    text: String::new(),
                })
            }
            Expr::Call(id, args) => {
                if let Some(file) = scope.imports.get(*id) {
                    let bound = args
                        .iter()
                        .map(|a| self.infer(scope, a))
                        .collect::<Result<_, _>>()?;
                    return self.enqueue(scope, file, bound);
                }
                for (i, arg) in args.iter().enumerate() {
                    let value = self.infer(scope, arg)?;
                    self.inputs.require(&value, operand_kind(id, i))?;
                }
                Ok(op())
            }
        }
    }

    // Resolve NEXT and nested arguments in the caller, before binding formals.
    fn bind(&mut self, scope: &Scope, expr: &Expr<'_>, argument: bool) -> Result<Binding, String> {
        let (id, args) = match expr {
            Expr::Ref("HALT") => return Ok(Binding::op("HALT".into())),
            Expr::Ref("NEXT") => {
                return scope
                    .next
                    .clone()
                    .map(Binding::op)
                    .ok_or("NEXT has no following operation".into());
            }
            Expr::Ref(id) => {
                return scope
                    .symbols
                    .get(*id)
                    .cloned()
                    .ok_or_else(|| format!("unknown name {id}"));
            }
            Expr::Call(id, args) => (*id, args),
        };
        let mut bound = Vec::with_capacity(args.len());
        for a in args {
            let value = self.bind(scope, a, true)?;
            self.charge(value.text.len())?;
            bound.push(value);
        }
        if let Some(file) = scope.imports.get(id) {
            return self.enqueue(scope, file, bound);
        }
        if !matches!(id, "INC" | "DEC" | "FORK") {
            return Err(format!("unknown call {id}, expected USE({id})"));
        }
        for (index, arg) in bound.iter().enumerate() {
            self.inputs.require(arg, operand_kind(id, index))?;
        }
        // Hoist each operation once. Passing it twice shares a control target,
        // including when that operation itself contains a file expansion.
        let label = format!("{}op{}", self.namespace, self.origins.len());
        let body = format!(
            "{id}({})",
            bound
                .into_iter()
                .map(|v| v.text)
                .collect::<Vec<_>>()
                .join(", ")
        );
        if !argument {
            return Ok(Binding::op(body));
        }
        self.emit(&scope.origin, &label, &body)?;
        Ok(Binding::op(label))
    }

    fn expand(&mut self, instance: Instance) -> Result<(), String> {
        let Instance {
            file,
            prefix,
            actuals,
            parent,
            site,
        } = instance;
        let index = self.ancestry.len();
        self.ancestry.push((file.clone(), parent));
        let src = if let Some(s) = self.files.get(&file) {
            s.clone()
        } else {
            let text = Rc::new(
                read_import(&file, self.options.max_bytes - self.bytes)
                    .map_err(|e| format!("{}: {e}", file.display()))?,
            );
            self.files.insert(file.clone(), text.clone());
            text
        };
        self.charge(src.len())
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let at = |line| Origin {
            file: file.clone(),
            line,
        };
        let Module {
            lines,
            imports,
            params,
            header,
        } = parse_module(&file, &src, self.options)?;
        let actuals = if index == 0 {
            self.root_inputs(&params, &header)?
        } else {
            actuals
        };
        if params.len() != actuals.len() {
            return Err(located(
                &site.unwrap_or_else(|| at(1)),
                format!(
                    "{} expects {} arguments, got {}",
                    file.display(),
                    params.len(),
                    actuals.len()
                ),
            ));
        }
        let decls = syntax::declarations(&lines).map_err(|e| located(&at(e.line), e.message))?;
        let mut symbols: HashMap<_, _> = params.into_iter().zip(actuals).collect();
        let external = symbols
            .iter()
            .filter(|(_, v)| v.node)
            .enumerate()
            .map(|(i, (n, _))| (n.as_str(), i))
            .collect();
        let nodes =
            syntax::node_bindings(&decls, external).map_err(|e| located(&at(e.line), e.message))?;
        let symbolic = if self.inputs.symbolic {
            entry::alias_parameters(&decls, &symbols)
        } else {
            HashMap::new()
        };
        // Choose a namespace absent from the root; nested names always carry
        // an instance prefix and cannot collide with generated labels.
        if index == 0 {
            let roots: HashSet<_> = decls
                .iter()
                .filter_map(|d| d.name)
                .chain(symbols.keys().map(String::as_str))
                .map(|n| n.split('_').next().unwrap())
                .collect();
            self.namespace = (0..)
                .map(|i| format!("hlt{i}"))
                .find(|s| !roots.contains(s.as_str()))
                .unwrap()
                + "_";
        }
        let mut names = Vec::new();
        let mut locals = Vec::new();
        for (i, d) in decls.iter().enumerate() {
            let name = if let Some(n) = d.name {
                if symbols.contains_key(n) {
                    return Err(located(&at(d.line), format!("parameter redeclared: {n}")));
                }
                let b = Binding {
                    text: format!("{prefix}{n}"),
                    node: nodes.contains_key(n),
                    parameter: symbolic.get(n).copied(),
                };
                locals.push((n.to_owned(), b.clone()));
                b
            } else {
                Binding::op(format!("{}anon{index}_{i}", self.namespace))
            };
            names.push(name);
        }
        symbols.extend(locals);
        if !symbols.contains_key("start") {
            return Err(located(&at(1), "missing start"));
        }
        if index == 0 {
            let private = decls.iter().filter(|d| syntax::natural(d.body)).count();
            let aliases = names.iter().filter(|b| b.node).count() - private;
            self.inputs.private_nodes = private;
            self.root_nodes.end = self.root_nodes.start + private;
            self.root_aliases.end = self.root_aliases.start + aliases;
        }
        let mut scope = Scope {
            index,
            imports,
            symbols,
            next: None,
            origin: at(1),
        };
        if self.inputs.symbolic {
            for d in decls.iter().filter(|d| !syntax::natural(d.body)) {
                scope.origin = at(d.line);
                let binding = syntax::expression(d.body)
                    .and_then(|e| self.infer(&scope, &e))
                    .map_err(|e| located(&scope.origin, e))?;
                if d.name == Some("start") {
                    self.inputs
                        .require(&binding, Kind::Operation)
                        .map_err(|e| located(&scope.origin, e))?;
                }
            }
            return Ok(());
        }
        let mut ops = names.iter().filter(|b| !b.node).peekable();
        for (d, lhs) in decls.iter().zip(&names) {
            scope.origin = at(d.line);
            if !lhs.node {
                ops.next();
                scope.next = ops.peek().map(|v| v.text.clone());
            }
            let result = if syntax::natural(d.body) {
                self.emit(&scope.origin, &lhs.text, d.body)
            } else {
                syntax::expression(d.body)
                    .and_then(|e| self.bind(&scope, &e, false))
                    .and_then(|rhs| {
                        self.inputs.require(&rhs, Kind::Operation)?;
                        self.emit(&scope.origin, &lhs.text, &rhs.text)
                    })
            };
            result.map_err(|e| located(&scope.origin, e))?;
        }
        Ok(())
    }
}

/// Compile a closed file, including the strict entry used by expand.
pub fn compile_file(path: &Path, options: &Options) -> Result<Expansion, String> {
    compile_entry(path, options, Mode::Root)
        .map_err(EntryError::message)
        .map(|(e, _)| e)
}

/// Supply positional or named values to the entry only. Ordinary calls
/// inside the project still have exact arity.
pub fn compile_with_args(
    path: &Path,
    options: &Options,
    args: &[String],
) -> Result<Expansion, String> {
    compile_entry(path, options, Mode::Arguments(args))
        .map_err(EntryError::message)
        .map(|(e, _)| e)
}

pub enum Check {
    Program(Expansion),
    Interface(Interface),
}

/// Inspect open interfaces without executing or reporting a synthetic state.
pub fn check_file(path: &Path, options: &Options) -> Result<Check, String> {
    let (e, info) = compile_entry(path, options, Mode::Inspect).map_err(EntryError::message)?;
    Ok(match info {
        Some(i) => Check::Interface(i),
        None => Check::Program(e),
    })
}

/// Only lexical re-entry of an ancestor permits Dynamic routing.
#[derive(Debug)]
pub enum EntryError {
    Recursive(String),
    Invalid(String),
}
impl EntryError {
    pub fn message(self) -> String {
        match self {
            Self::Recursive(s) | Self::Invalid(s) => s,
        }
    }
}
impl From<String> for EntryError {
    fn from(s: String) -> Self {
        Self::Invalid(s)
    }
}

/// None inspects an open interface. Some binds one concrete entry.
pub fn try_entry(
    path: &Path,
    options: &Options,
    args: Option<&[String]>,
) -> Result<Check, EntryError> {
    let (exp, info) = compile_entry(path, options, args.map_or(Mode::Inspect, Mode::Arguments))?;
    Ok(match info {
        Some(i) => Check::Interface(i),
        None => Check::Program(exp),
    })
}

pub fn canonical_entry(path: &Path) -> Result<Rc<Path>, String> {
    let file: Rc<Path> = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into();
    Ok(file)
}

fn compile_entry(
    path: &Path,
    options: &Options,
    mode: Mode<'_>,
) -> Result<(Expansion, Option<Interface>), EntryError> {
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Preserve Core diagnostics, trace positions and memory use for a plain file.
    if !source.lines().any(|l| {
        let text = l.trim_start_matches('\u{feff}').trim_start();
        text.starts_with('@')
            || text
                .strip_prefix("USE")
                .is_some_and(|s| s.trim_start().starts_with('('))
    }) {
        if matches!(mode,Mode::Arguments(args) if !args.is_empty()) {
            return Err("file has no interface parameters".to_owned().into());
        }
        let program = hlt_core::compile(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok((
            Expansion {
                root: RootLayout::all(&program),
                source,
                program,
                origins: vec![],
            },
            None,
        ));
    }
    let file = canonical_entry(path)?;
    let files = HashMap::from([(file.clone(), source.into())]);
    let b = build(file.clone(), options, mode, files)?;
    // During inference an alias of a symbolic parameter can have either
    // kind. Rebind with the inferred kinds before resolving NEXT for real.
    if b.inputs.symbolic && !b.inputs.parameters.is_empty() {
        let info = Interface {
            parameters: b.inputs.parameters,
            private_nodes: b.inputs.private_nodes,
        };
        let args: Vec<_> = info
            .parameters
            .iter()
            .map(|(_, kind)| {
                if *kind == Kind::Node {
                    "0".to_string()
                } else {
                    "HALT".to_string()
                }
            })
            .collect();
        let b = build(file, options, Mode::Arguments(&args), b.files)?;
        let e = finish(b)?;
        return Ok((e, Some(info)));
    }
    Ok((finish(b)?, None))
}

fn build<'a>(
    file: Rc<Path>,
    options: &'a Options,
    mode: Mode<'a>,
    files: HashMap<Rc<Path>, Rc<String>>,
) -> Result<Builder<'a>, EntryError> {
    let mut b = Builder {
        recursive: false,
        mode,
        inputs: Inputs::default(),
        options,
        files,
        queue: VecDeque::new(),
        ancestry: vec![],
        namespace: String::new(),
        output: String::new(),
        origins: vec![],
        bytes: 0,
        root_nodes: 0..0,
        root_aliases: 0..0,
    };
    if options.max_instances == 0 {
        return Err("static instance limit exceeded".to_string().into());
    }
    b.queue.push_back(Instance {
        file: file.clone(),
        prefix: String::new(),
        actuals: vec![],
        parent: None,
        site: None,
    });
    while let Some(instance) = b.queue.pop_front() {
        if let Err(e) = b.expand(instance) {
            return Err(if b.recursive {
                EntryError::Recursive(e)
            } else {
                EntryError::Invalid(e)
            });
        }
    }
    Ok(b)
}

fn finish(b: Builder<'_>) -> Result<Expansion, String> {
    let program =
        hlt_core::compile(&b.output).map_err(|e| located(&b.origins[e.line - 1], e.message))?;
    Ok(Expansion {
        source: b.output,
        program,
        origins: b.origins,
        root: Box::new(RootLayout {
            nodes: b.root_nodes,
            aliases: b.root_aliases,
        }),
    })
}

/// Shared file directives. The two compilers differ in when calls are instantiated.
pub struct Module<'a> {
    pub lines: Vec<syntax::Line<'a>>,
    pub params: Vec<String>,
    pub imports: HashMap<String, Rc<Path>>,
    pub header: Origin,
}
pub use entry::values as argument_values;

pub fn parse_module<'a>(
    file: &Rc<Path>,
    src: &'a str,
    options: &Options,
) -> Result<Module<'a>, String> {
    let at = |line| Origin {
        file: file.clone(),
        line,
    };
    let mut lines = syntax::lines(src).map_err(|e| located(&at(e.line), e.message))?;
    let mut imports = HashMap::new();
    let mut params = None;
    let mut header = at(1);
    for line in &mut lines {
        let loc = at(line.number);
        if let Some(spec) = directive(&line.text, "USE") {
            let (name, path) = resolve(file, spec, options).map_err(|e| located(&loc, e))?;
            if let Some(old) = imports.insert(name.clone(), path.clone())
                && old != path
            {
                return Err(located(&loc, format!("ambiguous import {name}")));
            }
        } else if let Some(list) = directive(&line.text, "@") {
            if params.is_some() {
                return Err(located(&loc, "repeated interface declaration"));
            }
            let mut names = Vec::new();
            let mut unique = HashSet::new();
            if !list.is_empty() {
                for id in list.split(',').map(str::trim) {
                    if !syntax::identifier(id) || id == "start" || !unique.insert(id) {
                        return Err(located(
                            &loc,
                            format!("invalid or duplicate parameter {id}"),
                        ));
                    }
                    names.push(id.to_owned());
                }
            }
            params = Some(names);
            header = loc;
        } else {
            continue;
        }
        line.text = "".into();
    }
    lines.retain(|l| !l.text.is_empty());
    let params = params.unwrap_or_default();

    Ok(Module {
        lines,
        params,
        imports,
        header,
    })
}
pub fn read_module(path: &Path, remaining: usize) -> Result<String, String> {
    read_import(path, remaining)
}
