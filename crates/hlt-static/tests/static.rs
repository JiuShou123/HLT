use hlt_core::{Machine, SplitMix64, Status, compile};
use hlt_static::{Options, compile_file};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "hlt-static-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn put(&self, file: &str, src: &str) -> PathBuf {
        let p = self.0.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, src).unwrap();
        p
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn seeded_trace_matches_handwritten_core() {
    let dir = Project::new();
    dir.put("take.hlt", "@(N,k)\nAlias=N\nstart=DEC(Alias,k,HALT)");
    let file=dir.put("main.hlt","USE(take)\nA=1\nX,Y,Z=0\nstart=FORK(take(A,INC(X,HALT)),take(A,INC(Y,HALT)),take(A,INC(Z,HALT)))");
    let e = compile_file(&file, &Options::default()).unwrap();
    assert_eq!(e.source.lines().count(), e.origins.len());
    let flat = compile(&e.source).unwrap();
    let hand=compile("A=1\nX=0\nY=0\nZ=0\nstart=FORK(FORK(DEC(A,INC(X,HALT),HALT),DEC(A,INC(Y,HALT),HALT)),DEC(A,INC(Z,HALT),HALT))").unwrap();
    for seed in 0..128 {
        for p in [&flat, &e.program] {
            let (mut a, mut b) = (Machine::new(p), Machine::new(&hand));
            let (mut x, mut y) = (SplitMix64(seed), SplitMix64(seed));
            for _ in 0..2 {
                assert_eq!(a.step(&mut x), b.step(&mut y));
                assert_eq!(
                    (a.ticks(), a.steps(), a.values()),
                    (b.ticks(), b.steps(), b.values())
                );
            }
            assert_eq!(a.status(), Status::Halted);
        }
    }
}

#[test]
fn example_programs() {
    for (name, ticks, expected) in [
        ("identity/separate", 1, &[1u32, 1][..]),
        ("identity/shared", 1, &[2][..]),
        ("basic/main", 88, &[3, 5, 8, 8, 0, 0, 0][..]),
        ("computer/main", 771, &[2, 3, 3, 4, 0, 10, 0, 0][..]),
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../examples/static/{name}.hlt"));
        let e = compile_file(&path, &Options::default()).unwrap();
        let mut m = Machine::new(&e.program);
        for _ in 0..ticks {
            m.step(&mut SplitMix64(0)).unwrap();
        }
        assert_eq!(m.status(), Status::Halted);
        assert_eq!(m.ticks(), ticks);
        for (v, n) in m.values().iter().zip(expected) {
            assert_eq!(v, &(*n).into());
        }
        assert!(m.values().len() >= expected.len());
    }
}

#[test]
fn lexical_arguments_and_instance_reuse() {
    let dir = Project::new();
    let f = dir.put("f.hlt", "@(done)\nA=0\nstart=INC(A,done)");
    dir.put("sub/g.hlt", "USE(../f)\n@(k)\nstart=f(k)");
    let file=dir.put("main.hlt",&format!("USE({})\nUSE(~/f)\nUSE(./sub/g.hlt)\nhlt0_i1_A=0\nstart=g(f(NEXT))\nINC(hlt0_i1_A,start)",f.display()));
    let options = Options {
        library: Some(dir.0.clone()),
        ..Options::default()
    };
    let e = compile_file(&file, &options).unwrap();
    let mut m = Machine::new(&e.program);
    for _ in 0..9 {
        m.step(&mut SplitMix64(0)).unwrap();
    }
    assert_eq!(m.values(), [3u32.into(), 3u32.into(), 3u32.into()]);
    for options in [
        Options {
            max_instances: 2,
            ..options.clone()
        },
        Options {
            max_bytes: 1,
            ..options
        },
    ] {
        assert!(
            compile_file(&file, &options)
                .err()
                .unwrap()
                .contains("limit")
        );
    }
}

#[test]
fn reject_invalid_calls_before_execution() {
    let dir = Project::new();
    let file = dir.put("main.hlt", "USE(f)\nA=0\nstart=f(A)\nHALT");
    for (src, why) in [
        ("@(X)\nUSE(main)\nstart=main()", "recursive"),
        ("@(X)\nstart=INC(X,NEXT)", "following"),
        ("@(X)\nstart=X", "operation"),
        ("@(X)\nstart=FORK(X)", "operation"),
        ("@(X)\nX=0\nstart=HALT", "repeated"),
        ("@(X)", "missing start"),
        ("start=HALT", "expects"),
    ] {
        dir.put("f.hlt", src);
        let error = compile_file(&file, &Options::default()).err().unwrap();
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn directories_are_not_file_names() {
    let dir = Project::new();
    dir.put("sub.hlt", "start=HALT");
    dir.put("sub/f.hlt", "start=HALT");
    for spec in ["", ".", "./", "f/", "f/."] {
        let file = dir.put("sub/main.hlt", &format!("USE({spec})\nstart=HALT"));
        assert!(
            compile_file(&file, &Options::default()).is_err(),
            "{spec:?}"
        );
    }
}

#[test]
fn reject_oversized_import_before_utf8_decoding() {
    let dir = Project::new();
    let file = dir.put("main.hlt", "USE(f)\nstart=f()");
    fs::write(dir.0.join("f.hlt"), [0xff; 1024]).unwrap();
    let options = Options {
        max_bytes: 512,
        ..Options::default()
    };
    let message = compile_file(&file, &options).err().unwrap();
    assert!(
        message.contains("byte limit") && message.contains("f.hlt"),
        "{message}"
    );
}

#[test]
fn finite_exponential_expansion_and_exact_limits() {
    let dir = Project::new();
    // All calls count, including the children of unreferenced operations.
    for i in 0..20 {
        let child = format!("f{}", i + 1);
        dir.put(
            &format!("f{i}.hlt"),
            &format!("USE({child})\nstart=HALT\nunused=FORK({child}(),{child}())"),
        );
    }
    dir.put("f20.hlt", "start=HALT");
    let root = dir.0.join("f0.hlt");
    let options = Options {
        max_instances: 15,
        ..Options::default()
    };
    assert!(
        compile_file(&root, &options)
            .err()
            .unwrap()
            .contains("instance limit")
    );
    assert!(compile_file(&dir.0.join("f17.hlt"), &options).is_ok());
    let src = "@()\nstart=HALT";
    let file = dir.put("plain.hlt", src);
    let exact = src.len() + "start = HALT\n".len();
    for bytes in [exact - 1, exact] {
        let options = Options {
            max_instances: 1,
            max_bytes: bytes,
            ..Options::default()
        };
        assert_eq!(compile_file(&file, &options).is_ok(), bytes == exact);
    }
}

#[test]
fn short_dec_reuses_one_call_site_even_across_competing_flows() {
    let dir = Project::new();
    dir.put("f.hlt", "A=0\nstart=INC(A,HALT)");
    for (body, expected) in [
        ("DEC(X,f())", vec![0u32, 2]),
        ("DEC(X,f(),f())", vec![0, 1, 1]),
    ] {
        let path = dir.put(
            "main.hlt",
            &format!("USE(f)\nX=1\nstart=FORK(work,work)\nwork={body}"),
        );
        let e = compile_file(&path, &Options::default()).unwrap();
        let mut m = Machine::new(&e.program);
        let mut rng = SplitMix64(42);
        assert_eq!(m.step(&mut rng), Ok(Status::Ready));
        assert_eq!(m.step(&mut rng), Ok(Status::Halted));
        assert_eq!(
            m.values(),
            expected
                .into_iter()
                .map(Into::into)
                .collect::<Vec<hlt_core::BigUint>>()
        );
        assert_eq!((m.ticks(), m.steps()), (2, 4));
    }
}

#[test]
fn next_uses_the_kind_of_the_bound_parameter() {
    let dir = Project::new();
    dir.put("go.hlt", "@(P,X)\nstart=NEXT\nAlias=P\nINC(X,HALT)");
    let path = dir.put(
        "main.hlt",
        "USE(go)\nA,B=0\nstart=FORK(go(A,A),go(NEXT,A))\nINC(B,HALT)",
    );
    let e = compile_file(&path, &Options::default()).unwrap();
    let mut m = Machine::new(&e.program);
    assert_eq!(m.step(&mut SplitMix64(0)), Ok(Status::Halted));
    assert_eq!(m.values(), [1u32.into(), 1u32.into()]);
}

#[test]
fn recursion_alias_cycles_and_fork_cycles_have_distinct_diagnostics() {
    let dir = Project::new();
    let path = dir.put("main.hlt", "USE(pass)\nstart=pass(start)");
    dir.put("pass.hlt", "@(k)\nstart=k");
    let options = Options::default();
    assert!(
        compile_file(&path, &options)
            .err()
            .unwrap()
            .contains("cyclic alias")
    );
    dir.put("pass.hlt", "@(k)\nstart=FORK(k)");
    let e = compile_file(&path, &options).unwrap();
    assert!(matches!(
        Machine::new(&e.program).status(),
        Status::Divergent { .. }
    ));
    dir.put("pass.hlt", "USE(./pass.hlt)\n@(k)\nstart=pass(k)");
    assert!(
        compile_file(&path, &options)
            .err()
            .unwrap()
            .contains("recursive expansion")
    );
}

#[test]
fn imports_use_the_local_directory_and_reject_conflicts() {
    let dir = Project::new();
    dir.put("a/计算.hlt", "start=HALT");
    dir.put("b/计算.hlt", "start=HALT");
    let options = Options {
        library: None,
        ..Options::default()
    };
    for (spec, why) in [
        ("USE(a/计算)\nUSE(b/计算)", "ambiguous"),
        ("USE(~/计算)", "HLT_LIB"),
        ("USE(a/missing)", "missing"),
        ("USE(a/计算.txt)", "expected .hlt"),
    ] {
        let path = dir.put("main.hlt", &format!("{spec}\nstart=HALT"));
        assert!(compile_file(&path, &options).err().unwrap().contains(why));
    }
    let path = dir.put("main.hlt", "USE(a/计算)\nUSE(a/./计算.hlt)\nstart=计算()");
    assert!(compile_file(&path, &options).is_ok());
}

fn inspect(path: &std::path::Path) -> hlt_static::Interface {
    match hlt_static::check_file(path, &Options::default()).unwrap() {
        hlt_static::Check::Interface(info) => info,
        _ => panic!("expected an interface"),
    }
}

#[test]
fn missing_inputs_follow_forwarding_but_do_not_create_nodes() {
    use hlt_static::{Kind::*, compile_with_args};
    let dir = Project::new();
    let path = dir.put(
        "entry.hlt",
        "@(N,unused,k)\nUSE(mid)\nstart=mid(k,N,unused)",
    );
    dir.put("mid.hlt", "@(K,A,B)\nUSE(leaf)\nstart=leaf(B,A,K)");
    dir.put("leaf.hlt", "@(skip,X,done)\nstart=INC(X,done)");
    let opts = Options::default();
    assert_eq!(
        inspect(&path).parameters,
        vec![
            ("N".into(), Node),
            ("unused".into(), Unconstrained),
            ("k".into(), Operation)
        ]
    );
    let arguments = ["k=HALT".into(), "N=2".into()];
    let e = compile_with_args(&path, &opts, &arguments).unwrap();
    assert_eq!(e.program.names(), ["N"]);
    let mut m = Machine::new(&e.program);
    assert_eq!(m.step(&mut SplitMix64(0)), Ok(Status::Halted));
    assert_eq!(m.values(), [3u32.into()]);
    let supplied =
        compile_with_args(&path, &opts, &["2".into(), "8".into(), "HALT".into()]).unwrap();
    assert_eq!(supplied.program.names(), ["N", "unused"]);
    dir.put(
        "leaf.hlt",
        "@(skip,X,done)\nstart=INC(X,done)\ndead=DEC(skip,HALT)",
    );
    let error = compile_with_args(&path, &opts, &arguments).err().unwrap();
    assert!(
        error.contains("leaf.hlt:3") && error.contains("missing argument unused"),
        "{error}"
    );
    assert_eq!(inspect(&path).parameters[1].1, Node);
}

#[test]
fn standalone_alias_constraints_and_next() {
    use hlt_static::{Kind::*, check_file, compile_with_args};
    let dir = Project::new();
    let path = dir.put("entry.hlt", "@(X,K,free)\nstart=NEXT\nD=C\nC=X\nINC(D,K)");
    let opts = Options::default();
    assert_eq!(
        inspect(&path).parameters,
        vec![
            ("X".into(), Node),
            ("K".into(), Operation),
            ("free".into(), Unconstrained)
        ]
    );
    let e = compile_with_args(&path, &opts, &["4".into(), "HALT".into()]).unwrap();
    let mut m = Machine::new(&e.program);
    assert_eq!(m.step(&mut SplitMix64(0)), Ok(Status::Halted));
    assert_eq!(m.values(), [5u32.into()]);
    for invalid in [
        "@(P)\nstart=INC(P,P)",
        "@(P)\nstart=NEXT\nINC(P,",
        "@(P)\nstart=INC(P,missing)",
        "@(P)\nstart=INC(P,HALT)\nalias=P\nbad=FORK(alias)",
        "@(P)\nstart=INC(P,HALT)\nlast=NEXT\nalias=P",
        "@(P)\nstart=INC(P,HALT)\nUSE(entry)\ndead=entry(P)",
        "@(P,P)\nstart=HALT",
    ] {
        dir.put("entry.hlt", invalid);
        assert!(check_file(&path, &opts).is_err(), "{invalid}");
    }
}

#[test]
fn aliases_preserve_identity_and_never_expose_private_names() {
    use hlt_static::compile_with_args;
    let dir = Project::new();
    let path = dir.put(
        "entry.hlt",
        "@(X,Y,K,Q)\nT=0\nstart=FORK(INC(X,K),INC(Y,Q))",
    );
    for (args, expected) in [
        (["X=3", "Y=X", "K=Q", "Q=HALT"], vec![5u32, 0]),
        (["3", "X", "HALT", "K"], vec![5, 0]),
        (["3", "3", "HALT", "K"], vec![4, 4, 0]),
    ] {
        let e = compile_with_args(&path, &Options::default(), &args.map(String::from)).unwrap();
        let mut m = Machine::new(&e.program);
        assert_eq!(m.step(&mut SplitMix64(0)), Ok(Status::Halted));
        assert_eq!(
            m.values(),
            expected
                .into_iter()
                .map(Into::into)
                .collect::<Vec<hlt_core::BigUint>>()
        );
    }
    assert!(
        compile_with_args(
            &path,
            &Options::default(),
            &["3", "T", "HALT", "K"].map(String::from)
        )
        .is_err()
    );
}

#[test]
fn next_skips_inferred_node_alias_before_charging_generated_text() {
    let dir = Project::new();
    let path = dir.put(
        "entry.hlt",
        &format!(
            "@(X)\nstart=FORK({})\n{}=X\nINC(X,HALT)\n",
            ["NEXT"; 64].join(","),
            "a".repeat(256)
        ),
    );
    let options = Options {
        max_bytes: 8192,
        ..Options::default()
    };
    let hlt_static::Check::Interface(info) = hlt_static::check_file(&path, &options).unwrap()
    else {
        panic!("expected an interface")
    };
    assert_eq!(info.parameters, [("X".into(), hlt_static::Kind::Node)]);
    let tight = Options {
        max_bytes: 700,
        ..options
    };
    assert!(
        hlt_static::check_file(&path, &tight)
            .err()
            .unwrap()
            .contains("byte limit")
    );
}

#[test]
fn use_is_reserved_only_as_a_module_name() {
    let dir = Project::new();
    dir.put("USE.hlt", "@(N)\nstart=INC(N,HALT)");
    dir.put("x.hlt", "start=HALT");
    for label in ["", "p="] {
        let file = dir.put(
            "main.hlt",
            &format!("USE(USE)\nx=0\nstart=NEXT\n{label}USE(x)\nHALT"),
        );
        assert!(
            compile_file(&file, &Options::default())
                .err()
                .unwrap()
                .contains("USE is reserved")
        );
    }
    for src in ["@()\nUSE=0\nstart=INC(USE,HALT)", "USE=HALT\nstart=USE"] {
        compile_file(&dir.put("main.hlt", src), &Options::default()).unwrap();
    }
}
