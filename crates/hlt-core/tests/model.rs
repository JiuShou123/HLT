use hlt_core::{Expansion, Fault, Machine, Random, SplitMix64, Status, System, compile};

#[test]
fn counter_law() {
    for n in 0u64..=8 {
        for i in 0u64..=8 {
            for d in 0u64..=8 {
                for reverse in [false, true] {
                    let mut arms = vec!["put"; i as usize];
                    arms.extend(vec!["take"; d as usize]);
                    if reverse {
                        arms.reverse()
                    }
                    let entry = arms
                        .into_iter()
                        .fold("HALT".to_owned(), |p, q| format!("FORK({p},{q})"));
                    let src = format!(
                        "A={n}\nY=0\nN=0\nstart={entry}\nput=INC(A,HALT)\ntake=DEC(A,INC(Y,HALT),INC(N,HALT))"
                    );
                    let p = compile(&src).unwrap();
                    let mut m = Machine::new(&p);
                    let mut rng = SplitMix64(13);
                    m.step(&mut rng).unwrap();
                    assert_eq!(
                        m.values(),
                        [(n.saturating_sub(d) + i).into(), 0u32.into(), 0u32.into()],
                        "{src}"
                    );
                    assert_eq!(m.steps(), i + d);
                    assert_eq!(m.step(&mut rng), Ok(Status::Halted));
                    assert_eq!(m.values()[1], n.min(d).into());
                    assert_eq!(m.values()[2], d.saturating_sub(n).into());
                    assert_eq!(
                        (m.ticks(), m.steps()),
                        (u64::from(i + d > 0) + u64::from(d > 0), i + 2 * d)
                    );
                }
            }
        }
    }
}

#[test]
fn strict_single_unit() {
    for src in [
        "USE(copy)\nstart=HALT",
        "@(X,k)\nstart=k",
        "start=main()",
        "start=f(HALT)\nf(k)=k",
        "A=ARRAY(1,0)\nstart=HALT",
        "A=DATA(1)\nstart=HALT",
        "A=0\nstart=INC(A[0],HALT)",
        "A=-1\nstart=HALT",
        "start=JMP(HALT)",
        "start=HALT\nunused=JZ(A,HALT,HALT)",
        "start=HALT\nA=KEY(x)",
        "start=NEXT",
        "start=missing",
        "start=start",
        "start=a\na=b\nb=a",
        "start=INC(A,HALT)",
        "start=0",
        "start=HALT\nstart=HALT",
        "HALT=0\nstart=HALT",
        "A=0\nstart=INC(A,HALT,HALT)",
        "start=HALT\nA=0\nA=HALT",
        "start=HALT\nX=INT(0)",
    ] {
        assert!(compile(src).is_err(), "{src}")
    }
}
#[test]
fn next_skips_nodes_comments_and_blanks() {
    let p=compile("\u{feff}start=NEXT\r\n# note\n甲=9999999999999999999999999999999999999999\n\nINC(甲,NEXT) // next\n  DEC(B,HALT)\nB=0").unwrap();
    let mut m = Machine::new(&p);
    assert_eq!(m.step(&mut System), Ok(Status::Ready));
    assert_eq!(m.values()[0].to_string(), format!("1{}", "0".repeat(40)));
    assert_eq!(m.step(&mut System), Ok(Status::Halted));
    assert_eq!((m.ticks(), m.steps()), (2, 2));
}
#[test]
fn divergence_is_local_and_precedes_flow_materialization() {
    for src in [
        "start=FORK(start,HALT)",
        "A=0\nstart=FORK(INC(A,HALT),start)",
        "start=FORK(HALT,b)\nb=FORK(start,HALT)",
    ] {
        let p = compile(src).unwrap();
        let mut m = Machine::new(&p);
        m.limits.flows = 0;
        assert!(matches!(m.step(&mut System), Ok(Status::Divergent { .. })));
        assert_eq!((m.ticks(), m.steps()), (0, 0));
    }
    let p = compile("A=0\nstart=INC(A,loop)\nloop=FORK(loop,HALT)").unwrap();
    let mut m = Machine::new(&p);
    assert_eq!(m.status(), Status::Ready);
    assert_eq!(m.step(&mut System), Ok(Status::Divergent { line: 3 }));
    assert_eq!((m.ticks(), m.steps()), (1, 1));
    assert_eq!(m.values()[0], 1u32.into());
    let p = compile("start=FORK(HALT,HALT)\nunreachable=FORK(unreachable,HALT)").unwrap();
    let mut m = Machine::new(&p);
    assert_eq!(m.step(&mut System), Ok(Status::Halted));
    assert_eq!((m.ticks(), m.steps()), (0, 0));
}
#[test]
fn exponential_finite_expansion_is_not_divergence() {
    for bottom in ["HALT", "INC(A,HALT)"] {
        let mut source = format!("A=0\nstart=p1000\np0={bottom}\n");
        for i in 0..1000 {
            source.push_str(&format!("p{}=FORK(p{i},p{i})\n", i + 1))
        }
        let p = compile(&source).unwrap();
        let mut m = Machine::new(&p);
        m.limits.flows = 32;
        if bottom == "HALT" {
            assert_eq!(m.status(), Status::Halted)
        } else {
            assert_eq!(m.step(&mut System), Err(Fault::Flows));
        }
        assert_eq!(m.ticks(), 0);
    }
}
#[test]
fn limits_preserve_tick_atomicity() {
    let p = compile("A=0\nstart=FORK(x,x)\nx=INC(A,HALT)").unwrap();
    let mut m = Machine::new(&p);
    for (field, expected) in [
        (0, Fault::Nodes),
        (1, Fault::Ticks),
        (2, Fault::Flows),
        (3, Fault::Steps),
    ] {
        m.limits = Default::default();
        match field {
            0 => m.limits.nodes = 0,
            1 => m.limits.ticks = 0,
            2 => m.limits.flows = 1,
            _ => m.limits.steps = 1,
        }
        assert_eq!(m.step(&mut System), Err(expected));
        assert_eq!(m.values()[0], 0u32.into());
        assert_eq!((m.ticks(), m.steps()), (0, 0));
    }
    m.limits.steps = 2;
    assert_eq!(m.step(&mut System), Ok(Status::Halted));
    assert_eq!(m.values()[0], 2u32.into());
}
struct Fail;
impl Random for Fail {
    fn word(&mut self) -> Result<u64, Fault> {
        Err(Fault::Random)
    }
}
#[test]
fn draws_only_for_contention() {
    let p = compile("A=0\nB=1\nstart=FORK(INC(A,HALT),FORK(x,x))\nx=DEC(B,HALT)").unwrap();
    let mut m = Machine::new(&p);
    assert_eq!(m.step(&mut Fail), Err(Fault::Random));
    assert_eq!(m.values(), [0u32.into(), 1u32.into()]);
    assert_eq!(m.status(), Status::Ready);
    assert_eq!(m.step(&mut System), Ok(Status::Halted));
    assert_eq!(m.values(), [1u32.into(), 0u32.into()]);
    let p = compile("A=2\nstart=FORK(x,x)\nx=DEC(A,HALT)").unwrap();
    assert_eq!(Machine::new(&p).step(&mut Fail), Ok(Status::Halted));
}
#[test]
fn repeatable_arbitration() {
    assert_eq!(SplitMix64(0).word().unwrap(), 0xe220a8397b1dcdaf);
    let p = compile(include_str!("../../../examples/race.hlt")).unwrap();
    for (seed, left) in [(42, 0u32), (2, 1)] {
        let mut m = Machine::new(&p);
        let mut rng = SplitMix64(seed);
        m.step(&mut rng).unwrap();
        assert_eq!(m.step(&mut rng), Ok(Status::Halted));
        assert_eq!(m.values(), [0u32.into(), left.into(), (1 - left).into()]);
    }
}

// Independent path oracle for every three-position graph over fork,
// halt and request. Four visits on one zero-time path force repetition.
#[test]
fn exhaustive_three_positions() {
    let mut ops = vec!["HALT".to_string(), "INC(X,start)".to_string()];
    for a in 0..3 {
        for b in 0..3 {
            ops.push(format!("FORK(p{a},p{b})"));
        }
    }
    fn path(g: [usize; 3], i: usize, remaining: usize) -> Expansion {
        if remaining == 0 {
            return Expansion::Divergent;
        }
        match g[i] {
            0 => Expansion::Empty,
            1 => Expansion::Requests,
            k => match (
                path(g, (k - 2) / 3, remaining - 1),
                path(g, (k - 2) % 3, remaining - 1),
            ) {
                (Expansion::Divergent, _) | (_, Expansion::Divergent) => Expansion::Divergent,
                (Expansion::Empty, Expansion::Empty) => Expansion::Empty,
                _ => Expansion::Requests,
            },
        }
    }
    for a in 0..11 {
        for b in 0..11 {
            for c in 0..11 {
                let src = format!("X=0\nstart=p0\np0={}\np1={}\np2={}", ops[a], ops[b], ops[c]);
                let p = compile(&src).unwrap();
                for i in 0..3 {
                    let pc = p.lines().iter().position(|&l| l == 3 + i).unwrap();
                    assert_eq!(p.expansions()[pc], path([a, b, c], i, 3), "{src}");
                }
            }
        }
    }
}

#[test]
fn two_sites_each_draw_their_own_winners() {
    struct Words(std::vec::IntoIter<u64>);
    impl Random for Words {
        fn word(&mut self) -> Result<u64, Fault> {
            self.0.next().ok_or(Fault::Random)
        }
    }
    let p=compile("A=1\nB=1\nX=0\nY=0\nstart=FORK(first,second)\nfirst=FORK(DEC(A,INC(X,HALT),HALT),DEC(A,HALT))\nsecond=FORK(DEC(B,INC(Y,HALT),HALT),DEC(B,HALT))").unwrap();
    for a in 0..2 {
        for b in 0..2 {
            let mut rng = Words(vec![a, b].into_iter());
            let mut vm = Machine::new(&p);
            vm.step(&mut rng).unwrap();
            assert_eq!(vm.step(&mut rng), Ok(Status::Halted));
            assert_eq!(
                vm.values(),
                [0u32.into(), 0u32.into(), (1 - a).into(), (1 - b).into()]
            );
        }
    }
}

#[test]
fn node_admission_precedes_entry_classification() {
    for (body, expected) in [
        ("HALT", Status::Halted),
        ("FORK(start,HALT)", Status::Divergent { line: 2 }),
        ("INC(A,HALT)", Status::Ready),
    ] {
        let p = compile(&format!("A=0\nstart={body}")).unwrap();
        let mut vm = Machine::new(&p);
        vm.limits.nodes = 0;
        assert_eq!(vm.status(), expected);
        assert_eq!(vm.step(&mut System), Err(Fault::Nodes));
        assert_eq!((vm.ticks(), vm.steps()), (0, 0));
        assert_eq!(vm.values()[0], 0u32.into());
        vm.limits.nodes = 1;
        assert_eq!(
            vm.step(&mut System).unwrap(),
            if expected == Status::Ready {
                Status::Halted
            } else {
                expected
            }
        );
    }
}

#[test]
fn custom_random_errors_cannot_impersonate_budget_faults() {
    struct Broken(Fault);
    impl Random for Broken {
        fn word(&mut self) -> Result<u64, Fault> {
            Err(self.0)
        }
    }
    let p = compile("A=1\nstart=FORK(x,x)\nx=DEC(A,HALT,HALT)").unwrap();
    let mut m = Machine::new(&p);
    let frontier = m.frontier().to_vec();
    for fault in [
        Fault::Nodes,
        Fault::Steps,
        Fault::Ticks,
        Fault::Flows,
        Fault::Allocation,
        Fault::Random,
    ] {
        assert_eq!(m.step(&mut Broken(fault)), Err(Fault::Random));
        assert_eq!(m.frontier(), frontier);
        assert_eq!((m.ticks(), m.steps()), (0, 0));
        assert_eq!(m.values()[0].to_string(), "1");
        assert!(m.executed().is_empty());
    }
    assert_eq!(m.step(&mut SplitMix64(42)), Ok(Status::Halted));
}

#[test]
fn preflight_counts_duplicate_continuations_and_remaining_steps() {
    let p = compile("A=0\nstart=FORK(x,x)\nx=INC(A,y)\ny=FORK(z,z)\nz=INC(A,HALT)").unwrap();
    let mut m = Machine::new(&p);
    let mut rng = SplitMix64(0);
    m.limits.steps = 5;
    assert_eq!(m.step(&mut rng), Ok(Status::Ready));
    m.limits.flows = 3;
    assert_eq!(m.step(&mut rng), Err(Fault::Flows));
    m.limits.flows = 4;
    assert_eq!(m.step(&mut rng), Err(Fault::Steps));
    assert_eq!((m.ticks(), m.steps()), (1, 2));
    assert_eq!(m.values()[0].to_string(), "2");
    m.limits.steps = 6;
    assert_eq!(m.step(&mut rng), Ok(Status::Halted));
    assert_eq!((m.ticks(), m.steps()), (2, 6));
}

#[test]
fn wide_forks_are_rejected_before_expansion() {
    let mut src = String::from("A=0\nstart=p24\np0=INC(A,HALT)\n");
    for i in 0..24 {
        src.push_str(&format!("p{}=FORK(p{i},p{i})\n", i + 1));
    }
    let p = compile(&src).unwrap();
    let mut m = Machine::new(&p);
    m.limits.flows = 1 << 24;
    for budget in [0, 1, (1 << 24) - 1] {
        m.limits.steps = budget;
        assert_eq!(m.step(&mut SplitMix64(0)), Err(Fault::Steps));
        assert_eq!((m.ticks(), m.steps()), (0, 0));
    }
}

#[test]
fn unaddressable_tick_keeps_last_commit_and_budget_priority() {
    // Each request occupies one usize. This power of two needs isize::MAX + 1 bytes.
    let depth = usize::BITS - 1 - size_of::<usize>().ilog2();
    let mut src = format!("A=0\nstart=INC(A,p{depth})\np0=INC(A,HALT)\n");
    for i in 0..depth {
        src.push_str(&format!("p{}=FORK(p{i},p{i})\n", i + 1));
    }
    let p = compile(&src).unwrap();
    let mut m = Machine::new(&p);
    let mut rng = SplitMix64(1);
    assert_eq!(m.step(&mut rng), Ok(Status::Ready));
    let frontier = m.frontier().to_vec();
    let executed = m.executed().to_vec();
    m.limits.steps = 1;
    assert_eq!(m.step(&mut rng), Err(Fault::Flows));
    m.limits.flows = 1usize << depth;
    assert_eq!(m.step(&mut rng), Err(Fault::Steps));
    m.limits.steps = u64::MAX;
    assert_eq!(m.step(&mut rng), Err(Fault::Allocation));
    assert_eq!(m.frontier(), frontier);
    assert_eq!(m.executed(), executed);
    assert_eq!((m.ticks(), m.steps()), (1, 1));
    assert_eq!(m.values()[0].to_string(), "1");
}

#[test]
fn batch_forward_alias_and_logical_next() {
    let p=compile("B=C\nstart=\n FORK(\n INC(B,NEXT), # same target\n INC(A,NEXT))\n C=A\n A,D=2,3\n USE,ARRAY,DATA,INT,MOD,JMP=0\n DEC(D,HALT)").unwrap();
    let mut m = Machine::new(&p);
    let mut rng = SplitMix64(1);
    assert_eq!(m.values().len(), 8);
    m.step(&mut rng).unwrap();
    assert_eq!(m.step(&mut rng), Ok(Status::Halted));
    assert_eq!(m.values()[..2], [4u32.into(), 1u32.into()]);
    for s in [
        "A,B=1,2,3",
        "A,B=A",
        "A,A=0",
        "X=Y\nY=X",
        "A=INC(A,HALT)",
        "NEXT=1",
        "A=1\nB=A\nINC(B,NEXT)",
    ] {
        assert!(compile(&format!("start=HALT\n{s}")).is_err(), "{s}");
    }
    assert!(compile("start=X\nX=0").is_err());
}

#[test]
fn fork_arity_and_multiplicity() {
    let p = compile("start=FORK()").unwrap();
    let mut m = Machine::new(&p);
    assert_eq!(m.step(&mut SplitMix64(0)), Ok(Status::Halted));
    assert_eq!((m.ticks(), m.steps()), (0, 0));
    let p = compile("start=FORK(start)").unwrap();
    assert!(matches!(
        Machine::new(&p).status(),
        Status::Divergent { .. }
    ));
    let arms = vec!["one"; 1024].join(",");
    let p = compile(&format!("A=0\none=FORK(INC(A,HALT))\nstart=FORK({arms})")).unwrap();
    let mut m = Machine::new(&p);
    assert_eq!(m.step(&mut SplitMix64(0)), Ok(Status::Halted));
    assert_eq!((m.ticks(), m.steps()), (1, 1024));
    assert_eq!(m.values(), [1024u32.into()]);
}

#[test]
fn shared_large_literal_initializes_independent_counters() {
    let n = "9".repeat(256);
    let src = format!("A,B,C={n}\nD,E=10,11\nstart=INC(B,HALT)");
    let p = compile(&src).unwrap();
    let mut vm = Machine::new(&p);
    assert_eq!(vm.step(&mut SplitMix64(0)), Ok(Status::Halted));
    let values = vm
        .values()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            n.clone(),
            format!("1{}", "0".repeat(256)),
            n,
            "10".into(),
            "11".into()
        ]
    );
}
