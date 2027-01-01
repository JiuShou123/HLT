use hlt::{Compiler, Layer, Mode, Status};
use std::path::PathBuf;

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

#[test]
fn auto_selects_and_runs_all_layers() {
    for (file, layer, ticks) in [
        ("transfer.hlt", Layer::Core, 7),
        ("static/basic/main.hlt", Layer::Static, 88),
        ("dynamic/main.hlt", Layer::Dynamic, 17),
    ] {
        let p = hlt::compile(example(file)).unwrap();
        assert_eq!(p.layer(), layer);
        let mut vm = p.seeded(42);
        let initial = vm.roots().map(|(_, v)| v.clone()).collect::<Vec<_>>();
        vm.limits.ticks = 1;
        vm.step().unwrap();
        assert_eq!(vm.requests().count(), 1);
        assert!(vm.step().is_err());
        assert_eq!(vm.ticks(), 1);
        vm.limits.ticks = ticks;
        assert_eq!(vm.run().unwrap(), Status::Halted);
        assert_eq!(vm.ticks(), ticks);
        vm.reset();
        assert_eq!((vm.steps(), vm.ticks(), vm.requests().count()), (0, 0, 0));
        assert!(vm.roots().map(|(_, v)| v).eq(&initial));
        assert_eq!(vm.run().unwrap(), Status::Halted);
    }
}

#[test]
fn recursion_signal_only() {
    let mut c = Compiler::default();
    let path = example("dynamic/dive.hlt");
    assert!(matches!(
        hlt::check(&path).unwrap(),
        hlt::Check::DynamicInterface(_)
    ));
    assert_eq!(
        c.compile(&path, &["2".into(), "0".into(), "HALT".into()])
            .unwrap()
            .layer(),
        Layer::Dynamic
    );
    c.mode = Mode::Static;
    assert!(c.check(path, None).is_err());
    c.mode = Mode::Auto;
    c.options.files.max_instances = 1;
    assert!(c.compile(example("static/basic/main.hlt"), &[]).is_err());
    assert!(c.expand(example("dynamic/main.hlt")).is_err());
}

#[test]
fn aliases_keep_request_multiplicity_and_instance_identity() {
    for mode in [Mode::Auto, Mode::Dynamic] {
        let c = Compiler {
            mode,
            ..Default::default()
        };
        for (file, shared) in [("shared.hlt", true), ("separate.hlt", false)] {
            let p = c
                .compile(example("static/identity").join(file), &[])
                .unwrap();
            let mut vm = p.machine();
            assert_eq!(vm.run().unwrap(), Status::Halted);
            let ids = vm.requests().map(|r| r.id).collect::<Vec<_>>();
            assert_eq!(ids.len(), 2);
            assert_eq!(ids[0] == ids[1], shared);
        }
    }
}

#[test]
fn seeded_reset_and_external_sources() {
    for mode in [Mode::Auto, Mode::Static, Mode::Dynamic] {
        let p = Compiler {
            mode,
            ..Default::default()
        }
        .compile(example("race.hlt"), &[])
        .unwrap();
        let mut vm = p.seeded(42);
        let mut source = hlt::SplitMix64(42);
        let mut other = p.with_random(&mut source);
        other.run().unwrap();
        for _ in 0..2 {
            vm.run().unwrap();
            assert!(vm.roots().eq(other.roots()));
            vm.reset();
        }
    }
}
