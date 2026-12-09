#[path = "../build_support/compiler_inputs.rs"]
mod compiler_inputs;

use compiler_inputs::{compiler_newest, dxil_dll_path, up_to_date};
use std::path::Path;
use std::time::Duration;

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[test]
fn dxil_dll_is_the_sibling_of_dxc_in_the_same_directory() {
    let compiler = Path::new(r"C:\sdk\bin\x64\dxc.exe");
    assert_eq!(dxil_dll_path(compiler), Path::new(r"C:\sdk\bin\x64\dxil.dll"));
}

#[test]
fn a_newer_dxil_dll_dirties_a_shader_built_by_the_unchanged_dxc() {
    let root = std::env::temp_dir().join(format!(
        "larp-build-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after Unix epoch")
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).expect("temporary test directory");
    let compiler = root.join("dxc.exe");
    let source = root.join("0123456789abcdef.compute.hlsl");
    let output = root.join("0123456789abcdef.compute.dxil");
    // Strictly increasing mtimes, oldest first: compiler, source, output.
    for path in [&compiler, &source, &output] {
        std::fs::write(path, b"x").expect("temporary fixture file");
        std::thread::sleep(Duration::from_millis(20));
    }
    // No dxil.dll yet, and it is newer than neither: the output is kept.
    assert!(up_to_date(modified(&output), modified(&source), compiler_newest(&compiler)));
    // The sibling library alone is updated; dxc.exe is untouched.
    std::fs::write(root.join("dxil.dll"), b"x").expect("temporary fixture file");
    let dirty = !up_to_date(modified(&output), modified(&source), compiler_newest(&compiler));
    let _ = std::fs::remove_dir_all(&root);
    assert!(dirty, "a newer dxil.dll must dirty the per-shader skip decision");
}
