use crate::{BigUint, Expansion, Op, Program, Random, random::choose};
use std::{collections::BTreeMap, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Halted,
    Ready,
    Divergent { line: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Flows,
    Ticks,
    Steps,
    Nodes,
    Random,
    /// A tick buffer exceeds addressable capacity or could not be reserved.
    Allocation,
}
impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Flows => "flow limit",
            Self::Nodes => "node limit",
            Self::Ticks => "tick limit",
            Self::Steps => "step limit",
            Self::Allocation => "host allocation failure",
            Self::Random => "random source failure",
        })
    }
}
impl std::error::Error for Fault {}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub nodes: usize,
    /// Maximum simultaneous INC/DEC requests, after zero-time expansion.
    pub flows: usize,
    pub ticks: u64,
    pub steps: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            nodes: usize::MAX,
            flows: 65536,
            ticks: 1_000_000,
            steps: u64::MAX,
        }
    }
}

#[derive(Default)]
struct Group {
    add: usize,
    take: Vec<usize>,
}

fn tick_buffer<T>(len: usize) -> Result<Vec<T>, Fault> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| Fault::Allocation)?;
    Ok(buffer)
}

pub struct Machine<'a> {
    p: &'a Program,
    values: Vec<BigUint>,
    frontier: Vec<usize>,
    executed: Vec<usize>,
    ticks: u64,
    steps: u64,
    pub limits: Limits,
}

impl<'a> Machine<'a> {
    pub fn new(p: &'a Program) -> Self {
        Self {
            p,
            values: p.initial.clone(),
            frontier: vec![p.entry],
            executed: vec![],
            ticks: 0,
            steps: 0,
            limits: Limits::default(),
        }
    }
    pub fn ticks(&self) -> u64 {
        self.ticks
    }
    pub fn steps(&self) -> u64 {
        self.steps
    }
    pub fn values(&self) -> &[BigUint] {
        &self.values
    }
    /// Continuations before expansion. Duplicate entries represent distinct flows.
    pub fn frontier(&self) -> &[usize] {
        &self.frontier
    }
    /// Program counters of requests committed on the last successful tick.
    pub fn executed(&self) -> &[usize] {
        &self.executed
    }
    /// Classify the control graph without applying host budgets.
    pub fn status(&self) -> Status {
        let mut status = Status::Halted;
        for &pc in &self.frontier {
            match self.p.expansion[pc] {
                Expansion::Empty => (),
                Expansion::Requests => status = Status::Ready,
                Expansion::Divergent => {
                    return Status::Divergent {
                        line: self.p.lines[pc],
                    };
                }
            }
        }
        status
    }

    // Called only for Ready frontiers. Count duplicate continuations separately
    // and preserve flow-limit priority before allocating either work list.
    fn requests(&self) -> Result<Vec<usize>, Fault> {
        let total = self
            .frontier
            .iter()
            .fold(0u128, |n, &pc| n.saturating_add(self.p.request_counts[pc]));
        if total > self.limits.flows as u128 {
            return Err(Fault::Flows);
        }
        if total > u128::from(self.limits.steps.saturating_sub(self.steps)) {
            return Err(Fault::Steps);
        }
        let mut requests = tick_buffer(total as usize)?;
        let mut pending = Vec::new();
        for &pc in self.frontier.iter().rev() {
            if self.p.expansion[pc] == Expansion::Requests {
                pending.try_reserve(1).map_err(|_| Fault::Allocation)?;
                pending.push(pc);
            }
        }
        while let Some(pc) = pending.pop() {
            match self.p.code[pc] {
                Op::Fork(a, b) => {
                    for q in [b, a] {
                        if self.p.expansion[q] == Expansion::Requests {
                            pending.try_reserve(1).map_err(|_| Fault::Allocation)?;
                            pending.push(q);
                        }
                    }
                }
                Op::Inc(..) | Op::Dec(..) => requests.push(pc),
                Op::Halt => unreachable!(),
            }
        }
        debug_assert_eq!(requests.len() as u128, total);
        Ok(requests)
    }

    /// Check static node admission even for a halted or divergent entry.
    /// Commit at most one tick and report the resulting status. A fault
    /// leaves machine state intact. An external random source may have advanced.
    pub fn step(&mut self, rng: &mut dyn Random) -> Result<Status, Fault> {
        if self.values.len() > self.limits.nodes {
            return Err(Fault::Nodes);
        }
        let status = self.status();
        if status != Status::Ready {
            return Ok(status);
        }
        if self.ticks >= self.limits.ticks {
            return Err(Fault::Ticks);
        }
        let requests = self.requests()?;
        let steps = self
            .steps
            .checked_add(requests.len() as u64)
            .filter(|&n| n <= self.limits.steps)
            .ok_or(Fault::Steps)?;
        let mut groups = BTreeMap::<usize, Group>::new();
        let mut next = tick_buffer(requests.len())?;
        for (j, &pc) in requests.iter().enumerate() {
            match self.p.code[pc] {
                Op::Inc(x, k) => {
                    groups.entry(x).or_default().add += 1;
                    next.push(k)
                }
                Op::Dec(x, _, no) => {
                    let take = &mut groups.entry(x).or_default().take;
                    take.try_reserve(1).map_err(|_| Fault::Allocation)?;
                    take.push(j);
                    next.push(no)
                }
                _ => unreachable!(),
            }
        }
        let mut changes = tick_buffer(groups.len())?;
        for (x, Group { add, mut take }) in groups {
            let count = take.len();
            let wins = usize::try_from(&self.values[x])
                .unwrap_or(usize::MAX)
                .min(count);
            // Sample without replacement, without permuting the next frontier.
            for i in 0..wins {
                if wins < count {
                    let j = i + choose(count - i, rng)?;
                    take.swap(i, j);
                }
                let w = take[i];
                let Op::Dec(_, yes, _) = self.p.code[requests[w]] else {
                    unreachable!()
                };
                next[w] = yes;
            }
            changes.push((x, wins, add));
        }
        for (x, sub, add) in changes {
            self.values[x] -= sub;
            self.values[x] += add;
        }
        self.frontier = next;
        self.executed = requests;
        self.steps = steps;
        self.ticks += 1;
        Ok(self.status())
    }
}
