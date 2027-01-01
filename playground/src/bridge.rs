use hlt::{Compiler, Machine, NodeId, Status};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashMap, path::Path};

const MAX_NODES: usize = 4096;

struct Trial {
    vm: Machine<'static>,
    // Observation order never changes, even when a node returns to its initial value.
    indices: HashMap<NodeId, usize>,
    values: Vec<String>,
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
        let compiler = Compiler {
            mode: hlt::Mode::Auto,
            options: hlt::Options {
                files: hlt::FileOptions {
                    library: None,
                    max_bytes: 2 << 20,
                    max_instances: 1024,
                },
                max_analysis: 2_000_000,
            },
        };
        let p = compiler
            .compile(Path::new(&entry), &[])
            .map_err(|e| e.to_string())?;
        let n = p
            .flat()
            .map_or_else(|| p.root_nodes(), |e| e.program.names().len());
        if n > MAX_NODES {
            return Err("实验版最多显示 4096 个节点".into());
        }
        let p = Box::leak(Box::new(p));
        let mut vm = p.seeded(seed.parse().map_err(|_| "种子需要是 u64")?);
        vm.limits.flows = 16384;
        vm.limits.dirty_nodes = MAX_NODES;
        vm.limits.expansion_work = 100_000;
        let (names, values): (Vec<_>, Vec<_>) =
            vm.nodes().map(|(name, v)| (name, v.to_string())).unzip();
        info = json!({
            "layer":format!("HLT-{:?}",p.layer()),
            "used":hlt_static::used_files(), "names": names, "root": p.root_nodes(),
            "flat":p.flat().map_or("",|e|e.source.as_str()),
            "aliases":p.flat().map_or(&[][..],|e|e.program.aliases())
        });
        *t = Some(Trial {
            vm,
            values,
            indices: HashMap::new(),
        });
    } else if let Some(v) = t {
        v.vm.step().map_err(|e| e.to_string())?;
    }
    let Trial {
        vm,
        indices,
        values,
    } = t.as_mut().unwrap();
    let mut lines = std::collections::BTreeSet::new();
    let mut changes = vec![[0u32; 2]; values.len()];
    let mut added = vec![];
    for r in vm.requests() {
        lines.insert((r.file.to_string_lossy(), r.line));
        let i = match r.id {
            NodeId::Flat(i) | NodeId::Dynamic { owner: 0, index: i } => i,
            NodeId::Dynamic { owner, .. } => {
                if let Some(i) = indices.get(&r.id) {
                    *i
                } else {
                    let i = values.len();
                    if i >= MAX_NODES {
                        return Err("已达到 4096 个观测节点上限".into());
                    }
                    let path = vm.instance_path(owner).ok_or("未知实例")?;
                    let address = path
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(".");
                    added.push((format!("[{address}].{}", r.name), r.initial.to_string()));
                    indices.insert(r.id, i);
                    changes.push([0; 2]);
                    values.push(String::new());
                    i
                }
            }
        };
        if changes[i] == [0, 0] {
            values[i] = r.value.to_string();
        }
        changes[i][usize::from(!r.inc)] += 1;
    }
    info["added"] = json!(added);
    info["lines"] = json!(lines);
    info["requests"] = json!(changes);
    info["tick"] = json!(vm.ticks());
    info["steps"] = json!(vm.steps());
    info["values"] = json!(values);
    info["divergence"] = json!(vm.divergence_origin());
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
