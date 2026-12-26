use std::process::Command;

mod arrays;
mod attributes;
mod cli;
mod control_flow;
mod differential;
mod literals;
mod locals;
mod methods;
mod names;
mod operators;
mod types;

const ADD: &str = "pub fn add(a: f32, b: f32) -> f32 {\n    a + b\n}\n";

fn transpile(source: &str) -> Result<String, String> {
    csharp_to_rust::transpile(source).map_err(|error| error.message().to_string())
}

fn assert_compiles(name: &str, rust_source: &str) {
    check_rust(name, rust_source, None);
}

fn assert_runs(name: &str, rust_source: &str, assertions: &str) {
    check_rust(name, rust_source, Some(assertions));
}

fn check_rust(name: &str, rust_source: &str, assertions: Option<&str>) -> String {
    check_rust_with_overflow(name, rust_source, assertions, true)
}

fn check_rust_with_overflow(
    name: &str,
    rust_source: &str,
    assertions: Option<&str>,
    checks: bool,
) -> String {
    let dir = std::env::temp_dir().join(format!("csharp-to-rust-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join(format!("{name}.rs"));
    let mut compiler = Command::new("rustc");
    compiler
        .args([
            "--edition",
            "2024",
            "-C",
            if checks {
                "overflow-checks=yes"
            } else {
                "overflow-checks=no"
            },
        ])
        .arg(&path);

    let executable = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if let Some(assertions) = assertions {
        std::fs::write(
            &path,
            format!("{rust_source}\nfn main() {{\n{assertions}\n}}\n"),
        )
        .expect("write test program");
        compiler.arg("-o").arg(&executable);
    } else {
        std::fs::write(&path, rust_source).expect("write rust source");
        compiler
            .args(["--crate-type", "lib", "--emit", "metadata", "--out-dir"])
            .arg(&dir);
    }

    let compilation = compiler.output().expect("run rustc");
    let execution = (compilation.status.success() && assertions.is_some()).then(|| {
        Command::new(executable)
            .output()
            .expect("run generated program")
    });
    std::fs::remove_dir_all(dir).expect("remove temp dir");

    assert!(
        compilation.status.success(),
        "rustc failed for {name}: {}",
        String::from_utf8_lossy(&compilation.stderr)
    );
    if let Some(execution) = execution {
        assert!(
            execution.status.success(),
            "generated program failed for {name}: {}",
            String::from_utf8_lossy(&execution.stderr)
        );
        return String::from_utf8(execution.stdout).unwrap();
    }
    String::new()
}
