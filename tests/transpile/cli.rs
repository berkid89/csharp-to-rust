use std::process::Command;

#[test]
fn cli_transpiles_add_example() {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(env!("CARGO_BIN_EXE_cs2rs"))
        .arg(manifest.join("examples/add.cs"))
        .output()
        .expect("failed to run cs2rs");

    assert!(
        output.status.success(),
        "cs2rs failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout is valid UTF-8");
    assert_eq!(stdout, super::ADD);
}

#[test]
fn cli_reports_human_diagnostic_on_stderr() {
    let path = std::env::temp_dir().join(format!("cs2rs-error-{}.cs", std::process::id()));
    let source = "public class C {\npublic static int F() {\nreturn true;\n}\n}";
    let mut file = std::fs::File::create_new(&path).unwrap();
    std::io::Write::write_all(&mut file, source.as_bytes()).unwrap();
    drop(file);
    let output = Command::new(env!("CARGO_BIN_EXE_cs2rs"))
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim_end(),
        csharp_to_rust::transpile(source).unwrap_err().message()
    );
}
