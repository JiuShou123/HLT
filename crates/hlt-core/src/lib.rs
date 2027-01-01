//! A finite control graph over a fixed set of natural-number counters.
//! No filesystem access, imports, or dynamic calls.
//!
//! ```
//! use hlt_core::{compile, Machine, Status, SplitMix64};
//! let p = compile("A=0\nstart=FORK(INC(A,HALT),INC(A,HALT))").unwrap();
//! let mut vm = Machine::new(&p);
//! vm.step(&mut SplitMix64(1)).unwrap();
//! assert_eq!(vm.status(), Status::Halted);
//! assert_eq!(vm.values()[0], 2u32.into());
//! assert_eq!((vm.ticks(), vm.steps()), (1, 2));
//! ```
mod analysis;
mod compiler;
mod machine;
mod random;
pub mod syntax;
pub use compiler::{Diagnostic, compile};
pub use machine::{Fault, Limits, Machine, Status};
pub use num_bigint::BigUint;
pub use random::{Random, SplitMix64, System, select_winners};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Halt,
    Inc(usize, usize),
    Dec(usize, usize, usize),
    Fork(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expansion {
    Empty,
    Requests,
    Divergent,
}

#[derive(Debug)]
pub struct Program {
    names: Vec<String>,
    aliases: Vec<(String, usize)>,
    initial: Vec<BigUint>,
    entry: usize,
    code: Vec<Op>,
    lines: Vec<usize>,
    expansion: Box<[Expansion]>,
    request_counts: Box<[u128]>,
    // For Requests, the first INC, DEC or fork with two nonempty branches.
    request_roots: Box<[usize]>,
}

impl Program {
    /// Additional names paired with their physical node indices.
    pub fn aliases(&self) -> &[(String, usize)] {
        &self.aliases
    }
    pub fn names(&self) -> &[String] {
        &self.names
    }
    pub fn entry(&self) -> usize {
        self.entry
    }
    pub fn instructions(&self) -> &[Op] {
        &self.code
    }
    pub fn lines(&self) -> &[usize] {
        &self.lines
    }
    pub fn expansions(&self) -> &[Expansion] {
        &self.expansion
    }
}
impl Program {
    pub fn initial(&self) -> &[BigUint] {
        &self.initial
    }
}
