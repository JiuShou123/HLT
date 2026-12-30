use hlt_core::{Limits, Machine, Random, SplitMix64, Status, System, compile};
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

const HELP: &str = "HLT Core · static counters
hlt check FILE
hlt run FILE [--ticks N] [--steps N] [--nodes N] [--flows N] [--trace]
             [--rng system | --rng splitmix64 --seed N]

--seed N alone selects splitmix64. The default source is system.
check validates syntax and reports the entry expansion only.
Exit codes: 0 success/halt/closed pipe, 1 input or output error, 2 resource limit or allocation failure, 3 divergence, 4 random source error.";

fn number<T: FromStr>(arg: &str, it: &mut impl Iterator<Item = OsString>) -> Result<T, String> {
    it.next()
        .and_then(|s| s.to_str()?.parse().ok())
        .ok_or_else(|| format!("{arg} requires a nonnegative integer"))
}
fn run(out: &mut impl Write) -> Result<u8, Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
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
        "check" | "run" => (),
        _ => return Err(HELP.into()),
    }
    let file = PathBuf::from(args.next().ok_or(HELP)?);
    let mut limits = Limits::default();
    let mut trace = false;
    let mut seed = None;
    let mut algo = None;
    while let Some(flag) = args.next() {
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
    let mut rng: Box<dyn Random> = match (algo.as_deref(), seed) {
        (None | Some("system"), None) => Box::new(System),
        (None | Some("splitmix64"), Some(n)) => Box::new(SplitMix64(n)),
        _ => return Err("use --rng system without a seed, or --rng splitmix64 --seed N".into()),
    };
    let src = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let p = compile(&src).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut vm = Machine::new(&p);
    vm.limits = limits;
    if cmd == "check" {
        writeln!(out, "nodes={} entry={:?}", p.names().len(), vm.status())?;
        return Ok(if matches!(vm.status(), Status::Divergent { .. }) {
            3
        } else {
            0
        });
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
                    p.lines()[pc],
                    p.instructions()[pc]
                )?;
            }
        }
        match status {
            Status::Ready => (),
            Status::Halted => break (0, "halted".to_string()),
            Status::Divergent { line } => {
                break (3, format!("zero-time divergence from line {line}"));
            }
        }
    };
    writeln!(out, "{outcome} · ticks={} steps={}", vm.ticks(), vm.steps())?;
    for (name, v) in p.names().iter().zip(vm.values()) {
        writeln!(out, "{name} = {v}")?;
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
