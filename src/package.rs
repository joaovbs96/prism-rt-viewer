//! PrismRT's package or build tree: where it is, and the environment that its programs need.

use crate::helper;
use serde_json::Value;
use std::ffi::OsString;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

/// `package_env`, run once per package folder and device mode: the script is slow.
pub fn package_env_cached(pkg: &Path, cpu: bool) -> Result<Vec<(String, String)>, String> {
    static CACHE: Mutex<Vec<(PathBuf, bool, Vec<(String, String)>)>> = Mutex::new(Vec::new());
    if let Some(e) = CACHE.lock().unwrap().iter().find(|e| e.0 == pkg && e.1 == cpu) {
        return Ok(e.2.clone());
    }
    // Without the folder the system only says that a file or a folder is wrong.
    if !pkg.is_dir() {
        return Err(setup_failed(pkg));
    }
    let env = package_env(pkg, cpu, helper::ENV_LIMIT)?;
    CACHE.lock().unwrap().push((pkg.to_path_buf(), cpu, env.clone()));
    Ok(env)
}

/// Whether `dir` is a PrismRT build tree (the Hydra plugin under `hydra/plugin`) rather than a package.
pub fn is_build(dir: &Path) -> bool {
    dir.join("hydra").join("plugin").join(format!("hdPrism{}", std::env::consts::DLL_SUFFIX)).exists()
}

/// A build tree, given as the tree itself or as the checkout that holds a `build` folder.
pub fn find_build(dir: &Path) -> Option<PathBuf> {
    [dir.to_path_buf(), dir.join("build")].into_iter().find(|d| is_build(d))
}

/// The package a program sits in: the folder with the environment script and `bin/PrismRT`. The program is at its top
/// on Windows and in its `bin` on Linux. A macOS app has the program in `MacOS` and the package beside it in `Resources`.
pub fn find_package(exe: &Path) -> Option<PathBuf> {
    let script = if cfg!(windows) { "env_setup.bat" } else { "env_setup.sh" };
    let cli = format!("PrismRT{}", std::env::consts::EXE_SUFFIX);
    let folder = exe.parent()?;
    let above = folder.parent();
    let places = [Some(folder.to_path_buf()), above.map(Path::to_path_buf), above.map(|d| d.join("Resources"))];
    places.into_iter().flatten().find(|d| d.join(script).is_file() && d.join("bin").join(&cli).is_file())
}

/// The build configuration folder that holds `PrismRT.exe` and `resources`.
#[cfg(windows)]
pub fn build_config_dir(build: &Path) -> Option<PathBuf> {
    ["RelWithDebInfo", "Release", "Debug"].iter().map(|c| build.join(c)).find(|d| d.join("PrismRT.exe").exists())
}

/// A single-configuration build tree holds `PrismRT` and `resources` itself.
#[cfg(not(windows))]
pub fn build_config_dir(build: &Path) -> Option<PathBuf> {
    Some(build.to_path_buf()).filter(|d| d.join("PrismRT").exists())
}

/// The separator of path lists, and the variable the loader searches for libraries.
#[cfg(windows)]
const LIST_SEP: &str = ";";
#[cfg(not(windows))]
const LIST_SEP: &str = ":";
#[cfg(windows)]
const LIBRARY_PATH: &str = "PATH";
#[cfg(target_os = "macos")]
const LIBRARY_PATH: &str = "DYLD_LIBRARY_PATH";
#[cfg(all(unix, not(target_os = "macos")))]
const LIBRARY_PATH: &str = "LD_LIBRARY_PATH";

/// The package or build environment for the host, by what `dir` is.
pub fn prism_env_cached(dir: &Path, cpu: bool) -> Result<Vec<(String, String)>, String> {
    if is_build(dir) {
        static CACHE: Mutex<Vec<(PathBuf, bool, Option<Vec<(String, String)>>)>> = Mutex::new(Vec::new());
        let known = CACHE.lock().unwrap().iter().find(|e| e.0 == dir && e.1 == cpu).map(|e| e.2.clone());
        let env = known.unwrap_or_else(|| {
            let text = |s: OsString| s.to_string_lossy().into_owned();
            let env = build_env(dir, cpu, std::env::vars_os().map(|(k, v)| (text(k), text(v))).collect());
            CACHE.lock().unwrap().push((dir.to_path_buf(), cpu, env.clone()));
            env
        });
        env.ok_or_else(|| "The PrismRT environment could not be set up from the build tree's prism-runtime.json".into())
    } else {
        package_env_cached(dir, cpu)
    }
}

fn env_set(env: &mut Vec<(String, String)>, key: &str, value: String) {
    match env.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
        Some(e) => *e = (key.to_string(), value),
        None => env.push((key.to_string(), value)),
    }
}

fn env_get(env: &[(String, String)], key: &str) -> Option<String> {
    env.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone()).filter(|v| !v.is_empty())
}

/// `env` with what a PrismRT build tree needs, as the repository's `prism_env.ps1` sets it up for usdview: the
/// dependency folders from the tree's `prism-runtime.json` (variables already set win), the library folders, the
/// Hydra plugin path, the MaterialX libraries and the default OpenColorIO config.
pub fn build_env(build: &Path, cpu: bool, mut env: Vec<(String, String)>) -> Option<Vec<(String, String)>> {
    let json_path = [build.join("prism-runtime.json"), build.parent()?.join("prism-runtime.json")]
        .into_iter()
        .find(|p| p.exists())?;
    let json: Value = serde_json::from_str(&std::fs::read_to_string(&json_path).ok()?).ok()?;
    let json_dir = json_path.parent()?.to_path_buf();
    for (var, key) in [
        ("PRISM_USD_ROOT", "usdRoot"),
        ("PRISM_OPENSUBDIV_ROOT", "openSubdivRoot"),
        ("PRISM_MATERIALX_ROOT", "materialXRoot"),
        ("PRISM_MATERIALX_LIBRARY_PATH", "materialXLibraries"),
        ("PRISM_MATERIALX_MDL", "materialXMdl"),
        ("PRISM_MDL_SDK_ROOT", "mdlSdkRoot"),
        ("PRISM_TBB_REDIST", "tbbRuntime"),
        ("PRISM_EMBREE_RUNTIME_DIR", "embreeRuntime"),
        ("PRISM_EMBREE_BUILD_RUNTIME", "embreeBuildRuntime"),
        ("PRISM_IMAGE_DEPS_BIN", "imageDepsRuntime"),
        ("PRISM_PYTHON_ROOT", "pythonRoot"),
        ("PRISM_OIDN_RUNTIME", "oidnRuntime"),
    ] {
        if env_get(&env, var).is_none() {
            if let Some(v) = json[key].as_str().filter(|v| !v.is_empty()) {
                let p = Path::new(v);
                let full = if p.is_absolute() { p.to_path_buf() } else { json_dir.join(p) };
                let full = full.to_string_lossy();
                env_set(&mut env, var, if cfg!(windows) { full.replace('/', "\\") } else { full.into_owned() });
            }
        }
    }
    if env_get(&env, "PRISM_IMAGE_DEPS_BIN").is_none() {
        if let Some(prefix) = env_get(&env, "PRISM_IMAGE_DEPS_PREFIX") {
            env_set(&mut env, "PRISM_IMAGE_DEPS_BIN", Path::new(&prefix).join("bin").to_string_lossy().into_owned());
        }
    }
    let roots = env.clone();
    let sub = |var: &str, child: &str| env_get(&roots, var).map(|r| Path::new(&r).join(child));
    let plain = |var: &str| env_get(&roots, var).map(PathBuf::from);
    let config = build_config_dir(build);
    #[cfg(windows)]
    let runtime: Vec<Option<PathBuf>> = vec![
        sub("PRISM_USD_ROOT", "bin"),
        sub("PRISM_USD_ROOT", "lib"),
        sub("PRISM_OPENSUBDIV_ROOT", "bin"),
        plain("PRISM_PYTHON_ROOT"),
        sub("PRISM_PYTHON_ROOT", "DLLs"),
        plain("PRISM_IMAGE_DEPS_BIN"),
        Some(build.join("hydra").join("plugin")),
        config.clone(),
        sub("PRISM_MATERIALX_ROOT", "bin"),
        sub("PRISM_MATERIALX_ROOT", "lib"),
        plain("PRISM_TBB_REDIST"),
        plain("PRISM_EMBREE_BUILD_RUNTIME"),
        plain("PRISM_EMBREE_RUNTIME_DIR"),
        plain("PRISM_OIDN_RUNTIME"),
        sub("PRISM_MDL_SDK_ROOT", "bin"),
        sub("PRISM_MDL_SDK_ROOT", "nt-x86-64\\lib"),
    ];
    // The tree records the dependency library folders it was built against.
    #[cfg(not(windows))]
    let runtime: Vec<Option<PathBuf>> = json["libraryDirs"]
        .as_str()
        .unwrap_or("")
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Some(PathBuf::from(d)))
        .chain([Some(build.join("hydra").join("plugin")), config.clone(), sub("PRISM_MDL_SDK_ROOT", "lib")])
        .collect();
    let runtime: Vec<String> =
        runtime.into_iter().flatten().filter(|p| p.exists()).map(|p| p.to_string_lossy().into_owned()).collect();
    let path = env_get(&env, LIBRARY_PATH).unwrap_or_default();
    env_set(
        &mut env,
        LIBRARY_PATH,
        [runtime.clone(), vec![path]].concat().into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(LIST_SEP),
    );
    if let Some(usd) = plain("PRISM_USD_ROOT") {
        let mut python = vec![
            usd.join("lib").join("python").to_string_lossy().into_owned(),
            usd.join("lib").to_string_lossy().into_owned(),
        ];
        // Not an empty entry: Python takes it for the working folder.
        python.extend(env_get(&env, "PYTHONPATH"));
        env_set(&mut env, "PYTHONPATH", python.join(LIST_SEP));
    }
    if cfg!(windows) && env_get(&env, "PXR_USD_WINDOWS_DLL_PATH").is_none() {
        env_set(&mut env, "PXR_USD_WINDOWS_DLL_PATH", runtime.join(";"));
    }
    let resources = build.join("hydra").join("resources");
    let plugins = env_get(&env, "PXR_PLUGINPATH_NAME")
        .map(|o| format!("{}{LIST_SEP}{}", resources.display(), o))
        .unwrap_or_else(|| resources.to_string_lossy().into_owned());
    env_set(&mut env, "PXR_PLUGINPATH_NAME", plugins);
    if let Some(lib) = env_get(&env, "PRISM_MATERIALX_LIBRARY_PATH") {
        if env_get(&env, "PXR_MTLX_STDLIB_SEARCH_PATHS").is_none() {
            env_set(&mut env, "PXR_MTLX_STDLIB_SEARCH_PATHS", lib.clone());
        }
        if env_get(&env, "PRISM_MATERIALX_MDL").is_none() {
            env_set(&mut env, "PRISM_MATERIALX_MDL", Path::new(&lib).join("mdl").to_string_lossy().into_owned());
        }
    }
    if let Some(mdl) = env_get(&env, "PRISM_MDL_SDK_ROOT") {
        env_set(&mut env, "MDL_SDK_ROOT", mdl);
        if let Some(m) = env_get(&env, "PRISM_MATERIALX_MDL") {
            env_set(&mut env, "PRISM_MATERIALX_MDL_LIBRARIES", m);
        }
    }
    if env_get(&env, "OCIO").is_none() {
        env_set(&mut env, "OCIO", "ocio://studio-config-latest".into());
    }
    if cpu {
        env_set(&mut env, "PRISM_DEVICE", "cpu".into());
    } else {
        env.retain(|(k, _)| !k.eq_ignore_ascii_case("PRISM_DEVICE"));
    }
    Some(env)
}

const SETUP: &str = "Setting up the PrismRT environment";

fn setup_failed(pkg: &Path) -> String {
    format!("The PrismRT environment could not be set up: {} has no working env_setup script", pkg.display())
}

/// What the package's script sets to its own folder.
const PKG_VAR: &str = "PRISM_PKG";

/// What the script reads. `PRISM_DEVICE` goes in first: with `cpu` the script also turns Vulkan off for the host.
/// The user's own `PRISM_PKG` stays out: it would look as if the script had run.
fn script_inputs(cmd: &mut Command, cpu: bool) {
    if cpu {
        cmd.env("PRISM_DEVICE", "cpu");
    } else {
        cmd.env_remove("PRISM_DEVICE");
    }
    cmd.env_remove(PKG_VAR);
}

/// The environment if the script did its work, that is, if it set `PRISM_PKG` to this package. Otherwise what went
/// wrong, with the first line of its errors.
fn checked(pkg: &Path, env: Vec<(String, String)>, errors: &[u8]) -> Result<Vec<(String, String)>, String> {
    if env_get(&env, PKG_VAR).is_some_and(|p| same_folder(&p, pkg)) {
        return Ok(env);
    }
    let failed = setup_failed(pkg);
    Err(first_line(errors).map_or(failed.clone(), |line| format!("{failed}: {line}")))
}

/// Whether both name one folder. Not every drive can say what a path leads to: there the texts decide.
fn same_folder(a: &str, b: &Path) -> bool {
    let b_text = b.to_string_lossy();
    let texts = if cfg!(windows) {
        Path::new(&a.to_lowercase()) == Path::new(&b_text.to_lowercase())
    } else {
        Path::new(a) == Path::new(&*b_text)
    };
    texts || matches!((Path::new(a).canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The first line with text. `cmd.exe` writes UTF-16 here too, other programs do not.
fn first_line(bytes: &[u8]) -> Option<String> {
    let text = if bytes.contains(&0) { utf16(bytes) } else { String::from_utf8_lossy(bytes).into_owned() };
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(300).collect())
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// Gives `cmd.exe` the path of the script, and is not passed on.
#[cfg(any(windows, test))]
const SCRIPT_VAR: &str = "PRISMRT_VIEWER_ENV_SETUP";

/// The line before the environment in what the command prints.
#[cfg(any(windows, test))]
const MARKER: &str = "PRISMRT_VIEWER_ENVIRONMENT";

/// A program of Windows, such as `cmd.exe`. By its name alone, one beside the viewer would go first.
#[cfg(any(windows, test))]
pub fn system_program(system_root: Option<OsString>, name: &str) -> PathBuf {
    system_root
        .map(|root| Path::new(&root).join("System32").join(name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| name.into())
}

/// The program that reads the registry.
#[cfg(windows)]
pub fn reg_exe() -> PathBuf {
    system_program(std::env::var_os("SystemRoot"), "reg.exe")
}

/// Runs the package's `env_setup.bat` and prints the environment that it leaves, in UTF-16.
/// The path is in a variable, which `cmd.exe` puts in once and reads as plain text within the quotes. `call` would read
/// it again, double each `^` and replace a `%NAME%`; `&&` would depend on the error level that the script leaves.
#[cfg(any(windows, test))]
fn script_command(cmd_exe: &Path, pkg: &Path, cpu: bool) -> Command {
    // It runs in its own folder: in a network folder `cmd.exe` prints that it cannot.
    let mut cmd = helper::command(cmd_exe);
    script_inputs(&mut cmd, cpu);
    cmd.env(SCRIPT_VAR, pkg.join("env_setup.bat"));
    // `/u`: `set` writes UTF-16. By default it writes the console's code page, which cannot hold every folder name.
    // `/v:off`: the registry can turn on the expansion of `!NAME!`, which would change a folder name with a `!`.
    cmd.args(["/d", "/u", "/v:off", "/s", "/c"]);
    let line = format!("\"\"%{SCRIPT_VAR}%\" >nul & echo {MARKER}& set\"");
    #[cfg(windows)]
    cmd.raw_arg(line);
    #[cfg(not(windows))]
    cmd.arg(line);
    cmd
}

/// The variables after the marker in what `script_command` prints. What comes before it need not be UTF-16.
#[cfg(any(windows, test))]
fn printed_env(out: &[u8]) -> Vec<(String, String)> {
    let marker: Vec<u8> = format!("{MARKER}\r\n").encode_utf16().flat_map(u16::to_le_bytes).collect();
    let Some(at) = out.windows(marker.len()).position(|w| w == marker) else { return Vec::new() };
    utf16(&out[at + marker.len()..])
        .lines()
        .filter_map(|l| l.split_once('=').filter(|(k, _)| !k.is_empty() && !k.eq_ignore_ascii_case(SCRIPT_VAR)))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// The environment that the package's `env_setup.bat` sets, for the programs of PrismRT only.
#[cfg(windows)]
pub fn package_env(pkg: &Path, cpu: bool, limit: Duration) -> Result<Vec<(String, String)>, String> {
    let mut cmd = script_command(&system_program(std::env::var_os("SystemRoot"), "cmd.exe"), pkg, cpu);
    let out = helper::output(&mut cmd, SETUP, limit).map_err(|e| e.to_string())?;
    checked(pkg, printed_env(&out.stdout), &out.stderr)
}

/// The package's `env_setup.sh`, sourced by bash; its environment is printed by bash itself,
/// because macOS drops `DYLD_*` variables from what a protected binary such as `env` sees.
#[cfg(not(windows))]
pub fn package_env(pkg: &Path, cpu: bool, limit: Duration) -> Result<Vec<(String, String)>, String> {
    let mut cmd = helper::command(Path::new("/bin/bash"));
    cmd.current_dir(pkg);
    script_inputs(&mut cmd, cpu);
    let script = r#". "$1" >/dev/null || exit 1; for v in $(compgen -e); do printf '%s=%s\0' "$v" "${!v}"; done"#;
    cmd.arg("-c").arg(script).arg("bash").arg(pkg.join("env_setup.sh"));
    let out = helper::output(&mut cmd, SETUP, limit).map_err(|e| e.to_string())?;
    // A script that fails prints nothing.
    let env: Vec<(String, String)> = out
        .stdout
        .split(|b| *b == 0)
        .filter_map(|l| {
            String::from_utf8_lossy(l)
                .split_once('=')
                .filter(|(k, _)| !k.is_empty())
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect();
    let env = checked(pkg, env, &out.stderr)?;
    #[cfg(not(target_os = "macos"))]
    let env = with_library_dirs(env, pkg);
    Ok(env)
}

/// The host is started directly, not through a launcher script that would add the package's library folders:
/// without them it looks where it was built. The folders that exist go in front of `LD_LIBRARY_PATH`.
#[cfg(all(unix, not(target_os = "macos")))]
fn with_library_dirs(mut env: Vec<(String, String)>, pkg: &Path) -> Vec<(String, String)> {
    let mut dirs: Vec<String> = [pkg.join("usd").join("lib"), pkg.join("lib"), pkg.join("python").join("lib")]
        .into_iter()
        .filter(|d| d.is_dir())
        .map(|d| d.to_string_lossy().into_owned())
        .collect();
    if !dirs.is_empty() {
        dirs.extend(env_get(&env, LIBRARY_PATH));
        env_set(&mut env, LIBRARY_PATH, dirs.join(LIST_SEP));
    }
    env
}

/// The sample scenes the empty window offers, from PrismRT's `assets/scenes`: a package installs them
/// under `bin`, a build tree has them in its configuration folder.
pub fn sample_scenes_dir(prism: &Path) -> Option<PathBuf> {
    let dirs = [Some(prism.join("bin")), build_config_dir(prism)];
    dirs.into_iter().flatten().map(|d| d.join("assets").join("scenes")).find(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prismrt-viewer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(windows)]
    const SCRIPT: (&str, &str) = ("env_setup.bat", "@ping -n 300 127.0.0.1 >nul\r\n");
    #[cfg(unix)]
    const SCRIPT: (&str, &str) = ("env_setup.sh", "sleep 300\n");

    /// Says where it is, as the package's script does.
    #[cfg(windows)]
    const WORKING: &str = "@set \"PRISM_PKG=%~dp0\"\r\n";
    #[cfg(unix)]
    const WORKING: &str = "export PRISM_PKG=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)\"\n";

    #[test]
    fn a_program_finds_the_package_it_sits_in() {
        let (root, exe) = (temp("package"), std::env::consts::EXE_SUFFIX);
        let viewer = format!("prismrt-viewer{exe}");
        let contents = root.join("PrismRT Viewer.app").join("Contents");
        // The folder of the package, and the program in it or beside it.
        let windows = root.join("prismrt-viewer-1.1");
        let linux = root.join("prismrt-viewer 1.1");
        let places = [
            (&windows, windows.join(&viewer)),
            (&linux, linux.join("bin").join(&viewer)),
            (&contents.join("Resources"), contents.join("MacOS").join(&viewer)),
        ];
        for (pkg, program) in places {
            std::fs::create_dir_all(pkg.join("bin")).unwrap();
            std::fs::write(pkg.join(SCRIPT.0), "").unwrap();
            // The script alone is not a package.
            assert_eq!(find_package(&program), None);
            std::fs::write(pkg.join("bin").join(format!("PrismRT{exe}")), "").unwrap();
            assert_eq!(find_package(&program).as_ref(), Some(pkg), "{}", program.display());
        }
        // Not one that is only somewhere above.
        assert_eq!(find_package(&windows.join("a").join("b").join(&viewer)), None);
        assert_eq!(find_package(&root.join(&viewer)), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_build_tree_sets_what_its_programs_need() {
        let build = temp("tree");
        std::fs::create_dir_all(build.join("hydra").join("plugin")).unwrap();
        std::fs::write(
            build.join("prism-runtime.json"),
            r#"{"usdRoot": "../usd", "mdlSdkRoot": "", "materialXLibraries": "mtlx"}"#,
        )
        .unwrap();
        let usd = build.join("..").join("usd").join("lib");
        let ours = format!("{}{LIST_SEP}{}", usd.join("python").display(), usd.display());
        let env = |given: &[(&str, &str)]| {
            build_env(&build, true, given.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()).unwrap()
        };
        let plain = env(&[]);
        assert_eq!(env_get(&plain, "PYTHONPATH"), Some(ours.clone()), "an empty entry would be the working folder");
        assert_eq!(env_get(&plain, LIBRARY_PATH), Some(build.join("hydra").join("plugin").display().to_string()));
        assert_eq!(env_get(&plain, "PRISM_DEVICE").as_deref(), Some("cpu"));
        assert_eq!(env_get(&plain, "PRISM_MDL_SDK_ROOT"), None);
        // What is set already stays, or is searched after the tree's folders.
        let given = env(&[("PYTHONPATH", "/mine"), ("PRISM_MATERIALX_LIBRARY_PATH", "/mtlx"), ("OCIO", "/my.ocio")]);
        assert_eq!(env_get(&given, "PYTHONPATH"), Some(format!("{ours}{LIST_SEP}/mine")));
        assert_eq!(env_get(&given, "PXR_MTLX_STDLIB_SEARCH_PATHS").as_deref(), Some("/mtlx"));
        assert_eq!(env_get(&given, "OCIO").as_deref(), Some("/my.ocio"));
        assert_eq!(build_env(&build.join("missing"), true, Vec::new()).map(|_| ()), Some(()), "a parent's file counts");
        std::fs::remove_dir_all(&build).unwrap();
        assert_eq!(build_env(&build, true, Vec::new()).map(|_| ()), None);
    }

    #[test]
    fn an_environment_script_that_hangs_is_stopped_with_a_message() {
        let pkg = temp("env");
        std::fs::write(pkg.join(SCRIPT.0), SCRIPT.1).unwrap();
        let t0 = std::time::Instant::now();
        let e = package_env(&pkg, true, Duration::from_secs(1)).unwrap_err();
        assert_eq!(
            e,
            "Setting up the PrismRT environment did not finish within 1 s and was stopped. Open the file again to retry."
        );
        assert!(t0.elapsed() < Duration::from_secs(120));
        // The program that the script waited for ends a moment later, and this can be its working folder.
        assert!(hydra_viewport_ipc_rune::testing::wait(|| std::fs::remove_dir_all(&pkg).is_ok()));
    }

    #[test]
    fn a_package_folder_may_have_any_name() {
        let root = temp("name");
        let pkg = root.join("Jos\u{e9} \u{65e5}\u{672c}");
        std::fs::create_dir(&pkg).unwrap();
        std::fs::write(pkg.join(SCRIPT.0), WORKING).unwrap();
        let env = package_env(&pkg, true, helper::ENV_LIMIT).unwrap();
        assert!(env_get(&env, PKG_VAR).is_some_and(|p| same_folder(&p, &pkg)));
        assert_eq!(env_get(&env, "PRISM_DEVICE").as_deref(), Some("cpu"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Names with what `cmd.exe` gives a meaning. `OS` is a variable that Windows always sets.
    const CMD_NAMES: [&str; 12] = [
        "a^b",
        "a^^b ^",
        "%OS%",
        "100% %OS% %%OS%% %",
        "a&b & c",
        "wow! !OS!",
        "(x) y)",
        "it's; a, b=c",
        "  two  spaces",
        "@echo ~ `x` {y} [z] +#$",
        "Jos\u{e9} \u{65e5}\u{672c} \u{1f600}",
        "^&%OS%!(')",
    ];

    #[test]
    fn the_command_line_of_the_script_has_no_folder_name() {
        for name in CMD_NAMES {
            let pkg = Path::new("root").join(name);
            let cmd = script_command(Path::new("System32/cmd.exe"), &pkg, true);
            let args: Vec<_> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
            let line = r#"""%PRISMRT_VIEWER_ENV_SETUP%" >nul & echo PRISMRT_VIEWER_ENVIRONMENT& set""#;
            assert_eq!(args, ["/d", "/u", "/v:off", "/s", "/c", line]);
            let mut env: Vec<_> = cmd.get_envs().collect();
            env.sort();
            let script = pkg.join("env_setup.bat");
            assert_eq!(
                env,
                [
                    (SCRIPT_VAR.as_ref(), Some(script.as_os_str())),
                    ("PRISM_DEVICE".as_ref(), Some("cpu".as_ref())),
                    (PKG_VAR.as_ref(), None),
                ]
            );
            assert_eq!(cmd.get_current_dir(), Some(Path::new("System32")));
        }
    }

    #[test]
    fn the_system_s_own_cmd_is_taken() {
        let root = temp("system");
        assert_eq!(system_program(None, "cmd.exe"), Path::new("cmd.exe"));
        assert_eq!(system_program(Some(root.clone().into()), "cmd.exe"), Path::new("cmd.exe"));
        let exe = root.join("System32").join("cmd.exe");
        std::fs::create_dir(root.join("System32")).unwrap();
        std::fs::write(&exe, "").unwrap();
        assert_eq!(system_program(Some(root.clone().into()), "cmd.exe"), exe);
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn only_what_follows_the_marker_is_the_environment() {
        let env =
            "PRISMRT_VIEWER_ENVIRONMENT\r\n=C:=x\r\nA=1=2\r\nPrismRT_Viewer_Env_Setup=p\r\nB=Jos\u{e9} \u{65e5}\r\n";
        let expected = [("A", "1=2"), ("B", "Jos\u{e9} \u{65e5}")].map(|(k, v)| (k.to_string(), v.to_string()));
        // A text before it can have a folder's name with a `=`, and an odd number of bytes.
        for before in
            [wide(""), wide("'\\\\server\\a=b'\r\nCMD.EXE was started there.\r\n"), b"'\\\\s\\a=b'\r\n".to_vec()]
        {
            assert_eq!(printed_env(&[before, wide(env)].concat()), expected);
        }
        assert_eq!(printed_env(&wide("A=1\r\n")), []);
        assert_eq!(printed_env(b""), []);
    }

    #[test]
    fn the_first_line_of_the_errors_is_read_in_both_encodings() {
        let text = "\r\n  Acc\u{e8}s refus\u{e9}. \r\nmore\r\n";
        for errors in [wide(text), text.as_bytes().to_vec()] {
            assert_eq!(first_line(&errors).as_deref(), Some("Acc\u{e8}s refus\u{e9}."));
        }
        assert_eq!(first_line(b" \r\n"), None);
        assert_eq!(first_line("\u{e9}".repeat(1000).as_bytes()).unwrap().chars().count(), 300);
    }

    #[test]
    fn the_package_s_folder_is_known_in_other_spellings() {
        let root = temp("same");
        let (pkg, other) = (root.join("Package"), root.join("other"));
        std::fs::create_dir(&pkg).unwrap();
        std::fs::create_dir(&other).unwrap();
        let text = pkg.display().to_string();
        for same in [
            text.clone(),
            format!("{text}{}", std::path::MAIN_SEPARATOR),
            other.join("../Package").display().to_string(),
        ] {
            assert!(same_folder(&same, &pkg), "{same}");
        }
        for wrong in [other.display().to_string(), root.display().to_string(), String::new(), "Package".into()] {
            assert!(!same_folder(&wrong, &pkg), "{wrong}");
        }
        std::fs::remove_dir_all(&root).unwrap();
        // The texts alone, where nothing is there to look at.
        assert!(same_folder(&text, &pkg));
        assert_eq!(same_folder(&text.to_uppercase(), &pkg), cfg!(windows));
        let share = Path::new(r"\\server\share\Package");
        assert_eq!(same_folder(r"\\SERVER\Share\package\", share), cfg!(windows));
    }

    #[test]
    fn a_script_that_did_not_do_its_work_is_reported() {
        let pkg = temp("work");
        let elsewhere = std::env::temp_dir();
        let scripts = if cfg!(windows) {
            [
                String::new(),
                "@echo no such drive 1>&2\r\n@exit /b 1\r\n".into(),
                format!("@set \"PRISM_PKG={}\"\r\n", elsewhere.display()),
            ]
        } else {
            [
                String::new(),
                "echo no such drive >&2; return 1\n".into(),
                format!("export PRISM_PKG='{}'\n", elsewhere.display()),
            ]
        };
        for (script, why) in scripts.iter().zip(["", ": no such drive", ""]) {
            std::fs::write(pkg.join(SCRIPT.0), script).unwrap();
            let e = package_env(&pkg, true, helper::ENV_LIMIT).unwrap_err();
            assert_eq!(e, format!("{}{why}", setup_failed(&pkg)), "{script}");
        }
        std::fs::remove_dir_all(&pkg).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn cmd_runs_the_script_of_a_folder_with_any_name() {
        let root = temp("cmd");
        // Clearing a variable that is not set leaves an error level, as in the package's own script.
        let script =
            format!("{WORKING}@set \"PV_TEST_DEVICE=%PRISM_DEVICE%\"\r\n@echo A=B\r\n@set \"PV_TEST_NONE=\"\r\n");
        // What the viewer has, what the script sets and what `cmd.exe` adds.
        let mut known: Vec<String> = std::env::vars_os().map(|(k, _)| k.to_string_lossy().to_uppercase()).collect();
        known.extend(
            [PKG_VAR, "PV_TEST_DEVICE", "PRISM_DEVICE", "COMSPEC", "PATH", "PATHEXT", "PROMPT"].map(String::from),
        );
        let check = |pkg: &Path| {
            let env = package_env(pkg, true, helper::ENV_LIMIT).unwrap();
            assert!(env_get(&env, PKG_VAR).is_some_and(|p| same_folder(&p, pkg)), "{}", pkg.display());
            assert_eq!(env_get(&env, "PV_TEST_DEVICE").as_deref(), Some("cpu"));
            for (name, _) in &env {
                assert!(known.contains(&name.to_uppercase()), "{name:?} is no variable, in {}", pkg.display());
            }
        };
        for name in CMD_NAMES {
            let pkg = root.join(name);
            std::fs::create_dir(&pkg).unwrap();
            std::fs::write(pkg.join(SCRIPT.0), &script).unwrap();
            check(&pkg);
            // The same folder as a network path, where this user may open the drive's share.
            let share = pkg.to_str().unwrap().replacen(":\\", "$\\", 1);
            let share = PathBuf::from(format!("\\\\localhost\\{share}"));
            if share.is_dir() {
                check(&share);
            } else {
                eprintln!("network path: skipped, {} cannot be opened", share.display());
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_host_of_a_package_gets_its_library_folders() {
        let pkg = temp("libraries");
        for d in ["usd/lib", "lib"] {
            std::fs::create_dir_all(pkg.join(d)).unwrap();
        }
        let ours = format!("{}:{}", pkg.join("usd").join("lib").display(), pkg.join("lib").display());
        let env = with_library_dirs(vec![("LD_LIBRARY_PATH".to_string(), "/opt/x".to_string())], &pkg);
        assert_eq!(env_get(&env, "LD_LIBRARY_PATH"), Some(format!("{ours}:/opt/x")));
        let env = with_library_dirs(Vec::new(), &pkg);
        assert_eq!(env_get(&env, "LD_LIBRARY_PATH"), Some(ours));
        std::fs::remove_dir_all(&pkg).unwrap();
    }

    #[test]
    fn a_wrong_package_folder_is_named() {
        let root = temp("wrong");
        // Without the script, the system's own words follow.
        for (dir, more) in [(root.join("missing"), false), (root.clone(), true)] {
            let e = package_env_cached(&dir, true).unwrap_err();
            let named = format!(
                "The PrismRT environment could not be set up: {} has no working env_setup script",
                dir.display()
            );
            assert!(if more { e.starts_with(&format!("{named}: ")) } else { e == named }, "{e}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
