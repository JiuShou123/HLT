"""Bundle the editor and the repository's Rust VM in a standalone HTML file."""
import base64
import html
import json
import os
from pathlib import Path
import shutil
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SRC = HERE / 'src'
OUT = HERE / '.build'


def read(path):
    return path.read_text(encoding='utf-8')


def write(path, data):
    path.write_text(data, encoding='utf-8', newline='\n')


def adapt(path, old, new):
    text = read(path)
    if text.count(old) != 1:
        raise RuntimeError(f'Check the WebAssembly adapter for {path}: {old[:64]!r}')
    write(path, text.replace(old, new))


def build_vm():
    # Adapt only disposable build copies. The native crates stay untouched.
    for name in ('hlt-static', 'hlt-core', 'hlt-dynamic', 'hlt'):
        target = OUT / 'crates' / name
        if target.exists():
            shutil.rmtree(target)
        shutil.copytree(ROOT / 'crates' / name, target)
    shutil.copy(HERE / 'Cargo.lock', OUT)
    workspace = read(ROOT / 'Cargo.toml')
    workspace = workspace.replace(', "crates/hlt-cli"', '')
    write(OUT / 'Cargo.toml', workspace + """
[package]
name = "playground"
edition = "2024"
version = "0.1.0"

[lib]
path = "../src/bridge.rs"
crate-type = ["cdylib"]

[dependencies]
hlt = { path = "crates/hlt" }
hlt-static = { path = "crates/hlt-static" }
serde_json = "1"

[profile.release]
opt-level = "s"
panic = "abort"
lto = true
strip = true
""")
    core = OUT / 'crates/hlt-core'
    adapt(core / 'Cargo.toml', 'getrandom = "0.3"', '')
    adapt(core / 'src/random.rs', 'getrandom::u64().map_err(|_| Fault::Random)', 'Err(Fault::Random)')
    lib = OUT / 'crates/hlt-static/src/lib.rs'
    adapt(lib, '    fs,\n    io::Read,', '')
    adapt(lib, '!path.is_file()', '!exists(&path)')
    adapt(lib, 'path.canonicalize().map_err(|e| e.to_string())?.into()', 'normal(&path).into()')
    adapt(lib, 'fs::read_to_string(path)', 'read_import(path,options.max_bytes)')
    text = read(lib)
    adapt(lib, text[text.index('    let file: Rc<Path> = path\n'):text.index('    Ok(file)')],
          '    let file: Rc<Path> = normal(path).into();\n')
    text = read(lib)
    adapt(lib, text[text.index('fn read_import('):text.index('struct Scope')], read(SRC / 'files.rs'))
    subprocess.run(['cargo', 'build', '--release', '--locked', '--target',
                    'wasm32-unknown-unknown', '-p', 'playground'], cwd=OUT, check=True)
    return (OUT / 'target/wasm32-unknown-unknown/release/playground.wasm').read_bytes()


def examples():
    def folder(path):
        return {f.name: read(f) for f in sorted(path.glob('*.hlt'))}

    shared = ROOT / 'examples'
    demos = {'双路汇流': folder(HERE / 'examples/dual')}
    for name, file in [('星环', 'ring'), ('随机仲裁', 'race'), ('拍初快照', 'snapshot')]:
        demos[name] = {'main.hlt': read(shared / (file + '.hlt'))}
    basic = folder(shared / 'static/basic')
    computer = folder(shared / 'static/computer')
    computer.update({k: v for k, v in basic.items() if k != 'main.hlt'})
    computer['fetch.hlt'] = computer['fetch.hlt'].replace('../basic/copy', 'copy')
    demos.update({'复制与累加': basic, '四格机': computer, '星潮': folder(HERE / 'examples/tide')})
    demos['递归点灯'] = folder(shared / 'dynamic')
    return demos


def bundle(wasm):
    for file in SRC.glob('*.ts'):
        shutil.copy(file, OUT)
    demos = json.dumps(examples(), ensure_ascii=False)
    write(OUT / 'examples.json', demos)
    write(OUT / 'data.ts', "export {icons} from './icons'; export const demos=" + demos)
    modules = HERE / 'node_modules'
    exe = 'esbuild.cmd' if os.name == 'nt' else 'esbuild'
    subprocess.run([modules / '.bin' / exe, 'app.ts', '--bundle', '--minify',
                    '--outfile=bundle.js'], cwd=OUT, check=True)
    worker = read(SRC / 'worker.js').replace('WASM_DATA', base64.b64encode(wasm).decode())
    js = 'const WORKER=' + json.dumps(worker) + ';' + read(OUT / 'bundle.js')
    notices = [read(ROOT / 'LICENSE'), read(SRC / 'lucide.LICENSE')]
    for pkg in sorted(json.loads(read(HERE / 'package-lock.json'))['packages']):
        if pkg and 'esbuild' not in pkg:
            for path in sorted((HERE / pkg).glob('LICENSE*')):
                notices.append(pkg.removeprefix('node_modules/') + '\n' + read(path))
    css = read(SRC / 'editor.css') + read(SRC / 'style.css')
    page = read(SRC / 'index.html').replace('/*STYLE*/', css)
    page = page.replace('NOTICES', html.escape('\n'.join(notices)))
    write(HERE / 'HLT.html', page.replace('/*APP*/', js.replace('</script', '<\\/script')))


if __name__ == '__main__':
    OUT.mkdir(exist_ok=True)
    bundle(build_vm())
