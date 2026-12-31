use hlt_core::{Machine, Op, SplitMix64, Status};
use hlt_static::{Expansion, Options};
use serde_json::{Value, json};
use std::{cell::RefCell, path::Path};

struct Trial {
    exp: &'static Expansion,
    vm: Machine<'static>,
    rng: SplitMix64,
}
thread_local! {
 static IO:RefCell<Vec<u8>>=const {RefCell::new(Vec::new())};
 static TRIAL:RefCell<Option<Trial>>=const {RefCell::new(None)};
}
#[unsafe(no_mangle)]
pub extern "C" fn alloc(n: usize) -> *mut u8 {
    IO.with(|s| {
        let mut b = s.borrow_mut();
        b.resize(n, 0);
        b.as_mut_ptr()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn result() -> *const u8 {
    IO.with(|s| s.borrow().as_ptr())
}

fn process(t: &mut Option<Trial>) -> Result<Value, String> {
    let mut info = json!({});
    if t.is_none() {
        // Each compilation owns a new worker and a fresh Wasm instance.
        let (files, entry, seed): (std::collections::HashMap<String, String>, String, String) = IO
            .with(|s| serde_json::from_slice(&s.borrow()))
            .map_err(|e| e.to_string())?;
        hlt_static::mount(files);
        let e = hlt_static::compile_file(
            Path::new(&entry),
            &Options {
                library: None,
                max_bytes: 2 << 20,
                max_instances: 1024,
            },
        )?;
        let p = &e.program;
        if p.names().len() > 4096 {
            return Err("实验版最多显示 4096 个节点".into());
        }
        info = json!({"used":hlt_static::used_files(),"names":p.names(),"root":e.root.nodes.end,"flat":e.source,"aliases":p.aliases()});
        let exp = Box::leak(Box::new(e));
        let mut vm = Machine::new(&exp.program);
        vm.limits.flows = 16384;
        *t = Some(Trial {
            exp,
            vm,
            rng: SplitMix64(seed.parse().map_err(|_| "种子需要是 u64")?),
        });
    } else if let Some(v) = t {
        v.vm.step(&mut v.rng).map_err(|e| e.to_string())?;
    }
    let Trial { exp, vm, .. } = t.as_ref().unwrap();
    let p = &exp.program;
    let mut lines = std::collections::BTreeSet::new();
    let mut changes = vec![[0u32; 2]; p.names().len()];
    for pc in vm.executed() {
        let n = p.lines()[*pc];
        if let Some(o) = exp.origins.get(n.wrapping_sub(1)) {
            lines.insert((o.file.to_string_lossy().into_owned(), o.line));
        } else {
            lines.insert((String::new(), n));
        }
        match p.instructions()[*pc] {
            Op::Inc(i, _) => changes[i][0] += 1,
            Op::Dec(i, ..) => changes[i][1] += 1,
            _ => {}
        }
    }
    info["lines"] = json!(lines);
    info["requests"] = json!(changes);
    info["tick"] = json!(vm.ticks());
    info["steps"] = json!(vm.steps());
    info["values"] = json!(
        vm.values()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    info["status"] = json!(match vm.status() {
        Status::Halted => "已停机",
        Status::Ready => "就绪",
        Status::Divergent { .. } => "零时间发散",
    });
    Ok(info)
}
#[unsafe(no_mangle)]
pub extern "C" fn advance() -> usize {
    let value = TRIAL
        .with(|s| process(&mut s.borrow_mut()))
        .unwrap_or_else(|error| json!({ "error":error }));
    IO.with(|s| {
        let mut b = s.borrow_mut();
        b.clear();
        serde_json::to_writer(&mut *b, &value).unwrap();
        b.len()
    })
}
