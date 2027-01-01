//! D1: call sites form a potentially infinite tree. Code, addresses and initial
//! values are immutable. Only the frontier and non-default counters evolve.
mod compiler;
mod machine;
mod summary;

pub use compiler::{Error, Options, Signature, compile, inspect};
use hlt_core::BigUint;
pub use hlt_core::Status;
pub use machine::{Fault, Limits, Machine, Request};
use std::{path::Path, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Node,
    Operation,
    Unused(usize),
}

#[derive(Clone, Copy, Debug)]
enum Node {
    Local(usize),
    Param(usize),
}
#[derive(Clone, Copy, Debug)]
enum Arg {
    Node(Node),
    Op(usize),
    Missing(usize),
}
#[derive(Debug)]
enum Op {
    Halt,
    Param(usize),
    Jump(usize),
    Fork(Vec<usize>),
    Inc(Node, usize),
    Dec(Node, usize, usize),
    Call(usize),
}
struct Site {
    template: usize,
    args: Vec<Arg>,
}
struct Template {
    file: Rc<Path>,
    entry: usize,
    locals: Vec<(String, Rc<BigUint>)>,
    ops: Vec<Op>,
    lines: Vec<usize>,
    sites: Vec<Site>,
    summary: Vec<Option<summary::Counts>>,
}
pub struct Program {
    templates: Vec<Template>,
    external: Vec<(String, BigUint)>,
    root_args: Vec<Arg>,
}
impl Program {
    pub fn root_nodes(&self) -> usize {
        self.templates[0].locals.len()
    }
    pub fn templates(&self) -> usize {
        self.templates.len()
    }
}
