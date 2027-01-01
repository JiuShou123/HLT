use hlt::{Check, Compiler, Layer, Limits, Machine, Mode, Status};
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    str::FromStr,
};

const HELP: &str = "HLT · synchronous counters
hlt check FILE [--core | --static | --dynamic] [--args ...] [--max-analysis N]
hlt run FILE [--core | --static | --dynamic] [--args ...] [--seed N | --rng system]
             [--ticks N] [--steps N] [--flows N] [--trace] [--each-tick] [--root-only]
             [--nodes N] [--private] [--max-dirty-nodes N] [--max-expansion-work N]
             [--max-analysis N]
hlt expand FILE [-o FILE]

Auto selects Core, Static or Dynamic (recursive file calls).
--nodes is for Core/Static. --private and --max-* are Dynamic options.
--seed N alone selects splitmix64. The default source is system.
expand writes standalone Core source. Set HLT_LIB for ~/ imports.
check inspects interface parameters unless --args supplies a concrete call.
--root-only shows only counters declared in the entry file.
--each-tick prints initial values and one snapshot per committed tick.
Values: natural numbers, HALT or parameter aliases. Omit unused arguments.
Examples: --args 3 5 HALT   or   --args X=3 Y=5 done=HALT
Exit codes: 0 success/halt/closed pipe, 1 input or output error, 2 resource limit or allocation failure, 3 divergence, 4 random source error.";

fn number<T: FromStr>(arg: &str, it: &mut impl Iterator<Item = OsString>) -> Result<T, String> {
    it.next()
        .and_then(|s| s.to_str()?.parse().ok())
        .ok_or_else(|| format!("{arg} requires a nonnegative integer"))
}
fn run(out: &mut impl Write) -> Result<u8, Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let mut supplied = None;
    let cmd = args.next().unwrap_or_else(|| "--help".into());
    match cmd.to_str().ok_or(HELP)? {
        "-h" | "--help" => {
            writeln!(out, "{HELP}")?;
            return Ok(0);
        }
        "-V" | "--version" => {
            writeln!(out, "hlt {}", env!("CARGO_PKG_VERSION"))?;
            return Ok(0);
        }
        "check" | "run" | "expand" => (),
        _ => return Err(HELP.into()),
    }
    let file = PathBuf::from(args.next().ok_or(HELP)?);
    let mut limits = Limits::default();
    let mut trace = false;
    let mut root_only = false;
    let mut each_tick = false;
    let mut seed = None;
    let mut algo = None;
    let mut compiler = Compiler::default();
    let mut nodes_set = false;
    let mut private = false;
    let mut dynamic_option = false;
    let mut output = None;
    while let Some(flag) = args.next() {
        if cmd == "expand" {
            if flag != "-o" || output.is_some() {
                return Err(HELP.into());
            }
            output = Some(PathBuf::from(args.next().ok_or("missing output path")?));
            continue;
        }
        if flag == "--args" {
            if supplied.is_some() {
                return Err("duplicate --args".into());
            }
            let mut values = Vec::new();
            while args
                .peek()
                .is_some_and(|a| !a.as_encoded_bytes().starts_with(b"--"))
            {
                values.push(
                    args.next()
                        .unwrap()
                        .into_string()
                        .map_err(|_| "expected UTF-8 arguments")?,
                );
            }
            supplied = Some(values);
            continue;
        }
        if matches!(flag.to_str(), Some("--core" | "--static" | "--dynamic")) {
            if compiler.mode != Mode::Auto {
                return Err("choose one of --core, --static, --dynamic".into());
            }
            compiler.mode = if flag == "--core" {
                Mode::Core
            } else if flag == "--static" {
                Mode::Static
            } else {
                Mode::Dynamic
            };
            continue;
        }
        if flag == "--max-analysis" {
            dynamic_option = true;
            compiler.options.max_analysis = number("--max-analysis", &mut args)?;
            continue;
        }
        if cmd == "check" {
            return Err(HELP.into());
        }
        let flag = flag.to_str().ok_or("invalid option encoding")?;
        match flag {
            "--ticks" => limits.ticks = number(flag, &mut args)?,
            "--steps" => limits.steps = number(flag, &mut args)?,
            "--flows" => limits.flows = number(flag, &mut args)?,
            "--nodes" => {
                nodes_set = true;
                limits.nodes = number(flag, &mut args)?;
            }
            "--max-dirty-nodes" => {
                dynamic_option = true;
                limits.dirty_nodes = number(flag, &mut args)?
            }
            "--max-expansion-work" => {
                dynamic_option = true;
                limits.expansion_work = number(flag, &mut args)?
            }
            "--private" => private = true,
            "--trace" => trace = true,
            "--root-only" => root_only = true,
            "--each-tick" => each_tick = true,
            "--seed" if seed.is_some() => return Err("duplicate --seed".into()),
            "--rng" if algo.is_some() => return Err("duplicate --rng".into()),
            "--seed" => seed = Some(number(flag, &mut args)?),
            "--rng" => {
                algo = Some(
                    args.next()
                        .ok_or("--rng requires a source")?
                        .into_string()
                        .map_err(|_| "invalid --rng encoding")?,
                )
            }
            _ => return Err(format!("unknown option {flag}").into()),
        }
    }
    if compiler.mode == Mode::Core && supplied.is_some() {
        return Err("--core cannot be combined with --args".into());
    }
    match (algo.as_deref(), seed) {
        (None | Some("system"), None) | (None | Some("splitmix64"), Some(_)) => (),
        _ => return Err("use --rng system without a seed, or --rng splitmix64 --seed N".into()),
    }
    if private && root_only {
        return Err("--private conflicts with --root-only".into());
    }
    if cmd == "expand" {
        let source = compiler.expand(&file)?;
        if let Some(path) = output {
            fs::File::create_new(path)?.write_all(source.as_bytes())?;
        } else {
            out.write_all(source.as_bytes())?;
            out.flush()?;
        }
        return Ok(0);
    }
    let args = if cmd == "check" {
        supplied.as_deref()
    } else {
        Some(supplied.as_deref().unwrap_or_default())
    };
    let entry = match compiler.check(&file, args) {
        Err(e @ hlt::Error::Limit(_)) => {
            writeln!(out, "{e}")?;
            return Ok(2);
        }
        result => result?,
    };
    let dynamic = entry.layer() == Layer::Dynamic;
    if dynamic && nodes_set {
        return Err("--nodes is static; use --max-dirty-nodes with Dynamic".into());
    }
    if !dynamic && (private || dynamic_option) {
        return Err("option requires Dynamic mode".into());
    }
    let p = match entry {
        Check::StaticInterface(info) => {
            writeln!(
                out,
                "Interface: {}",
                file.file_stem().unwrap_or_default().to_string_lossy()
            )?;
            writeln!(out, "Parameters: {}", info.parameters.len())?;
            for (name, kind) in info.parameters {
                writeln!(out, "  {name}  {kind:?}")?;
            }
            writeln!(out, "Private nodes: {}", info.private_nodes)?;
            return Ok(0);
        }
        Check::DynamicInterface(sigs) => {
            for sig in sigs {
                write!(out, "Interface")?;
                for (n, k) in sig.parameters {
                    write!(
                        out,
                        " {n}={}",
                        match k {
                            hlt::DynamicKind::Node => "Node",
                            hlt::DynamicKind::Operation => "Operation",
                            hlt::DynamicKind::Unused(_) => "Unconstrained",
                        }
                    )?;
                }
                writeln!(
                    out,
                    " private={} finite={}",
                    sig.private_nodes,
                    match sig.requires {
                        None => "never".into(),
                        Some(s) if s.is_empty() => "always".into(),
                        Some(s) => s.join("&"),
                    }
                )?;
            }
            return Ok(0);
        }
        Check::Program(p) => p,
    };
    let mut vm = if let Some(seed) = seed {
        p.seeded(seed)
    } else {
        p.machine()
    };
    vm.limits = limits;
    let location = |path: &std::path::Path, line: usize| {
        if path.as_os_str().is_empty() {
            line.to_string()
        } else {
            format!("{}:{line}", path.display())
        }
    };
    if cmd == "check" {
        if let Some(e) = p.flat() {
            write!(out, "nodes={} entry=", e.program.names().len())?;
        } else {
            write!(
                out,
                "templates={} root_nodes={} entry=",
                p.templates().unwrap(),
                p.root_nodes()
            )?;
        }
        if let Some((file, line)) = vm.divergence_origin() {
            if file.as_os_str().is_empty() {
                writeln!(out, "{:?}", vm.status())?;
            } else {
                writeln!(out, "Divergent at {}", location(file, line))?;
            }
            return Ok(3);
        }
        writeln!(out, "{:?}", vm.status())?;
        return Ok(0);
    }
    let mut aliases = std::collections::HashMap::<usize, Vec<&str>>::new();
    if let Some(e) = p.flat() {
        let names = if root_only {
            &e.program.aliases()[e.root.aliases.clone()]
        } else {
            e.program.aliases()
        };
        let start = if root_only { e.root.nodes.start } else { 0 };
        for (name, i) in names {
            if let Some(index) = i.checked_sub(start) {
                aliases.entry(index).or_default().push(name);
            }
        }
    }
    let report = |out: &mut dyn Write, vm: &Machine<'_>| -> io::Result<()> {
        if each_tick {
            write!(out, "tick={}", vm.ticks())?;
        }
        let sep = if each_tick { "=" } else { " = " };
        let mut row = |i: usize, name: &str, v: &hlt::BigUint| -> io::Result<()> {
            if each_tick {
                write!(out, " ")?;
            }
            write!(out, "{name}")?;
            if let Some(extra) = aliases.get(&i) {
                for a in extra {
                    write!(out, "{sep}{a}")?;
                }
            }
            write!(out, "{sep}{v}")?;
            if !each_tick {
                writeln!(out)?;
            }
            Ok(())
        };
        let nodes = if root_only { vm.roots() } else { vm.nodes() };
        for (i, (name, value)) in nodes.enumerate() {
            row(i, name, value)?;
        }
        if private {
            use std::fmt::Write as _;
            let mut label = String::new();
            for (path, n, v) in vm.private_dirty() {
                label.clear();
                label.push('[');
                for (i, j) in path.iter().enumerate() {
                    if i > 0 {
                        label.push('.');
                    }
                    write!(label, "{j}").unwrap();
                }
                write!(label, "].{n}").unwrap();
                row(usize::MAX, &label, v)?;
            }
        }
        if each_tick {
            writeln!(out)?;
        }
        Ok(())
    };
    if each_tick {
        report(out, &vm)?;
    }
    let (exit, outcome) = loop {
        let before = vm.ticks();
        let status = match vm.step() {
            Ok(s) => s,
            Err(e) => break (if e.is_random() { 4 } else { 2 }, e.to_string()),
        };
        if vm.ticks() != before {
            if trace {
                for r in vm.requests() {
                    write!(
                        out,
                        "tick={} line={} ",
                        vm.ticks(),
                        location(r.file, r.line)
                    )?;
                    if let Some(op) = r.instruction {
                        writeln!(out, "{op:?}")?;
                    } else {
                        writeln!(out, "{}", if r.inc { "INC" } else { "DEC" })?;
                    }
                }
            }
            if each_tick {
                report(out, &vm)?;
            }
        }
        match status {
            Status::Ready => (),
            Status::Halted => break (0, "halted".to_owned()),
            Status::Divergent { .. } => {
                let (file, line) = vm.divergence_origin().unwrap();
                let prefix = if dynamic { "" } else { "line " };
                break (
                    3,
                    format!("zero-time divergence from {prefix}{}", location(file, line)),
                );
            }
        }
    };
    write!(out, "{outcome} · ticks={} steps={}", vm.ticks(), vm.steps())?;
    if let Some(n) = vm.dirty_nodes() {
        write!(out, " dirty={n}")?;
    }
    writeln!(out)?;
    if !each_tick {
        report(out, &vm)?;
    }
    Ok(exit)
}
fn main() -> ExitCode {
    match run(&mut io::stdout().lock()) {
        Ok(n) => ExitCode::from(n),
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(io::stderr().lock(), "{e}");
            ExitCode::FAILURE
        }
    }
}
