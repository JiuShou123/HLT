thread_local! {
    static USED: std::cell::RefCell<std::collections::BTreeSet<String>> = Default::default();
    static FILES: std::cell::RefCell<HashMap<String,String>> = Default::default();
}

pub fn mount(files: HashMap<String, String>) {
    USED.with(|paths| paths.borrow_mut().clear());
    FILES.with(|fs| *fs.borrow_mut() = files);
}

pub fn used_files() -> Vec<String> {
    USED.with(|paths| paths.borrow().iter().cloned().collect())
}

fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::Normal(n) => out.push(n),
            std::path::Component::ParentDir => {
                out.pop();
            }
            _ => {}
        }
    }
    out
}

fn exists(path: &Path) -> bool {
    FILES.with(|fs| fs.borrow().contains_key(normal(path).to_str().unwrap()))
}

fn read_import(path: &Path, remaining: usize) -> Result<String, String> {
    FILES.with(|fs| {
        let fs = fs.borrow();
        let data = fs.get(normal(path).to_str().unwrap()).ok_or("未找到文件")?;
        if data.len() > remaining {
            return Err("展开超出预算".into());
        }
        USED.with(|paths| {
            paths
                .borrow_mut()
                .insert(normal(path).to_string_lossy().into_owned())
        });
        Ok(data.clone())
    })
}
