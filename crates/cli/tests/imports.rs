//! What `pinakin.exe` needs before it can start.

#![cfg(windows)]

/// The N editions of Windows and Windows Server come without Media Foundation.
/// If it were imported, `pinakin.exe` wouldn't start there at all (D130).
#[test]
fn media_foundation_is_not_imported() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_pinakin")).unwrap().to_ascii_lowercase();
    let names = |dll: &str| exe.windows(dll.len()).any(|bytes| bytes == dll.as_bytes());
    assert!(names("kernel32.dll"), "this finds no imports at all");
    for dll in ["mfplat.dll", "mfreadwrite.dll"] {
        assert!(!names(dll), "{dll} is imported");
    }
}
