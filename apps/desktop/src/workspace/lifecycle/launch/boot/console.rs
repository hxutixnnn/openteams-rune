/// Windows: a release build is a windowed program (see `build.rs`), which Windows starts without
/// a console. Started from a terminal, it writes to that terminal's console (`--version`, logs);
/// output redirected to a file or a pipe already has somewhere to go.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE};
    // SAFETY: reads this process's standard error handle, and attaches to its parent's console
    // when it has none; both fail harmlessly.
    unsafe {
        if GetStdHandle(STD_ERROR_HANDLE).is_null() { AttachConsole(ATTACH_PARENT_PROCESS); }
    }
}

#[cfg(all(not(target_os = "windows"), not(target_arch = "wasm32")))]
pub fn attach_console() {}

/// In a build that records the profile-guided optimisation profile (`apps/desktop/scripts/pgo.ps1`), the counts:
/// LLVM's runtime writes them when the process ends normally, and the fast exit ends it with
/// `TerminateProcess`, which runs no exit handler.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_profile() {
    #[cfg(pgo_generate)]
    #[allow(unsafe_code)]
    {
        unsafe extern "C" { fn __llvm_profile_write_file() -> i32; }
        // SAFETY: LLVM's profiler runtime, linked into every `-Cprofile-generate` build; it only
        // writes the counters out.
        unsafe { __llvm_profile_write_file() };
    }
}

