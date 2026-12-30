use std::process::Command;
fn call(args: &[&str], code: i32) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_hlt"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "{args:?} {result:?}");
    String::from_utf8(result.stdout).unwrap()
}
#[test]
fn entry_vs_future() {
    assert!(call(&["check", "examples/diverge.hlt"], 0).contains("Ready"));
    let out = call(&["run", "examples/diverge.hlt"], 3);
    assert!(
        out.contains("zero-time divergence")
            && out.contains("ticks=1 steps=1")
            && out.contains("A = 1")
    );
}
#[test]
fn sample_outputs_and_exit_codes() {
    assert!(call(&["run", "examples/transfer.hlt"], 0).contains("ticks=7 steps=7"));
    assert!(call(&["run", "examples/snapshot.hlt"], 0).contains("Miss = 1"));
    assert!(call(&["run", "examples/ring.hlt", "--ticks", "9"], 2).contains("ticks=9"));
    assert!(call(&["run", "examples/race.hlt", "--steps", "1"], 2).contains("A = 1"));
    call(
        &["run", "examples/race.hlt", "--rng", "system", "--seed", "1"],
        1,
    );
    let out = call(&["run", "examples/race.hlt", "--seed", "42"], 0);
    assert_eq!(
        out,
        call(
            &[
                "run",
                "examples/race.hlt",
                "--rng",
                "splitmix64",
                "--seed",
                "42"
            ],
            0
        )
    );
    assert!(out.contains("右 = 1"));
}

#[test]
fn repeated_rng_or_seed_is_an_input_error() {
    for options in [
        ["--rng", "system", "--rng", "splitmix64", "--seed", "42"],
        ["--seed", "1", "--seed", "2", "--rng", "splitmix64"],
        ["--rng", "splitmix64", "--seed", "1", "--rng", "splitmix64"],
    ] {
        let mut args = vec!["run", "examples/race.hlt"];
        args.extend(options);
        call(&args, 1);
    }
}

#[test]
fn early_pipe_close_is_quiet() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let result = Command::new(env!("CARGO_BIN_EXE_hlt"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(["run", "examples/ring.hlt", "--trace", "--ticks", "100"])
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stderr.is_empty());
}

#[cfg(unix)]
#[test]
fn non_utf8_path_is_preserved() {
    use std::os::unix::ffi::OsStrExt;
    let path = std::env::temp_dir()
        .join(format!("hlt-test-{}", std::process::id()))
        .join(std::ffi::OsStr::from_bytes(b"\xff.hlt"));
    let dir = path.parent().unwrap();
    std::fs::create_dir(dir).unwrap();
    std::fs::write(&path, "A=0\nstart=INC(A,HALT)").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hlt"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(String::from_utf8(output.stdout).unwrap().contains("A = 1"));
}

#[test]
fn node_limit_applies_even_without_a_first_tick() {
    let dir = std::env::temp_dir().join(format!("hlt-nodes-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("main.hlt");
    for body in ["HALT", "FORK(start,HALT)", "INC(A,HALT)"] {
        std::fs::write(&path, format!("A=0\nstart={body}")).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_hlt"))
            .arg("run")
            .arg(&path)
            .args(["--nodes", "0"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(
            String::from_utf8(result.stdout)
                .unwrap()
                .contains("node limit")
        );
    }
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[cfg(target_pointer_width = "64")]
#[test]
fn finite_capacity_overflow_is_a_host_resource_error() {
    let dir = std::env::temp_dir().join(format!("hlt-capacity-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("wide.hlt");
    let mut src = String::from("A=0\nstart=p60\np0=INC(A,HALT)\n");
    for i in 0..60 {
        src.push_str(&format!("p{}=FORK(p{i},p{i})\n", i + 1));
    }
    std::fs::write(&path, src).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_hlt"))
        .arg("run")
        .arg(&path)
        .args(["--flows", "1152921504606846976"])
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stderr.is_empty());
    let out = String::from_utf8(result.stdout).unwrap();
    assert!(
        out.contains("host allocation failure")
            && out.contains("ticks=0 steps=0")
            && out.contains("A = 0")
    );
}
