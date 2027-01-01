use std::process::Command;
fn call(args: &[&str], code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_hlt"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
    String::from_utf8([output.stdout, output.stderr].concat()).unwrap()
}

#[test]
fn auto_selects_recursive_calls_only() {
    let path = "examples/dynamic/main.hlt";
    call(&["run", path, "--static"], 1);
    call(&["expand", path], 1);
    assert_eq!(
        call(&["run", path], 0),
        call(&["run", path, "--dynamic"], 0)
    );
    assert_eq!(
        call(&["check", path], 0),
        call(&["check", path, "--dynamic"], 0)
    );
    assert_eq!(
        call(&["check", "examples/dynamic/dive.hlt"], 0),
        call(&["check", "examples/dynamic/dive.hlt", "--dynamic"], 0)
    );
    let x = call(&["run", path, "--dynamic", "--each-tick", "--private"], 0);
    assert!(x.contains("[0.0.0.0].灯=1"));
    assert!(x.contains("tick=17 深度=0 归来=4"));
    assert!(call(&["run", path, "--dynamic", "--nodes", "3"], 1).contains("--max-dirty-nodes"));
    call(&["run", path, "--core", "--dynamic"], 1);
    call(&["check", path, "--dynamic", "--max-analysis", "0"], 2);
    call(&["run", path, "--dynamic", "--max-dirty-nodes", "0"], 2);
    call(&["run", path, "--dynamic", "--max-expansion-work", "0"], 2);
}
#[test]
fn inspect_and_bind() {
    let path = "examples/dynamic/dive.hlt";
    assert!(call(&["check", path, "--dynamic"], 0).contains("N=Node R=Node done=Operation"));
    let s = call(
        &[
            "run",
            path,
            "--dynamic",
            "--args",
            "N=7",
            "R=0",
            "done=HALT",
        ],
        0,
    );
    assert!(s.contains("R = 7"));
    assert!(s.contains("ticks=29 steps=29"));
    call(&["run", path, "--dynamic", "--args", "7"], 1);
}
#[test]
fn seeded_static_compatibility() {
    for (name, ticks) in [
        ("diverge", 10),
        ("snapshot", 10),
        ("ring", 130),
        ("race", 10),
        ("transfer", 20),
        ("static/identity/shared", 5),
        ("static/identity/separate", 5),
        ("static/computer/main", 800),
        ("static/basic/main", 200),
    ] {
        let path = format!("examples/{name}.hlt");
        for seed in ["2", "42"] {
            let max = ticks.to_string();
            let mut args = vec![
                "run",
                &path,
                "--seed",
                seed,
                "--ticks",
                &max,
                "--each-tick",
                "--root-only",
            ];
            let code = match name {
                "diverge" => 3,
                "ring" => 2,
                _ => 0,
            };
            let a = call(&args, code);
            args.push("--dynamic");
            let b = call(&args, code);
            let snapshots = |s: &str| {
                s.lines()
                    .filter(|s| s.starts_with("tick="))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            assert_eq!(snapshots(&a), snapshots(&b), "{name}");
        }
    }
}

#[test]
fn birthday() {
    let x = call(
        &[
            "run",
            "examples/dynamic/birthday/main.hlt",
            "--dynamic",
            "--private",
        ],
        0,
    );
    assert!(x.contains("ticks=2027 steps=4053 dirty=2"));
    assert!(x.contains("快乐 = 2027"));
    assert!(!x.contains("灯"));
}
