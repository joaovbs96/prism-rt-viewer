//! The command line.

use crate::{folders, package, shots, theme};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Opts {
    pub pkg: Option<PathBuf>,
    pub host: PathBuf,
    pub open: Option<PathBuf>,
    pub cpu: bool,
    pub spp: Option<u32>,
    pub theme: theme::Choice,
    pub render_size: Option<(u32, u32)>,
    pub cpu_frames: bool,
    pub window: (f32, f32),
    pub window_pos: Option<(f64, f64)>,
    pub no_activate: bool,
    pub log_dir: PathBuf,
    pub shot: Option<shots::Plan>,
    /// The file to read without a window.
    pub check: Option<PathBuf>,
    /// What the command line says that the viewer does not understand; it starts without it.
    pub problems: Vec<String>,
}

pub const HELP: &str = "\
PrismRT Viewer

Usage: prismrt-viewer [options] [file]

  --open <file>          File to open (USD, pbrt, Mitsuba, .mtlx or .mtl); the same as [file]
  --pkg <folder>         Package with PrismRT (default: the one the viewer sits in)
  --prism-build <folder> PrismRT build tree
  --host <program>       Hydra host program (default: next to the viewer, else the package's)
  --device <name>        cpu or auto (default: auto, the graphics card when there is one)
  --spp <n>              Samples at start
  --theme <name>         dark, light or system (default: system)
  --window WxH           Window size
  --window-pos x,y       Window position
  --render-size WxH      Fixed render size
  --no-activate          Open without taking the focus
  --cpu-frames           Frames as pixels through memory, not shared on the graphics card
  --log-dir <folder>     Folder of the log files
  --steps <a;b;...>      For tests: run these steps, then quit (docs/development.md in the sources lists them)
  --shot <file>          For tests: save a PNG after the steps, then quit
  --shot-at <state>      When to save it (default: converged)
  --check <file>         For tests: read the file without a window, print the log, then quit
  -h, --help             Show this help
  -V, --version          Show the version";

/// The options with a value, and those without.
const VALUES: [&str; 15] = [
    "--open",
    "--pkg",
    "--prism-build",
    "--host",
    "--device",
    "--spp",
    "--theme",
    "--window",
    "--window-pos",
    "--render-size",
    "--log-dir",
    "--steps",
    "--shot",
    "--shot-at",
    "--check",
];
const SWITCHES: [&str; 2] = ["--no-activate", "--cpu-frames"];

/// A command line taken apart.
#[derive(Default)]
struct Line {
    given: Vec<(String, OsString)>,
    file: Option<PathBuf>,
    problems: Vec<String>,
}

impl Line {
    fn new(args: impl Iterator<Item = OsString>) -> Self {
        let mut line = Self::default();
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            let name = arg.to_string_lossy().into_owned();
            if SWITCHES.contains(&name.as_str()) {
                line.given.push((name, OsString::new()));
            } else if VALUES.contains(&name.as_str()) {
                // A value may start with one dash, as a window position does.
                match args.next_if(|v| !v.as_encoded_bytes().starts_with(b"--")) {
                    Some(value) => line.given.push((name, value)),
                    None => line.problems.push(format!("{name} needs a value")),
                }
            } else if name.starts_with('-') {
                line.problems.push(format!("unknown option {name}"));
            } else if line.file.is_none() {
                line.file = Some(arg.into());
            } else {
                line.problems.push(format!("{name} is left out, only one file opens"));
            }
        }
        line
    }

    /// The first value of an option.
    fn get(&self, name: &str) -> Option<OsString> {
        self.given.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone())
    }

    /// The value as `read` understands it.
    fn read<T>(&mut self, name: &str, read: impl Fn(&str) -> Option<T>) -> Option<T> {
        let value = self.get(name)?.to_string_lossy().into_owned();
        let known = read(&value);
        if known.is_none() {
            self.problems.push(format!("{name} cannot be \"{value}\""));
        }
        known
    }
}

/// Two numbers with `sep` between them.
pub fn pair<T: std::str::FromStr>(text: &str, sep: char) -> Option<(T, T)> {
    let (a, b) = text.split_once(sep)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// The options of a command line without the program's name; `env` reads an environment variable.
fn parse_opts(args: impl Iterator<Item = OsString>, env: impl Fn(&str) -> Option<OsString>) -> Opts {
    let mut line = Line::new(args);
    let env = |n: &str| env(n).filter(|s| !s.is_empty());
    let cpu = line.read("--device", |s| match s.to_lowercase().as_str() {
        "cpu" => Some(true),
        "auto" => Some(false),
        _ => None,
    });
    let theme = line.read("--theme", |s| match s {
        "dark" => Some(theme::Choice::Dark),
        "light" => Some(theme::Choice::Light),
        "system" => Some(theme::Choice::System),
        _ => None,
    });
    let window = line.read("--window", |s| pair::<u32>(s, 'x'));
    let path = |n: &str| line.get(n);
    // An option goes before a variable, and a build before a package.
    let pkg = path("--prism-build")
        .or_else(|| path("--pkg"))
        .or_else(|| env("PRISM_BUILD_DIR"))
        .or_else(|| env("PRISM_PKG_DIR"));
    let pkg = pkg.map(PathBuf::from).map(|d| package::find_build(&d).unwrap_or(d)).or_else(own_package);
    let mut o = Opts {
        host: path("--host")
            .or_else(|| env("PRISM_VIEWER_HOST"))
            .map(PathBuf::from)
            .unwrap_or_else(|| default_host(pkg.as_deref())),
        pkg,
        open: path("--open").map(PathBuf::from).or_else(|| line.file.clone()),
        cpu: cpu.unwrap_or_else(|| env("PRISM_DEVICE").is_some_and(|d| d.eq_ignore_ascii_case("cpu"))),
        // PrismRT keeps the number as a signed integer.
        spp: line.read("--spp", |s| s.parse().ok().filter(|n| (1..=i32::MAX as u32).contains(n))),
        theme: theme.unwrap_or(theme::Choice::System),
        render_size: line.read("--render-size", |s| pair(s, 'x')),
        cpu_frames: line.get("--cpu-frames").is_some(),
        window: window.map_or((1280.0, 800.0), |(w, h)| (w as f32, h as f32)),
        window_pos: line.read("--window-pos", |s| pair(s, ',')),
        no_activate: line.get("--no-activate").is_some(),
        log_dir: line.get("--log-dir").map(PathBuf::from).unwrap_or_else(folders::log_dir),
        check: line.get("--check").map(PathBuf::from),
        shot: shots::Plan::parse(
            line.get("--shot"),
            line.read("--shot-at", |s| Some(s.into())),
            line.read("--steps", |s| Some(s.into())),
        ),
        problems: Vec::new(),
    };
    o.problems = line.problems;
    // The programs that get these paths run in folders of their own.
    for p in [Some(&mut o.host), o.pkg.as_mut(), Some(&mut o.log_dir)].into_iter().flatten() {
        *p = absolute(p);
    }
    o
}

const ALONE: &str = "The viewer's other files are not here. Extract the whole archive first, then start the viewer from the extracted folder.";

impl Opts {
    /// The folder of PrismRT, or what to do when the files that belong to the viewer are missing.
    pub fn prism(&self) -> Result<&Path, String> {
        let pkg = self.pkg.as_deref().ok_or(ALONE)?;
        if !self.host.exists() {
            return Err(format!(
                "A part of the viewer is missing: {}. Extract the whole archive again, into a new folder.",
                self.host.display()
            ));
        }
        Ok(pkg)
    }
}

pub fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The PrismRT package this program was installed in.
pub fn own_package() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // A link to the program leads to the package. Not on Windows, where this gives a path `cmd.exe` cannot use.
    #[cfg(unix)]
    let exe = exe.canonicalize().unwrap_or(exe);
    package::find_package(&exe)
}

/// The host beside this program, else the one in the package's `bin`. A debug build also takes the one in `deps/` of
/// the working folder.
fn default_host(pkg: Option<&Path>) -> PathBuf {
    let name = format!("hydra_viewport_host{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().map(|e| e.with_file_name(&name)).unwrap_or_default();
    let deps = PathBuf::from("deps").join(&name);
    if beside.exists() {
        beside
    } else if cfg!(debug_assertions) && deps.exists() {
        deps
    } else {
        pkg.map_or(beside, |d| d.join("bin").join(&name))
    }
}

pub fn opts() -> &'static Opts {
    static O: OnceLock<Opts> = OnceLock::new();
    O.get_or_init(|| {
        // The unit tests get the test runner's command line, and keep out of the user's folders.
        let tests = || vec!["--log-dir".into(), std::env::temp_dir().join("prismrt-viewer-tests").into()];
        let args: Vec<OsString> = if cfg!(test) { tests() } else { std::env::args_os().skip(1).collect() };
        parse_opts(args.into_iter(), |n| std::env::var_os(n))
    })
}

#[cfg(test)]
thread_local!(pub static TEST_SPP: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) });

/// `--spp`; a test stands in for the command line.
pub fn spp() -> Option<u32> {
    #[cfg(test)]
    if let Some(n) = TEST_SPP.get() {
        return Some(n);
    }
    opts().spp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_names_a_file_or_options() {
        let given = |args: &[&str], device: Option<&str>| {
            let args = ["--log-dir", "logs"].iter().chain(args).map(OsString::from);
            parse_opts(args, |n| device.filter(|_| n == "PRISM_DEVICE").map(OsString::from))
        };
        let file = |args: &[&str]| given(args, None).open;
        assert_eq!(file(&[]), None);
        assert_eq!(file(&["--spp", "4", "a.usda"]), Some("a.usda".into()));
        assert_eq!(file(&["--no-activate", "a.usda", "--device", "cpu"]), Some("a.usda".into()));
        assert_eq!(file(&["a.usda", "--open", "b.usda"]), Some("b.usda".into()));
        // As a file manager gives it: one argument, whatever is in the name.
        for name in [r"my scenes\café & bar\a (1) 100%.usda", "/my scenes/café & bar/a (1) 100%.usda"] {
            assert_eq!(file(&[name]), Some(name.into()));
        }
        let o = given(&["--spp", "4", "--render-size", "64x48", "--window-pos", "-10,20", "--theme", "dark"], None);
        assert_eq!(
            (o.spp, o.render_size, o.window_pos, o.theme, o.cpu),
            (Some(4), Some((64, 48)), Some((-10.0, 20.0)), theme::Choice::Dark, false)
        );
        assert!(o.problems.is_empty());
        assert!(given(&[], Some("CPU")).cpu && !given(&["--device", "auto"], Some("cpu")).cpu);
        // A file name need not be Unicode.
        #[cfg(unix)]
        {
            let name: OsString = std::os::unix::ffi::OsStringExt::from_vec(b"/a/\xff.usda".to_vec());
            let args = ["--log-dir".into(), "logs".into(), name.clone()];
            assert_eq!(parse_opts(args.into_iter(), |_| None).open, Some(name.into()));
        }
    }

    #[test]
    fn the_package_s_host_is_taken_without_one_beside_the_viewer() {
        let given = |args: &[&str]| parse_opts(["--log-dir", "logs"].iter().chain(args).map(OsString::from), |_| None);
        let pkg = std::env::temp_dir().join("prismrt-viewer-no-package");
        let host = pkg.join("bin").join(format!("hydra_viewport_host{}", std::env::consts::EXE_SUFFIX));
        let folder = pkg.to_str().unwrap();
        assert_eq!(given(&["--pkg", folder]).host, host);
        assert_eq!(given(&["--pkg", folder, "--host", "other"]).host, absolute(Path::new("other")));
    }

    #[test]
    fn an_option_goes_before_a_variable_and_a_build_before_a_package() {
        let given = |args: &[&str], set: &[&str]| {
            let env = |n: &str| set.contains(&n).then(|| OsString::from(n));
            let args = ["--log-dir", "logs"].iter().chain(args).map(OsString::from);
            parse_opts(args, env).pkg.unwrap().file_name().unwrap().to_owned()
        };
        let both = ["PRISM_BUILD_DIR", "PRISM_PKG_DIR"];
        assert_eq!(given(&["--pkg", "a", "--prism-build", "b"], &both), "b");
        assert_eq!(given(&["--pkg", "a"], &both), "a");
        assert_eq!(given(&[], &both), "PRISM_BUILD_DIR");
        assert_eq!(given(&[], &both[1..]), "PRISM_PKG_DIR");
    }

    #[test]
    fn a_viewer_without_its_files_says_what_to_do() {
        let given = |args: &[&Path]| {
            let args =
                [Path::new("--log-dir"), Path::new("logs")].into_iter().chain(args.iter().copied()).map(OsString::from);
            parse_opts(args, |_| None)
        };
        // The test program sits in no package.
        assert_eq!(given(&[]).prism(), Err(ALONE.into()));
        let pkg = std::env::temp_dir().join(format!("prismrt-viewer-alone-{}", std::process::id()));
        let host = pkg.join("bin").join(format!("hydra_viewport_host{}", std::env::consts::EXE_SUFFIX));
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        let o = given(&[Path::new("--pkg"), &pkg]);
        assert!(o.prism().unwrap_err().starts_with(&format!("A part of the viewer is missing: {}. ", host.display())));
        std::fs::write(&host, "").unwrap();
        assert_eq!(o.prism(), Ok(pkg.as_path()));
        std::fs::remove_dir_all(&pkg).unwrap();
    }

    #[test]
    fn a_command_line_mistake_is_reported_and_left_out() {
        let given = |args: &[&str]| parse_opts(["--log-dir", "logs"].iter().chain(args).map(OsString::from), |_| None);
        let o =
            given(&["--spp", "many", "--device", "metal", "--theme", "--window", "9", "--size", "a.usda", "b.usda"]);
        assert_eq!((o.spp, o.cpu, o.window, o.open), (None, false, (1280.0, 800.0), Some("a.usda".into())));
        let mut problems = [
            "--theme needs a value",
            "unknown option --size",
            "b.usda is left out, only one file opens",
            "--device cannot be \"metal\"",
            "--window cannot be \"9\"",
            "--spp cannot be \"many\"",
        ];
        let mut found = o.problems;
        found.sort();
        problems.sort();
        assert_eq!(found, problems);
        assert_eq!(given(&["--spp", "0"]).spp, None);
        for option in VALUES.iter().chain(&SWITCHES) {
            assert!(HELP.lines().any(|l| l.split_whitespace().next() == Some(option)), "{option} is not in the help");
        }
    }
}
