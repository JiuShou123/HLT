//! Compare a subset-enumerating specification with every accepted choice
//! sequence of the VM for small contests. No statistical thresholds.
use hlt_core::{Fault, Machine, Random, SplitMix64, Status, compile};

struct Choices<'a>(&'a [u64]);
impl Random for Choices<'_> {
    fn word(&mut self) -> Result<u64, Fault> {
        let (&x, rest) = self.0.split_first().ok_or(Fault::Random)?;
        self.0 = rest;
        Ok(x)
    }
}

// Each digit of the mixed-radix index chooses one of m possible offsets.
// m+offset is always above the rejection threshold. Each trace has equal mass.
fn trace(mut index: usize, d: usize, s: usize, words: &mut Vec<u64>) {
    if s == d {
        return;
    }
    for m in (d - s + 1..=d).rev() {
        words.push((m + index % m) as u64);
        index /= m;
    }
    assert_eq!(index, 0);
}
fn count(d: usize, s: usize) -> usize {
    if s == d { 1 } else { (d - s + 1..=d).product() }
}

#[test]
fn exact_one_tick_distribution() {
    let mut programs = 0;
    let mut trials = 0;
    for d in 1..=5usize {
        for pattern in 0..4usize.pow(d as u32) {
            // Each request independently specifies a yes and a no target.
            // Target 0 is X, 1 is Y. Repeating a label repeats the same PC.
            let kinds: Vec<_> = (0..d).map(|j| (pattern >> (2 * j)) & 3).collect();
            let go = kinds
                .iter()
                .fold("HALT".to_string(), |e, k| format!("FORK(r{k},{e})"));
            for n in 0..=d + 1 {
                let s = n.min(d);
                let mut oracle = vec![0usize; d + 1];
                // Run every legal winner subset directly, with no shuffled list.
                for mask in 0..1usize << d {
                    if mask.count_ones() as usize != s {
                        continue;
                    }
                    let y: usize = kinds
                        .iter()
                        .enumerate()
                        .map(|(j, k)| (k >> ((mask >> j) & 1)) & 1)
                        .sum();
                    oracle[y] += 1;
                }
                let unique = s == 0
                    || s == d
                    || kinds.iter().all(|k| {
                        (k >> 1) as i8 - (k & 1) as i8
                            == (kinds[0] >> 1) as i8 - (kinds[0] & 1) as i8
                    });
                assert_eq!(unique, oracle.iter().filter(|&&x| x != 0).count() == 1);

                let src = format!(
                    "A={n}\nX=0\nY=0\nstart=FORK(INC(A,HALT),{go})\nr0=DEC(A,x,x)\nr1=DEC(A,x,y)\nr2=DEC(A,y,x)\nr3=DEC(A,y,y)\nx=INC(X,HALT)\ny=INC(Y,HALT)"
                );
                let p = compile(&src).unwrap();
                let mut outcomes = vec![0usize; d + 1];
                let traces = count(d, s);
                let total: usize = oracle.iter().sum();
                let mut words = Vec::new();
                for index in 0..traces {
                    words.clear();
                    trace(index, d, s, &mut words);
                    let mut rng = Choices(&words);
                    let mut vm = Machine::new(&p);
                    assert_eq!(vm.step(&mut rng), Ok(Status::Ready));
                    assert!(rng.0.is_empty());
                    assert_eq!(vm.values()[0], ((n - s + 1) as u64).into());
                    assert_eq!(vm.frontier().len(), d + 1);
                    let y = vm
                        .frontier()
                        .iter()
                        .filter(|&&pc| p.lines()[pc] == 10)
                        .count();
                    outcomes[y] += 1;
                    assert_eq!(vm.step(&mut rng), Ok(Status::Halted));
                    assert_eq!(vm.values()[1], ((d - y) as u64).into());
                    assert_eq!(vm.values()[2], (y as u64).into());
                    assert_eq!((vm.ticks(), vm.steps()), (2, (2 * d + 1) as u64));
                }
                for y in 0..=d {
                    assert_eq!(outcomes[y] * total, oracle[y] * traces, "{src}");
                }
                programs += 1;
                trials += traces;
            }
        }
    }
    eprintln!("{programs} source programs, {trials} choice traces");
}

#[test]
fn product_distribution_and_rejection() {
    let p=compile("A=1\nB=2\nX=0\nY=0\nstart=FORK(a,b)\na=FORK(u,FORK(u,DEC(A,HALT)))\nb=FORK(v,FORK(v,DEC(B,HALT)))\nu=DEC(A,INC(X,HALT),HALT)\nv=DEC(B,INC(Y,HALT),HALT)").unwrap();
    let mut hist = [[0; 3]; 2];
    for a in 0..3 {
        for b in 0..6 {
            // With bound 3, a word of zero must be rejected for each node.
            let mut words = vec![0];
            trace(a, 3, 1, &mut words);
            words.push(0);
            trace(b, 3, 2, &mut words);
            let mut vm = Machine::new(&p);
            let mut rng = Choices(&words);
            vm.step(&mut rng).unwrap();
            vm.step(&mut rng).unwrap();
            assert!(rng.0.is_empty());
            let x = usize::try_from(&vm.values()[2]).unwrap();
            let y = usize::try_from(&vm.values()[3]).unwrap();
            hist[x][y] += 1;
        }
    }
    assert_eq!(hist, [[0, 4, 2], [0, 8, 4]]);
}

#[test]
fn finite_random_budget_cannot_change_machine_on_failure() {
    let p = compile("A=1\nstart=FORK(x,FORK(x,x))\nx=DEC(A,HALT)").unwrap();
    let mut vm = Machine::new(&p);
    let mut r = Choices(&[0; 129]);
    assert_eq!(vm.step(&mut r), Err(Fault::Random));
    assert_eq!(r.0.len(), 1);
    assert_eq!((vm.ticks(), vm.steps()), (0, 0));
    assert_eq!(vm.frontier(), &[p.entry()]);
    assert_eq!(vm.values()[0], 1u32.into());
    let mut good = [0; 128];
    good[127] = 1;
    assert_eq!(vm.step(&mut Choices(&good)), Ok(Status::Halted));
}

#[test]
fn same_seed_does_not_imply_permutation_invariance() {
    for (entry, x) in [("FORK(a,b)", 0u32), ("FORK(b,a)", 1)] {
        let p = compile(&format!(
            "A=1\nX=0\nstart={entry}\na=DEC(A,INC(X,HALT),HALT)\nb=DEC(A,HALT)"
        ))
        .unwrap();
        let mut vm = Machine::new(&p);
        let mut rng = SplitMix64(42);
        vm.step(&mut rng).unwrap();
        vm.step(&mut rng).unwrap();
        assert_eq!(vm.values()[1], x.into());
    }
}

// A separate three-instruction CM2 interpreter. Instructions 0,1 increment
// X,Y. The other eight decrement one counter and jump on success to 0..3.
#[test]
fn direct_cm2_simulation() {
    let mut transitions = 0;
    let mut stops = 0;
    let mut tape = Choices(&[]);
    for id in 0..1000 {
        let code = [id % 10, (id / 10) % 10, id / 100];
        let mut body = String::from("start=p0\np3=HALT\n");
        for (pc, &op) in code.iter().enumerate() {
            let next = pc + 1;
            let instr = match op {
                0 => format!("INC(X,p{next})"),
                1 => format!("INC(Y,p{next})"),
                _ => {
                    let counter = if op < 6 { "X" } else { "Y" };
                    let dest = (op - 2) % 4;
                    format!("DEC({counter},p{dest},p{next})")
                }
            };
            body.push_str(&format!("p{pc}={instr}\n"));
        }
        for x in 0u32..3 {
            for y in 0u32..3 {
                let p = compile(&format!("X={x}\nY={y}\n{body}")).unwrap();
                let mut pc = 0usize;
                let mut values = [x, y];
                let mut vm = Machine::new(&p);
                for t in 1..=32 {
                    let op = code[pc];
                    pc += 1;
                    if op < 2 {
                        values[op] += 1;
                    } else {
                        let cell = &mut values[(op - 2) / 4];
                        if *cell != 0 {
                            *cell -= 1;
                            pc = (op - 2) % 4;
                        }
                    }
                    let status = vm.step(&mut tape).unwrap();
                    transitions += 1;
                    assert_eq!(vm.values(), values.map(Into::into));
                    assert_eq!((vm.ticks(), vm.steps()), (t, t));
                    if pc == 3 {
                        assert_eq!(status, Status::Halted);
                        stops += 1;
                        break;
                    }
                    assert_eq!(status, Status::Ready);
                    assert_eq!(vm.frontier().len(), 1);
                    assert_eq!(p.lines()[vm.frontier()[0]], 5 + pc);
                }
            }
        }
    }
    eprintln!("9000 CM2 input pairs, {transitions} transitions, {stops} halted within bound");
}
