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

#[test]
fn export_and_run_standalone() {
    let main = "examples/static/basic/main.hlt";
    call(&["check", main], 0);
    call(&["check", main, "--core"], 1);
    let source = call(&["expand", main], 0);
    assert!(!source.contains("USE("));
    let path = std::env::temp_dir().join(format!("hlt-flat-{}.hlt", std::process::id()));
    let path = path.to_str().unwrap();
    call(&["expand", main, "-o", path], 0);
    call(&["expand", main, "-o", path], 1);
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    assert_eq!(call(&["run", main], 0), call(&["run", path, "--core"], 0));
    assert!(call(&["run", main, "--trace"], 0).contains("add.hlt:"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn check_and_run_identify_the_same_original_divergent_entry() {
    let dir = std::env::temp_dir().join(format!("hlt-divergent-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("main.hlt");
    std::fs::write(&path, "USE(f)\nstart=f()").unwrap();
    std::fs::write(dir.join("f.hlt"), "# comment\n\nstart=\n FORK(start)").unwrap();
    for command in ["check", "run"] {
        let result = Command::new(env!("CARGO_BIN_EXE_hlt"))
            .arg(command)
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(3));
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(text.contains("f.hlt:3"), "{text}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn interface_summary_and_concrete_cli_calls() {
    let file = "examples/static/basic/add.hlt";
    let summary = call(&["check", file], 0);
    assert_eq!(
        summary,
        "Interface: add\nParameters: 3\n  X  Node\n  Y  Node\n  done  Operation\nPrivate nodes: 1\n"
    );
    let concrete = call(&["check", file, "--args", "3", "5", "HALT"], 0);
    assert_eq!(concrete, "nodes=3 entry=Ready\n");
    let output = call(&["run", file, "--args", "3", "5", "HALT", "--seed", "1"], 0);
    assert_eq!(output, "halted · ticks=17 steps=17\nX = 3\nY = 8\nT = 0\n");
    assert_eq!(
        call(
            &[
                "run",
                file,
                "--seed",
                "1",
                "--args",
                "Y=5",
                "done=HALT",
                "X=3"
            ],
            0
        ),
        output
    );
    let copy = "examples/static/basic/copy.hlt";
    assert!(call(&["check", copy], 0).contains("done  Operation\nPrivate nodes: 0"));
    let trace = call(
        &["run", copy, "--args", "X=3", "Y=5", "done=HALT", "--trace"],
        0,
    );
    assert!(trace.contains("add.hlt:") && trace.contains("X = 3\nY = 3"));
    call(&["check", file, "--core"], 1);
    call(&["run", file], 1);
}

#[test]
fn invalid_entry_arguments() {
    let file = "examples/static/basic/add.hlt";
    for values in [
        &["3", "Y=2", "HALT"][..],
        &["X=1", "X=2"],
        &["3", "5", "HALT", "4"],
        &["X=3", "Y=0", "done=print(X,HALT)"],
        &["X=1", "Y=2", "unknown=3"],
        &["Y=X", "done=HALT"],
        &["X=Y", "Y=X", "done=HALT"],
        &["X=X"],
        &["-1", "0", "HALT"],
        &["HALT", "0", "HALT"],
        &["3", "5", "0"],
        &["3", "5"],
        &["3", "5", "NEXT"],
        &["3", "--args", "5"],
        &["--core"],
        &[],
    ] {
        for cmd in ["check", "run"] {
            let mut args = vec![cmd, file, "--args"];
            args.extend_from_slice(values);
            call(&args, 1);
        }
    }
    call(&["check", "examples/transfer.hlt", "--args", "X=0"], 1);
}

#[test]
fn snapshots_follow_commits_not_individual_requests() {
    let file = "examples/race.hlt";
    let out = call(
        &[
            "run",
            file,
            "--each-tick",
            "--seed",
            "42",
            "--core",
            "--root-only",
        ],
        0,
    );
    assert_eq!(
        out,
        "tick=0 A=1 左=0 右=0\ntick=1 A=0 左=0 右=0\ntick=2 A=0 左=0 右=1\nhalted · ticks=2 steps=3\n"
    );
    let stopped = call(&["run", file, "--each-tick", "--steps", "1"], 2);
    assert_eq!(
        stopped,
        "tick=0 A=1 左=0 右=0\nstep limit · ticks=0 steps=0\n"
    );
    let divergent = call(
        &["run", "examples/diverge.hlt", "--each-tick", "--trace"],
        3,
    );
    assert!(divergent.starts_with("tick=0 A=0\ntick=1 line="));
    assert!(divergent.contains("\ntick=1 A=1\nzero-time divergence"));
}

#[test]
fn private_root_filter_composes_with_snapshots_and_arguments() {
    let file = "examples/static/basic/main.hlt";
    assert_eq!(
        call(&["run", file, "--root-only"], 0),
        "halted · ticks=88 steps=88\nA = 3\nB = 5\nC = 8\nD = 8\n"
    );
    let out = call(
        &["run", file, "--each-tick", "--root-only", "--ticks", "2"],
        2,
    );
    assert_eq!(
        out,
        "tick=0 A=3 B=5 C=0 D=0\ntick=1 A=3 B=5 C=0 D=0\ntick=2 A=2 B=5 C=0 D=0\ntick limit · ticks=2 steps=2\n"
    );
    assert_eq!(
        call(
            &[
                "run",
                "examples/static/basic/add.hlt",
                "--args",
                "3",
                "5",
                "HALT",
                "--root-only"
            ],
            0
        ),
        "halted · ticks=17 steps=17\nT = 0\n"
    );
    assert_eq!(
        call(
            &["run", "examples/static/identity/shared.hlt", "--root-only"],
            0
        ),
        "halted · ticks=1 steps=2\n"
    );
    for flag in ["--root-only", "--each-tick"] {
        call(&["check", file, flag], 1);
        call(&["expand", file, flag], 1);
    }
}

#[test]
fn reports_filter_by_declaration_and_keep_only_local_aliases() {
    let dir = std::env::temp_dir().join(format!("hlt-report-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("entry.hlt");
    std::fs::write(
        &path,
        "@(X,Y)\nUSE(f)\nhlt0_i1_A=2\nlocal=hlt0_i1_A\nexternal=Y\nstart=f(local)",
    )
    .unwrap();
    std::fs::write(
        dir.join("f.hlt"),
        "@(N)\nremote=N\nP=0\nstart=INC(remote,HALT)",
    )
    .unwrap();
    let report = call(
        &[
            "run",
            path.to_str().unwrap(),
            "--args",
            "4",
            "X",
            "--root-only",
            "--each-tick",
        ],
        0,
    );
    assert_eq!(
        report,
        "tick=0 hlt0_i1_A=local=2\ntick=1 hlt0_i1_A=local=3\nhalted · ticks=1 steps=1\n"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn core_from_pipe_works_before_static_path_resolution() {
    use std::{io::Write, process::Stdio};
    for command in ["check", "run", "expand"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hlt"))
            .args([command, "/dev/stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"start=HALT")
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success(), "{command}");
        if command == "expand" {
            assert_eq!(result.stdout, b"start=HALT");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn expand_reports_failed_final_flush() {
    use std::fs;
    let path = std::env::temp_dir().join(format!("hlt-flush-{}.hlt", std::process::id()));
    fs::write(&path, "start=HALT").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hlt"))
        .arg("expand")
        .arg(&path)
        .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
        .output()
        .unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(!output.stderr.is_empty());
}
