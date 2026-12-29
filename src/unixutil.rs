//! What the viewer needs from Linux and macOS: the end of its helper programs, and its own.

/// Puts a helper program in its own process group, so that it and its children are ended together. On Linux it also
/// ends with the viewer.
pub fn spawn_setup(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    // SAFETY: between fork and exec only calls that are safe in a signal handler are allowed; this one is.
    #[cfg(target_os = "linux")]
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
}

/// Ends the process group of a helper program.
pub fn end_group(pid: u32) {
    // SAFETY: the call takes no pointers.
    unsafe { libc::killpg(pid as i32, libc::SIGKILL) };
}

/// Ends this process at once, without exit handlers.
pub fn end_process(code: i32) -> ! {
    // SAFETY: nothing of this process runs after it.
    unsafe { libc::_exit(code) }
}
