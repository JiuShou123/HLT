use hlt_core::{Limits, Machine, Random, SplitMix64, Status, System, compile};
use hlt_static::{Expansion, Options};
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

const HELP: &str = "HLT Static · synchronous counters
hlt check FILE [--core | --args VALUE... | --args NAME=VALUE...]
hlt expand FILE [-o FILE]
hlt run FILE [--core | --args VALUE... | --args NAME=VALUE...] [--ticks N] [--steps N] [--nodes N] [--flows N] [--trace]
             [--root-only] [--each-tick]
             [--rng system | --rng splitmix64 --seed N]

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
    let mut core = false;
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
        if flag == "--core" && !core {
            core = true;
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
            "--nodes" => limits.nodes = number(flag, &mut args)?,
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
    if core && supplied.is_some() {
        return Err("--core cannot be combined with --args".into());
    }
    let options = Options::default();
    let mut rng: Box<dyn Random> = match (algo.as_deref(), seed) {
        (None | Some("system"), None) => Box::new(System),
        (None | Some("splitmix64"), Some(n)) => Box::new(SplitMix64(n)),
        _ => return Err("use --rng system without a seed, or --rng splitmix64 --seed N".into()),
    };
    let Expansion {
        program: p,
        source,
        origins,
        root,
    } = if core {
        let source = fs::read_to_string(&file)?;
        let program = compile(&source).map_err(|e| format!("{}: {e}", file.display()))?;
        Expansion {
            root: hlt_static::RootLayout::all(&program),
            program,
            source,
            origins: vec![],
        }
    } else if cmd == "expand" {
        hlt_static::compile_file(&file, &options)?
    } else if cmd == "check" && supplied.is_none() {
        match hlt_static::check_file(&file, &options)? {
            hlt_static::Check::Program(e) => e,
            hlt_static::Check::Interface(info) => {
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
        }
    } else {
        hlt_static::compile_with_args(&file, &options, supplied.as_deref().unwrap_or_default())?
    };
    if cmd == "expand" {
        if let Some(path) = output {
            fs::File::create_new(path)?.write_all(source.as_bytes())?;
        } else {
            out.write_all(source.as_bytes())?;
            out.flush()?;
        }
        return Ok(0);
    }
    drop(source);
    let location = |line: usize| match line.checked_sub(1).and_then(|i| origins.get(i)) {
        Some(origin) => format!("{}:{}", origin.file.display(), origin.line),
        None => line.to_string(),
    };
    let mut vm = Machine::new(&p);
    vm.limits = limits;
    if cmd == "check" {
        let status = vm.status();
        write!(out, "nodes={} entry=", p.names().len())?;
        match status {
            Status::Divergent { line } if !origins.is_empty() => {
                writeln!(out, "Divergent at {}", location(line))?
            }
            _ => writeln!(out, "{status:?}")?,
        }
        return Ok(if matches!(status, Status::Divergent { .. }) {
            3
        } else {
            0
        });
    }
    let nodes = if root_only {
        root.nodes
    } else {
        0..p.names().len()
    };
    let visible_aliases = if root_only {
        &p.aliases()[root.aliases]
    } else {
        p.aliases()
    };
    let mut aliases = std::collections::HashMap::<usize, Vec<&str>>::new();
    for (alias, id) in visible_aliases {
        aliases.entry(*id).or_default().push(alias);
    }
    // Stream snapshots directly. Memory usage is independent of tick count.
    let report = |out: &mut dyn Write, vm: &Machine<'_>| -> io::Result<()> {
        if each_tick {
            write!(out, "tick={}", vm.ticks())?;
        }
        let sep = if each_tick { "=" } else { " = " };
        for id in nodes.clone() {
            if each_tick {
                write!(out, " ")?;
            }
            write!(out, "{}", p.names()[id])?;
            if let Some(extra) = aliases.get(&id) {
                for a in extra {
                    write!(out, "{sep}{a}")?;
                }
            }
            write!(out, "{sep}{}", vm.values()[id])?;
            if !each_tick {
                writeln!(out)?;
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
        let status = match vm.step(&mut *rng) {
            Ok(status) => status,
            Err(e) => {
                break (
                    if e == hlt_core::Fault::Random { 4 } else { 2 },
                    e.to_string(),
                );
            }
        };
        if trace && vm.ticks() != before {
            for &pc in vm.executed() {
                writeln!(
                    out,
                    "tick={} line={} {:?}",
                    vm.ticks(),
                    location(p.lines()[pc]),
                    p.instructions()[pc]
                )?;
            }
        }
        if each_tick && vm.ticks() != before {
            report(out, &vm)?;
        }
        match status {
            Status::Ready => (),
            Status::Halted => break (0, "halted".to_string()),
            Status::Divergent { line } => {
                break (
                    3,
                    format!("zero-time divergence from line {}", location(line)),
                );
            }
        }
    };
    writeln!(out, "{outcome} · ticks={} steps={}", vm.ticks(), vm.steps())?;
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
