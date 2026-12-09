use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The `dxil.dll` beside a resolved `dxc.exe`: same directory, fixed name.
pub(crate) fn dxil_dll_path(compiler: &Path) -> PathBuf {
    compiler.with_file_name("dxil.dll")
}

/// The newest modification time among the compiler inputs that determine the
/// emitted DXIL — `dxc.exe` and the `dxil.dll` beside it: a newer one than an
/// output dirties that output's skip.
pub(crate) fn compiler_newest(compiler: &Path) -> Option<SystemTime> {
    [modified(compiler), modified(&dxil_dll_path(compiler))].into_iter().flatten().max()
}

/// Whether an output may be kept: it exists and is at least as new as its
/// source and as every other input (includes, compiler) folded into `newest`.
pub(crate) fn up_to_date(
    output: Option<SystemTime>,
    source: Option<SystemTime>,
    newest: Option<SystemTime>,
) -> bool {
    output.is_some_and(|made| Some(made) >= source && Some(made) >= newest)
}
