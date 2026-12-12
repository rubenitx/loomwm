#[cfg(not(windows))]
#[test]
fn standalone_reports_unsupported_platform() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_loom-bar"))
        .output()
        .expect("run standalone loom-bar");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert_eq!(output.stderr, b"loom-bar only runs on Windows\n");
}
