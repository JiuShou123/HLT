use hlt_dynamic::{Fault, Kind, Machine, Options, Program, Status, compile, inspect};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Files(PathBuf);
impl Files {
    fn new(main: &str, modules: &[(&str, &str)]) -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let f = Self(std::env::temp_dir().join(format!(
            "hlt-d1-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        )));
        fs::create_dir(&f.0).unwrap();
        fs::write(f.main(), main).unwrap();
        for (name, body) in modules {
            fs::write(f.0.join(format!("{name}.hlt")), body).unwrap();
        }
        f
    }
    fn main(&self) -> PathBuf {
        self.0.join("main.hlt")
    }
    fn build(&self) -> Program {
        compile(&self.main(), &Options::default(), &[]).unwrap()
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run(p: &Program) -> Machine<'_> {
    let mut vm = Machine::seeded(p, 42);
    vm.limits.ticks = 1000;
    while vm.step().unwrap() == Status::Ready {
        vm.clear_cache();
    }
    vm
}
fn root(vm: &Machine<'_>) -> Vec<u32> {
    vm.roots().map(|(_, x)| x.try_into().unwrap()).collect()
}
#[test]
fn separate_shared_and_chained_sites() {
    for (entry, a, steps) in [("f(A),f(A)", 2, 4), ("p,p", 1, 3), ("p,q", 1, 3)] {
        let p = Files::new(
            &format!("USE(f)\nA=0\np=f(A)\nq=p\nstart=FORK({entry})"),
            &[("f", "@(X)\nT=1\nstart=DEC(T,INC(X,HALT),HALT)")],
        )
        .build();
        let vm = run(&p);
        assert_eq!(root(&vm), [a]);
        assert_eq!((vm.ticks(), vm.steps()), (2, steps));
    }
}
#[test]
fn revisiting_a_site_after_return_preserves_private_values() {
    let p = Files::new(
        "USE(f)\nA,N=0,2\nstart=DEC(N,work,HALT)\nwork=f(A,start)",
        &[("f", "@(X,k)\nT=1\nstart=DEC(T,INC(X,k),k)")],
    )
    .build();
    let vm = run(&p);
    assert_eq!(root(&vm), [1, 0]);
    assert_eq!(vm.private_dirty().len(), 1);
}
#[test]
fn nested_call_belongs_to_the_defining_instance() {
    let p = Files::new(
        "USE(pass)\nUSE(g)\nstart=pass(g())",
        &[
            ("pass", "@(K)\nstart=FORK(K,K)"),
            ("g", "T=0\nstart=INC(T,HALT)"),
        ],
    )
    .build();
    let vm = run(&p);
    assert_eq!(vm.private_dirty(), vec![(vec![0], "T", &2u32.into())]);
}
#[test]
fn dec_shortcut_does_not_duplicate_the_site() {
    for (body, expected) in [("DEC(X,f())", vec![2]), ("DEC(X,f(),f())", vec![1, 1])] {
        let p = Files::new(
            &format!("USE(f)\nX=1\nstart=FORK(p,p)\np={body}"),
            &[("f", "A=0\nstart=INC(A,HALT)")],
        )
        .build();
        assert_eq!(
            run(&p)
                .private_dirty()
                .iter()
                .map(|(_, _, x)| u32::try_from(*x).unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
}
#[test]
fn zero_time_cycles_and_mixed_branches_are_atomic() {
    for main in [
        "USE(main)\nstart=main()",
        "USE(f)\nstart=f()",
        "USE(id)\nstart=id(start)",
        "USE(bad)\nstart=bad(HALT)",
        "USE(main)\nA=0\nstart=FORK(INC(A,HALT),main())",
        "start=FORK(start)",
    ] {
        let p = Files::new(
            main,
            &[
                ("f", "USE(main)\nstart=main()"),
                ("id", "@(k)\nstart=k"),
                ("bad", "@(k)\nUSE(bad)\nX=0\nstart=bad(INC(X,k))"),
            ],
        )
        .build();
        let mut vm = Machine::seeded(&p, 1);
        vm.limits.ticks = 0;
        assert!(matches!(vm.step(), Ok(Status::Divergent { .. })), "{main}");
        assert_eq!((vm.ticks(), vm.dirty_nodes()), (0, 0));
    }
}
#[test]
fn lazy_actuals_and_empty_closure_cost_nothing() {
    for main in [
        "start=HALT",
        "start=FORK()",
        "start=FORK(HALT,HALT)",
        "USE(main)\nUSE(ignore)\nstart=ignore(main())",
        "USE(id)\nstart=id(id(HALT))",
        "USE(ignore)\nstart=ignore(start)",
    ] {
        let p = Files::new(
            main,
            &[("ignore", "@(k)\nstart=HALT"), ("id", "@(k)\nstart=k")],
        )
        .build();
        let mut vm = Machine::seeded(&p, 0);
        vm.limits.ticks = 0;
        vm.limits.expansion_work = 0;
        assert_eq!(vm.step(), Ok(Status::Halted));
        assert_eq!((vm.ticks(), vm.steps()), (0, 0));
    }
}
#[test]
fn divergence_after_a_tick_keeps_the_commit() {
    let p = Files::new(
        "A=0\nUSE(id)\nstart=INC(A,p)\np=id(p)",
        &[("id", "@(k)\nstart=k")],
    )
    .build();
    let vm = run(&p);
    assert_eq!(root(&vm), [1]);
    assert_eq!(vm.ticks(), 1);
    assert!(matches!(vm.status(), Status::Divergent { .. }));
}
#[test]
fn finite_exponential_fork_is_never_divergence() {
    let mut src = "A=0\np0=INC(A,HALT)\n".to_owned();
    for i in 0..200 {
        src += &format!("p{}=FORK(p{i},p{i})\n", i + 1)
    }
    let p = Files::new(&(src + "start=p200"), &[]).build();
    let mut vm = Machine::seeded(&p, 0);
    vm.limits.steps = 0;
    vm.limits.expansion_work = 0;
    vm.limits.ticks = 0;
    assert_eq!(vm.step(), Err(Fault::Ticks));
    vm.limits.ticks = 1;
    assert_eq!(vm.step(), Err(Fault::Flows));
    assert_eq!(vm.dirty_nodes(), 0);
}
#[test]
fn work_steps_and_dirty_are_checked_before_commit() {
    let p = Files::new("X=0\nstart=INC(X,DEC(X,HALT))", &[]).build();
    let mut vm = Machine::seeded(&p, 0);
    vm.limits.steps = 0;
    vm.limits.expansion_work = 0;
    assert_eq!(vm.step(), Err(Fault::Steps));
    vm.limits.steps = 2;
    assert_eq!(vm.step(), Err(Fault::Work));
    vm.limits.expansion_work = 3;
    vm.limits.dirty_nodes = 0;
    assert_eq!(vm.step(), Err(Fault::DirtyNodes));
    assert_eq!(root(&vm), [0]);
    vm.limits.dirty_nodes = 1;
    vm.step().unwrap();
    assert_eq!(vm.dirty_nodes(), 1);
    vm.limits.dirty_nodes = 0;
    assert_eq!(vm.step(), Ok(Status::Halted));
    assert_eq!(vm.dirty_nodes(), 0);
}
#[test]
fn no_entropy_is_needed_before_admission() {
    struct Never;
    impl hlt_core::Random for Never {
        fn word(&mut self) -> Result<u64, hlt_core::Fault> {
            panic!("premature RNG")
        }
    }
    for body in ["FORK(p,p)", "FORK(p,p,start)"] {
        let p = Files::new(&format!("A=1\np=DEC(A,HALT)\nstart={body}"), &[]).build();
        let mut r = Never;
        let mut vm = Machine::new(&p, &mut r);
        vm.limits.dirty_nodes = 0;
        assert!(matches!(
            vm.step(),
            Err(Fault::DirtyNodes) | Ok(Status::Divergent { .. })
        ));
    }
}
#[test]
fn failure_replays_successfully_obtained_words() {
    struct Flaky(u8);
    impl hlt_core::Random for Flaky {
        fn word(&mut self) -> Result<u64, hlt_core::Fault> {
            self.0 += 1;
            match self.0 {
                1 => Ok(0),
                2 => Err(hlt_core::Fault::Nodes),
                3 => Ok(1),
                _ => panic!("re-read cached word"),
            }
        }
    }
    let p=Files::new("A,B=1\nX,Y=0\nstart=FORK(DEC(A,INC(X,HALT),HALT),DEC(A,HALT),DEC(B,INC(Y,HALT),HALT),DEC(B,HALT))",&[]).build();
    let mut r = Flaky(0);
    let mut vm = Machine::new(&p, &mut r);
    assert_eq!(vm.step(), Err(Fault::Random));
    assert_eq!(root(&vm), [1, 1, 0, 0]);
    assert_eq!(vm.ticks(), 0);
    assert_eq!(vm.step(), Ok(Status::Ready));
    assert_eq!(vm.step(), Ok(Status::Halted));
    assert_eq!(root(&vm), [0, 0, 1, 0]);
}
#[test]
fn specializations_change_next_and_reject_invalid_aliases() {
    let files = Files::new("@(P)\nstart=NEXT\nAlias=P", &[]);
    let sigs = inspect(&files.main(), &Options::default()).unwrap();
    assert_eq!(sigs.len(), 1);
    assert_eq!(sigs[0].parameters[0].1, Kind::Operation);
    for bad in [
        "start=NEXT",
        "start=p\np=start",
        "start=HALT\nx=y\ny=x",
        "A=0\nstart=A",
        "@(k)\nk=1\nstart=HALT",
    ] {
        assert!(
            compile(&Files::new(bad, &[]).main(), &Options::default(), &[]).is_err(),
            "{bad}"
        );
    }
    let p = Files::new(
        "USE(f)\nA=0\nstart=FORK(f(A),f(HALT))",
        &[(
            "f",
            "@(P)\nUSE(f)\nstart=NEXT\nAlias=P\nX=0\nq=INC(X,f(HALT))",
        )],
    )
    .build();
    assert_eq!(p.templates(), 3);
    assert_eq!(run(&p).steps(), 1);
}
#[test]
fn cli_aliases_and_missing_transferred_inputs() {
    let f = Files::new(
        "@(X,Y,k,Z)\nUSE(skip)\nstart=FORK(INC(X,k),INC(Y,skip(Z)))",
        &[("skip", "@(x)\nstart=HALT")],
    );
    let p = compile(
        &f.main(),
        &Options::default(),
        &["Y=X".into(), "X=3".into(), "k=HALT".into()],
    )
    .unwrap();
    let vm = run(&p);
    assert_eq!(vm.external().collect::<Vec<_>>(), vec![("X", &5u32.into())]);
}
#[test]
fn deep_recursion_uses_no_native_call_stack() {
    let p = Files::new("USE(main)\nA=0\nstart=INC(A,main())", &[]).build();
    let mut vm = Machine::seeded(&p, 0);
    for _ in 0..20000 {
        assert_eq!(vm.step(), Ok(Status::Ready));
    }
    vm.clear_cache();
    assert_eq!(vm.dirty_nodes(), 20000);
}
#[test]
fn return_through_ancestor_continuations_survives_eviction() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/dynamic/main.hlt");
    let p = compile(&path, &Options::default(), &[]).unwrap();
    let mut a = Machine::seeded(&p, 3);
    let mut b = Machine::seeded(&p, 3);
    loop {
        b.clear_cache();
        let status = a.step().unwrap();
        assert_eq!(b.step(), Ok(status));
        assert_eq!(a.private_dirty(), b.private_dirty());
        assert_eq!(root(&a), root(&b));
        if status != Status::Ready {
            break;
        }
    }
    assert_eq!(a.ticks(), 17);
    assert_eq!(root(&a), [0, 4]);
    assert!(a.private_dirty().is_empty());
}

#[test]
fn rng_order_is_static_breadth_first_not_visit_order() {
    let files = Files::new(
        "USE(f)\nUSE(g)\nA,B,C=0\nstart=FORK(g(A),f(B),f(C))",
        &[
            ("g", "@(X)\nUSE(f)\nstart=f(X)"),
            (
                "f",
                "@(X)\nT=1\nstart=FORK(DEC(T,INC(X,HALT),HALT),DEC(T,HALT))",
            ),
        ],
    );
    let p = files.build();
    let flat = hlt_static::compile_file(&files.main(), &hlt_static::Options::default()).unwrap();
    for seed in 0..64 {
        let mut d = Machine::seeded(&p, seed);
        let mut s = hlt_core::Machine::new(&flat.program);
        let mut rng = hlt_core::SplitMix64(seed);
        loop {
            let status = s.step(&mut rng).unwrap();
            assert_eq!(d.step(), Ok(status));
            d.clear_cache();
            assert_eq!(
                d.roots().map(|(_, v)| v.clone()).collect::<Vec<_>>(),
                s.values()[..3]
            );
            if status != Status::Ready {
                break;
            }
        }
    }
}

#[test]
fn repeated_forwarding_and_dead_actuals() {
    let f = Files::new(
        "USE(f)\nUSE(g)\nUSE(main)\nA=0\nstart=f(INC(A, HALT),main())",
        &[
            ("f", "@(x,y)\nUSE(g)\nstart=g(y,x)"),
            ("g", "@(a,b)\nstart=FORK(b,b)"),
        ],
    );
    let p = f.build();
    let vm = run(&p);
    assert_eq!(root(&vm), [2]);
    assert_eq!(vm.steps(), 2);
}

#[test]
fn inspect_forward_alias_before_resolving_next() {
    let f = Files::new("@(P)\nstart=INC(A,NEXT)\nA=B\nB=P\nend=HALT", &[]);
    let sigs = inspect(&f.main(), &Options::default()).unwrap();
    assert_eq!(sigs.len(), 1);
    assert_eq!(sigs[0].parameters[0].1, Kind::Node);
}

#[test]
fn infer_through_forward_alias_chains_and_files() {
    let names = (0..14)
        .map(|i| format!("x{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let aliases = (0..14)
        .map(|i| format!("y{i}=z{i}\nz{i}=x{i}\n"))
        .collect::<String>();
    let calls = (0..14)
        .map(|i| format!("use_node(y{i})"))
        .collect::<Vec<_>>()
        .join(",");
    let f = Files::new(
        &format!("@({names})\nUSE(use_node)\nstart=FORK({calls})\n{aliases}"),
        &[("use_node", "@(A)\nB=A\nstart=INC(B,HALT)")],
    );
    let sigs = inspect(&f.main(), &Options::default()).unwrap();
    assert_eq!(sigs.len(), 1);
    assert!(sigs[0].parameters.iter().all(|p| p.1 == Kind::Node));
}

#[test]
fn permutations_share_wildcards_but_cannot_hide_real_uses() {
    let f = Files::new(
        "@(a,b,c,d,e,f,g,h)\nUSE(main)\nstart=HALT\none=main(b,c,d,e,f,g,h,a)\ntwo=main(b,a,c,d,e,f,g,h)",
        &[],
    );
    assert_eq!(f.build().templates(), 1);
    assert_eq!(inspect(&f.main(), &Options::default()).unwrap().len(), 1);
    let f = Files::new(
        "@(x,y)\nUSE(child)\nstart=FORK(child(x,y),child(y,x))",
        &[("child", "@(a,b)\nstart=INC(a,HALT)")],
    );
    for (arg, missing) in [("x=1", "y"), ("y=1", "x")] {
        let e = compile(&f.main(), &Options::default(), &[arg.into()])
            .err()
            .unwrap();
        assert_eq!(e.to_string(), format!("missing argument {missing}"));
    }
    let sigs = inspect(&f.main(), &Options::default()).unwrap();
    assert_eq!(sigs[0].parameters[1].1, Kind::Node);
}

#[test]
fn batch_values_are_independent_and_streamed_in_declaration_order() {
    let literal = "9".repeat(20000);
    let text = format!("X,Y={literal}\nstart=INC(X,HALT)");
    let f = Files::new(&text, &[]);
    let p = compile(
        &f.main(),
        &Options {
            max_analysis: text.len() + 10,
            ..Default::default()
        },
        &[],
    )
    .unwrap();
    let vm = run(&p);
    let mut rows = vm.roots();
    assert_eq!(
        rows.next().unwrap().1.to_string(),
        format!("1{}", "0".repeat(20000))
    );
    assert_eq!(rows.next().unwrap().1.to_string(), literal);
    let p = Files::new(
        "USE(child)\nstart=FORK(y,x)\nx=child()\ny=child()",
        &[("child", "X,Y=0\nstart=FORK(INC(Y,HALT),INC(X,HALT))")],
    )
    .build();
    let vm = run(&p);
    assert_eq!(
        vm.iter_private_dirty()
            .map(|(p, n, _)| (p[0], n))
            .collect::<Vec<_>>(),
        [(0, "X"), (0, "Y"), (1, "X"), (1, "Y")]
    );
}

#[test]
fn errors_keep_their_source() {
    let bad = Files::new(
        "@(X)\nAlias=X\nstart=INC(Alias,HALT)\noops=no_such_name",
        &[],
    );
    let msg = inspect(&bad.main(), &Options::default())
        .err()
        .unwrap()
        .to_string();
    assert!(
        msg.contains("main.hlt:4: unknown name no_such_name"),
        "{msg}"
    );
    let bad = Files::new(
        "USE(child)\nstart=child()",
        &[("child", "@(a)\n@(b)\nstart=HALT")],
    );
    let msg = compile(&bad.main(), &Options::default(), &[])
        .err()
        .unwrap()
        .to_string();
    assert_eq!(msg.matches("child.hlt").count(), 1);
    let p = Files::new(
        "USE(child)\nstart=child()",
        &[("child", "X=0\nstart=INC(X,p)\n\n\np=FORK(p)")],
    )
    .build();
    let mut vm = Machine::seeded(&p, 42);
    assert!(matches!(vm.step(), Ok(Status::Divergent { .. })));
    let (file, line) = vm.divergence_origin().unwrap();
    assert!(file.ends_with("child.hlt"));
    assert_eq!(line, 5);
}
