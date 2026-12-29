//! What the viewer needs from Windows: the terminal it was started from, the end of its helper programs, and its own.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::*;

/// Brings the output of a windowed build to the terminal it was started from. Redirected output stays as it is.
pub fn attach_console() {
    // SAFETY: the only pointer is the name, a wide string that ends with a zero and outlives its call.
    unsafe {
        let missing: Vec<u32> =
            [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].into_iter().filter(|&h| GetStdHandle(h).is_null()).collect();
        if missing.is_empty() || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        // The terminal does not wait for the viewer: Ctrl+C there belongs to the next command.
        SetConsoleCtrlHandler(None, 1);
        for h in missing {
            let out = CreateFileW(
                wide("CONOUT$").as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            );
            if out != INVALID_HANDLE_VALUE {
                SetStdHandle(h, out);
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A job that ends its processes when the viewer goes away, crash included. For helper programs without graphics.
pub fn kill_on_close_job() -> Option<OwnedHandle> {
    // SAFETY: null stands for the default security and no name.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return None;
    }
    // SAFETY: the job is open, and this is its only owner.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    // SAFETY: the structure holds only numbers, for which zero is a value; the call gets its real size and copies it.
    unsafe {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of_val(&info) as u32;
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            size,
        );
    }
    Some(job)
}

pub fn assign_job(job: &OwnedHandle, process: HANDLE) -> bool {
    // SAFETY: the call takes no pointers.
    unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) != 0 }
}

/// Ends this process at once, without the DLL teardown in which a graphics driver can hang.
pub fn end_process(code: i32) -> ! {
    // SAFETY: the call takes no pointers, and nothing of this process runs after it.
    unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    std::process::exit(code)
}

#[cfg(all(test, target_env = "msvc"))]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::PrivateExtractIconsW;

    /// `build.rs` gives them to the program, and to this test of it.
    #[test]
    fn the_program_has_an_icon_and_version_details() {
        let exe = wide(std::env::current_exe().unwrap().to_str().unwrap());
        // SAFETY: the name ends with a zero and outlives the calls. Null asks for the sizes only.
        let (details, icons) = unsafe {
            let icons = PrivateExtractIconsW(exe.as_ptr(), 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
            (GetFileVersionInfoSizeW(exe.as_ptr(), std::ptr::null_mut()), icons)
        };
        assert!(details > 0 && icons == 1, "{details} {icons}");
    }
}
