//! Where the viewer writes: its logs, and the files it makes for the host. Each run has folders of its own, so
//! that two viewers never write the same file.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const APP: &str = "prismrt-viewer";
/// Run folders of the log files that stay, the newest ones.
const KEEP: usize = 10;

static LOGS: OnceLock<PathBuf> = OnceLock::new();
static WORK: OnceLock<PathBuf> = OnceLock::new();

/// This run's folder of the log files. Making it removes the folders of old runs beside it.
pub fn log_dir() -> PathBuf {
    LOGS.get_or_init(|| {
        let run = run_folder(&log_bases(), &std::env::temp_dir(), &tag());
        if let Some(app) = run.parent().filter(|p| p.file_name().is_some_and(|n| n == APP)) {
            prune(app, alive);
        }
        run
    })
    .clone()
}

/// This run's folder of the material layer and the converted material documents. On Windows it is the
/// folder of the logs, unless `--log-dir` names another place for those.
pub fn work_dir() -> PathBuf {
    WORK.get_or_init(|| match LOGS.get() {
        Some(logs) if cfg!(windows) => logs.clone(),
        _ => run_folder(&work_bases(), &std::env::temp_dir(), &tag()),
    })
    .clone()
}

/// Removes this run's folders; the logs stay when the run had an error.
pub fn remove_at_exit() {
    let (logs, keep) = (LOGS.get(), crate::logbuf::had_error());
    if let Some(d) = WORK.get().filter(|d| !(keep && Some(*d) == logs)) {
        let _ = std::fs::remove_dir_all(d);
    }
    if let Some(d) = logs.filter(|_| !keep) {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Folders of the user: in a shared one such as `/tmp`, the viewer's folder would belong to whoever made it first.
#[cfg(unix)]
fn log_bases() -> Vec<Option<PathBuf>> {
    let state = absolute("XDG_STATE_HOME").or_else(|| absolute("HOME").map(|h| h.join(".local").join("state")));
    vec![state, absolute("XDG_RUNTIME_DIR")]
}

#[cfg(unix)]
fn work_bases() -> Vec<Option<PathBuf>> {
    vec![absolute("XDG_RUNTIME_DIR")]
}

#[cfg(unix)]
fn absolute(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
}

#[cfg(windows)]
fn log_bases() -> Vec<Option<PathBuf>> {
    vec![Some(std::env::temp_dir())]
}

#[cfg(windows)]
fn work_bases() -> Vec<Option<PathBuf>> {
    log_bases()
}

fn tag() -> String {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{t}-{}", std::process::id())
}

/// A new folder named after `tag`, in the first of `bases` that can hold the viewer's folder, else directly
/// in `temp`.
fn run_folder(bases: &[Option<PathBuf>], temp: &Path, tag: &str) -> PathBuf {
    bases
        .iter()
        .flatten()
        .find_map(|base| new_folder(&app_folder(base)?, tag))
        .or_else(|| new_folder(temp, &format!("{APP}-{tag}")))
        // Nothing can be made: writing fails, rather than going to a folder someone else made.
        .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "NUL" } else { "/dev/null" }).join(APP))
}

/// Creates folders that only the user can read.
#[cfg(unix)]
fn builder() -> std::fs::DirBuilder {
    use std::os::unix::fs::DirBuilderExt;
    let mut b = std::fs::DirBuilder::new();
    b.mode(0o700);
    b
}

/// Creates folders with the access rules of the user's temporary folder.
#[cfg(windows)]
fn builder() -> std::fs::DirBuilder {
    std::fs::DirBuilder::new()
}

/// `base/prismrt-viewer`, made if missing; None unless it is a folder and not a link, on Unix one of this
/// user alone.
fn app_folder(base: &Path) -> Option<PathBuf> {
    let dir = base.join(APP);
    let _ = builder().recursive(true).create(&dir);
    let m = std::fs::symlink_metadata(&dir).ok()?;
    (m.is_dir() && private(&m)).then_some(dir)
}

#[cfg(unix)]
fn private(m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: the call takes nothing and cannot fail.
    let uid = unsafe { libc::getuid() };
    m.uid() == uid && m.mode() & 0o077 == 0
}

/// The temporary folder is the user's own.
#[cfg(windows)]
fn private(_: &std::fs::Metadata) -> bool {
    true
}

/// A folder that did not exist before: `parent/name`, or that with a number.
fn new_folder(parent: &Path, name: &str) -> Option<PathBuf> {
    for n in 0..100 {
        let dir = parent.join(if n == 0 { name.to_string() } else { format!("{name}-{n}") });
        match builder().create(&dir) {
            Ok(()) => return Some(dir),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

/// The time, process id and number of a run folder's name, `<seconds>-<pid>` or `<seconds>-<pid>-<n>`; None
/// for any other name.
fn run_name(name: &str) -> Option<(u64, u32, u32)> {
    let parts: Vec<&str> = name.split('-').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let n = match parts.get(2) {
        Some(n) => n.parse().ok()?,
        None => 0,
    };
    Some((parts[0].parse().ok()?, parts[1].parse().ok()?, n))
}

/// Removes all but the `KEEP` newest run folders in `dir`, leaving those of processes that run, anything
/// else, and links. A folder that cannot be removed stays.
fn prune(dir: &Path, alive: impl Fn(u32) -> bool) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut runs: Vec<(u64, u32, u32, PathBuf)> = entries
        .flatten()
        // The type of the entry itself: a link to a folder is not a folder.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let (time, pid, n) = run_name(e.file_name().to_str()?)?;
            Some((time, n, pid, e.path()))
        })
        .collect();
    runs.sort_by(|a, b| b.cmp(a));
    for (_, _, pid, path) in runs.into_iter().skip(KEEP) {
        if !alive(pid) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Whether a process with this id runs; true when that cannot be told.
#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // Signal 0 sends nothing; 0 and negative ids would name process groups.
    let Some(pid) = i32::try_from(pid).ok().filter(|p| *p > 0) else { return true };
    // SAFETY: the call takes no pointers.
    let r = unsafe { libc::kill(pid, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Whether a process with this id runs; true when that cannot be told.
#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const ERROR_INVALID_PARAMETER: i32 = 87;
    const STILL_ACTIVE: u32 = 259;
    // SAFETY: the call takes no pointers.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        // No process has this id.
        return std::io::Error::last_os_error().raw_os_error() != Some(ERROR_INVALID_PARAMETER);
    }
    let mut code = 0;
    // SAFETY: the handle was just opened and is closed once, after its last use; the code goes to a local.
    let known = unsafe {
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok
    };
    !known || code == STILL_ACTIVE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prismrt-viewer-folders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn each_run_gets_a_new_folder() {
        let root = temp("run");
        let bases = [Some(root.join("state"))];
        let a = run_folder(&bases, &root, "5-7");
        let b = run_folder(&bases, &root, "5-7");
        assert_eq!(a, root.join("state").join(APP).join("5-7"));
        assert_eq!(b, root.join("state").join(APP).join("5-7-1"));
        assert_eq!(run_folder(&[None], &root, "5-7"), root.join(format!("{APP}-5-7")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().mode() & 0o777;
            assert_eq!((mode(&a), mode(a.parent().unwrap())), (0o700, 0o700));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_the_names_of_run_folders_are_recognised() {
        assert_eq!(run_name("1700000000-42"), Some((1700000000, 42, 0)));
        assert_eq!(run_name("1700000000-42-3"), Some((1700000000, 42, 3)));
        for other in ["", "42", "1-2-3-4", "a-2", "1-2x", "1-+2", "-1-2", "1--2", "1-2-", "prismrt-viewer-1-2"] {
            assert_eq!(run_name(other), None, "{other}");
        }
    }

    #[test]
    fn the_ten_newest_run_folders_stay() {
        let root = temp("prune");
        for t in 1..=13 {
            std::fs::create_dir(root.join(format!("{t}-{t}"))).unwrap();
        }
        // The second oldest belongs to a process that runs.
        prune(&root, |pid| pid == 2);
        let left: Vec<u32> = (1..=13).filter(|t| root.join(format!("{t}-{t}")).exists()).collect();
        assert_eq!(left, [2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_is_not_a_run_folder_stays() {
        let root = temp("foreign");
        let (app, elsewhere) = (root.join("app"), root.join("elsewhere"));
        for d in [app.join("notes"), app.join("1-2-3-4"), elsewhere.clone()] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(app.join("1-1"), "a file").unwrap();
        std::fs::write(elsewhere.join("keep"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, app.join("1-2")).unwrap();
        for t in 100..110 {
            std::fs::create_dir(app.join(format!("{t}-1"))).unwrap();
        }
        prune(&app, |_| false);
        assert!(app.join("notes").exists() && app.join("1-2-3-4").exists() && app.join("1-1").exists());
        #[cfg(unix)]
        assert!(app.join("1-2").symlink_metadata().is_ok() && elsewhere.join("keep").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_an_open_folder_is_not_used() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp("link");
        let (linked, open, elsewhere) = (root.join("linked"), root.join("open"), root.join("elsewhere"));
        for d in [&linked, &open.join(APP), &elsewhere] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::os::unix::fs::symlink(&elsewhere, linked.join(APP)).unwrap();
        std::fs::set_permissions(open.join(APP), std::fs::Permissions::from_mode(0o777)).unwrap();
        let got = run_folder(&[Some(linked), Some(open)], &root, "t");
        assert_eq!(got, root.join(format!("{APP}-t")));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
