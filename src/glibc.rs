//! `gettid` for glibc before 2.30, which has only the system call. Rune calls the function through `libc`,
//! so without this the viewer does not link in the manylinux_2_28 image. Newer systems use this one too.

#[unsafe(no_mangle)]
extern "C" fn gettid() -> libc::pid_t {
    // SAFETY: the call takes no arguments and cannot fail.
    unsafe { libc::syscall(libc::SYS_gettid) as libc::pid_t }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_main_and_other_threads_differ() {
        let here = super::gettid();
        assert!(here > 0 && here == super::gettid());
        assert_ne!(here, std::thread::spawn(|| super::gettid()).join().unwrap());
    }
}
