//! The About window: what this program is, what is running, the project's pages and the licence texts of the package.

use crate::app::app;
use crate::options::opts;
use crate::plain_text::{Line, Style, decode, plain_text};
use crate::state::Stage;
use crate::theme::{self, Pal};
use crate::ui::HEADER_H;
use crate::ui::controls::{bold, cell, icon_button, label, muted, outline_button, over_window, popup, segmented, ts};
use crate::ui::icons::{CLOSE, COPY, ICON_SMALL, icon};
use crate::window::S;
use crate::{VERSION, app_menu, package, scene};
use rune::{Align, Color, El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const LICENSE: &str = include_str!("../LICENSE");
const NOTICE: &str = include_str!("../NOTICE");

/// The package's own list of its parts.
const NOTICES: &str = "THIRD_PARTY_NOTICES.md";

const LINKS: [(&str, &str); 4] = [
    ("Website", "https://joaovbs96.github.io/prism-rt/"),
    ("Documentation", "https://joaovbs96.github.io/prism-rt/viewer/"),
    ("Source code", "https://github.com/joaovbs96/prism-rt"),
    ("Report a problem", "https://github.com/joaovbs96/prism-rt/issues"),
];

/// The window's state; closing it gives everything back.
#[derive(Default)]
pub struct About {
    pub open: bool,
    /// The licences show instead of the first view.
    licences: bool,
    /// The PrismRT build of the package.
    build: Option<String>,
    /// What PrismRT and the system say about themselves; kept when the window closes.
    asked: Asked,
    copied: bool,
    /// The address the browser did not take.
    unopened: Option<&'static str>,
    /// The package's licence files and their names, or why there are none; None while the folder is read.
    files: Option<Result<Vec<(PathBuf, String)>, String>>,
    /// The file on show; None is this program's own licence.
    chosen: Option<PathBuf>,
    lines: Option<Arc<Vec<Line>>>,
}

/// The answers of a worker thread that runs once, at the viewer's start.
#[derive(Default)]
struct Asked {
    system: Option<String>,
    prism: Prism,
}

#[derive(Default)]
enum Prism {
    #[default]
    Waiting,
    NotAvailable,
    Known(Built),
}

/// A PrismRT as `PrismRT --version` describes it.
#[derive(Default, Debug, PartialEq)]
struct Built {
    version: String,
    commit: String,
    date: String,
    compiler: String,
    platform: String,
    devices: String,
    /// Names and versions, as they are printed.
    libraries: Vec<(String, String)>,
}

/// The known libraries in the window's order, by the names that PrismRT prints; any other one follows them.
const LIBRARIES: [&str; 9] =
    ["OpenUSD", "MaterialX", "MDL SDK", "OpenColorIO", "OpenImageIO", "Embree", "OIDN", "OpenSubdiv", "oneTBB"];

/// How long the window says that it reads the versions before it says that they are not available. A busy
/// computer needs several seconds to start a program.
const VERSIONS_WAIT: Duration = Duration::from_secs(30);

const READING: &str = "Reading…";
const NOT_AVAILABLE: &str = "not available";

pub fn open(s: &mut S) {
    s.menu = None;
    if !s.about.open {
        let asked = std::mem::take(&mut s.about.asked);
        s.app_menu.refresh();
        s.about = About { open: true, build: prismrt_build(opts().pkg.as_deref()), asked, ..Default::default() };
    }
}

fn close(s: &mut S) {
    s.about = About { asked: std::mem::take(&mut s.about.asked), ..Default::default() };
}

fn show_licences(s: &mut S) {
    s.about.licences = true;
    if s.about.files.is_none() {
        choose(s, None);
        let dir = opts().pkg.as_ref().map(|d| d.join("licenses"));
        read(move || Read::Files(list(dir.as_deref())));
    }
}

fn choose(s: &mut S, file: Option<PathBuf>) {
    s.about.lines = None;
    match (&file, &opts().pkg) {
        (Some(f), Some(pkg)) => {
            let (f, path) = (f.clone(), pkg.join("licenses").join(f));
            read(move || {
                let lines = match std::fs::read(path) {
                    Ok(b) => plain_text(&f, &decode(b)),
                    Err(e) => plain_text(Path::new(""), &format!("This file cannot be read: {e}")),
                };
                Read::Text(f, lines)
            });
        }
        _ => {
            s.about.lines =
                Some(Arc::new(plain_text(Path::new(""), &format!("{}\n\n{}", NOTICE.trim_end(), LICENSE.trim_end()))))
        }
    }
    s.about.chosen = file;
}

/// What a worker thread has read for the window.
enum Read {
    Files(Result<Vec<(PathBuf, String)>, String>),
    Text(PathBuf, Vec<Line>),
    System(String),
    Prism(Option<Built>),
}

static READ: Mutex<Vec<Read>> = Mutex::new(Vec::new());
static STEP: Mutex<Option<String>> = Mutex::new(None);

fn read(f: impl FnOnce() -> Read + Send + 'static) {
    std::thread::spawn(move || tell(f()));
}

fn tell(r: Read) {
    READ.lock().unwrap().push(r);
    app().wake();
}

/// Asks the system for its name and PrismRT for its versions, in the environment that a render of it gets.
pub fn ask(pkg: Option<PathBuf>, cpu: bool) {
    tell(Read::System(system()));
    let prism = move || {
        let dir = pkg?;
        let env = Some(package::prism_env_cached(&dir, cpu).ok()?);
        built(&scene::Pkg { dir, env }.version_text()?)
    };
    in_time(prism, VERSIONS_WAIT, |b| tell(Read::Prism(b)));
}

/// Passes on what `f` finds. When it needs longer than `limit`, that is nothing at first and its answer later: a
/// program behind it is never ended by force.
fn in_time<T: Send + 'static>(
    f: impl FnOnce() -> Option<T> + Send + 'static,
    limit: Duration,
    mut then: impl FnMut(Option<T>),
) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    let first = rx.recv_timeout(limit);
    let late = matches!(first, Err(mpsc::RecvTimeoutError::Timeout));
    then(first.ok().flatten());
    if late && let Ok(Some(t)) = rx.recv() {
        then(Some(t));
    }
}

/// Reads the text of `PrismRT --version`; None when it is another text.
fn built(t: &str) -> Option<Built> {
    let mut lines = t.lines();
    let mut b = Built { version: lines.next()?.strip_prefix("PrismRT ")?.trim().into(), ..Default::default() };
    let mut libraries = false;
    for l in lines {
        if libraries && l.starts_with(' ') {
            b.libraries.extend(
                l.trim().rsplit_once(' ').map(|(name, version)| (name.trim().to_string(), version.to_string())),
            );
            continue;
        }
        let Some((name, value)) = l.split_once(':') else { continue };
        libraries = name == "dependencies";
        let value = value.trim().to_string();
        match name {
            "commit" => {
                (b.commit, b.date) =
                    value.rsplit_once(", ").map_or((value.clone(), String::new()), |(c, d)| (c.into(), d.into()))
            }
            "compiler" => b.compiler = value,
            "platform" => b.platform = value,
            "devices" => b.devices = value,
            _ => {}
        }
    }
    b.libraries.sort_by_key(|(name, _)| LIBRARIES.iter().position(|l| l == name).unwrap_or(LIBRARIES.len()));
    Some(b)
}

/// The operating system and its version.
#[cfg(windows)]
fn system() -> String {
    let mut cmd = crate::helper::command(&package::reg_exe());
    cmd.args(["query", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion"]);
    let out = crate::helper::output(&mut cmd, "Reading the system's name", crate::helper::SYSTEM_LIMIT);
    windows_name(&out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default())
}

/// The name from the registry's values. Windows 11 begins with build 22000, and its `ProductName` still says 10.
#[cfg(windows)]
fn windows_name(t: &str) -> String {
    let get = |name: &str| {
        t.lines()
            .find_map(|l| l.trim().strip_prefix(name)?.trim_start().strip_prefix("REG_SZ"))
            .unwrap_or_default()
            .trim()
    };
    let (name, release, build) = (get("ProductName"), get("DisplayVersion"), get("CurrentBuild "));
    let name = if build.parse().is_ok_and(|b: u32| b >= 22000) {
        name.replacen("Windows 10", "Windows 11", 1)
    } else {
        name.into()
    };
    let name = if name.is_empty() { "Windows".into() } else { name };
    let build = if build.is_empty() { String::new() } else { format!("(build {build})") };
    [&name, release, &build].iter().filter(|p| !p.is_empty()).map(|p| p.to_string()).collect::<Vec<_>>().join(" ")
}

/// The operating system and its version.
#[cfg(target_os = "macos")]
fn system() -> String {
    let mut cmd = crate::helper::command(Path::new("/usr/bin/sw_vers"));
    let out =
        crate::helper::output(cmd.arg("-productVersion"), "Reading the system's version", crate::helper::SYSTEM_LIMIT);
    format!("macOS {}", out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default())
        .trim_end()
        .into()
}

/// The distribution's name and the kernel's version.
#[cfg(all(unix, not(target_os = "macos")))]
fn system() -> String {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let release = read("/etc/os-release");
    let name = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map_or("Linux", |n| n.trim_matches('"'));
    format!("{name} (Linux {})", read("/proc/sys/kernel/osrelease").trim())
}

/// A scripted step: `open`, `licences`, or `file=<part of a file's name>`.
pub fn step(arg: &str) {
    *STEP.lock().unwrap() = Some(arg.to_string());
    app().wake();
}

/// Takes over scripted steps and what was read; true when the window changes.
pub fn poll(s: &mut S) -> bool {
    let (step, done) = (STEP.lock().unwrap().take(), std::mem::take(&mut *READ.lock().unwrap()));
    let changed = step.is_some() || !done.is_empty();
    for r in done {
        match r {
            Read::Files(f) if s.about.licences => s.about.files = Some(f),
            // Another text may have been chosen since.
            Read::Text(f, lines) if s.about.chosen.as_ref() == Some(&f) => s.about.lines = Some(Arc::new(lines)),
            Read::System(name) => s.about.asked.system = Some(name),
            Read::Prism(b) => s.about.asked.prism = b.map_or(Prism::NotAvailable, Prism::Known),
            _ => {}
        }
    }
    if let Some(step) = step {
        open(s);
        if step == "licences" {
            show_licences(s);
        } else if let Some(part) = step.strip_prefix("file=") {
            let file = files(s).iter().map(|f| &f.0).find(|f| f.to_string_lossy().contains(part)).cloned();
            choose(s, file);
        }
    }
    changed
}

fn files(s: &S) -> &[(PathBuf, String)] {
    match &s.about.files {
        Some(Ok(f)) => f,
        _ => &[],
    }
}

/// Every file below the licence folder: the notices, the files next to them, then the subfolders'.
fn list(dir: Option<&Path>) -> Result<Vec<(PathBuf, String)>, String> {
    fn walk(root: &Path, sub: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in std::fs::read_dir(root.join(sub))? {
            let e = e?;
            let path = sub.join(e.file_name());
            if e.path().is_dir() { walk(root, &path, out)? } else { out.push(path) }
        }
        Ok(())
    }
    let dir = dir
        .filter(|d| d.is_dir())
        .ok_or("The licence texts of the third-party software come with the viewer's package.")?;
    let mut out = Vec::new();
    walk(dir, Path::new(""), &mut out).map_err(|e| format!("The package's licence folder cannot be read: {e}"))?;
    out.sort_by_cached_key(|f| {
        (f.to_str() != Some(NOTICES), f.components().count() > 1, f.to_string_lossy().to_lowercase())
    });
    let names = names(&out.iter().map(|f| file_name(f)).collect::<Vec<_>>());
    Ok(out.into_iter().zip(names).collect())
}

/// Names for the list; files that would share one keep their file names.
fn names(files: &[String]) -> Vec<String> {
    let mut names: Vec<String> = files.iter().map(|f| short_name(f)).collect();
    loop {
        let twice: Vec<usize> = (0..files.len())
            .filter(|&i| {
                names[i] != files[i]
                    && names.iter().enumerate().any(|(k, n)| k != i && n.eq_ignore_ascii_case(&names[i]))
            })
            .collect();
        if twice.is_empty() {
            return names;
        }
        for i in twice {
            names[i] = files[i].clone();
        }
    }
}

/// `zlib-LICENSE.txt` is `zlib`: no extension of a text, no licence at the end.
fn short_name(file: &str) -> String {
    if file == NOTICES {
        return "Third-party notices".into();
    }
    let name = [".txt", ".md", ".html", ".rst"].iter().find_map(|e| file.strip_suffix(e)).unwrap_or(file);
    let part = ["LICENSE", "LICENCE"].iter().find_map(|l| name.strip_suffix(l)?.strip_suffix(['-', '_', '/']));
    part.filter(|p| !p.is_empty()).unwrap_or(name).into()
}

const LOCAL_BUILD: &str = "local build";

/// The version and commit in the package's VERSION.txt (the commit, then `version <x.y.z>`).
fn prismrt_build(dir: Option<&Path>) -> Option<String> {
    let dir = dir?;
    if package::is_build(dir) {
        return Some(LOCAL_BUILD.into());
    }
    let t = std::fs::read_to_string(dir.join("VERSION.txt")).ok()?;
    let (commit, version) = t.trim().split_once('\n')?;
    Some(format!("{} ({})", version.trim().strip_prefix("version ")?, commit.trim()))
}

/// PrismRT and its libraries, as far as they are known: the host tells its OpenUSD once it is up.
fn versions(s: &S) -> Vec<(String, String)> {
    let host = app().core.lock().unwrap().versions.map(|(_, usd)| format!("{}.{:02}", usd / 100, usd % 100));
    let mut out = Vec::new();
    let Prism::Known(b) = &s.about.asked.prism else {
        out.extend(s.about.build.clone().map(|b| ("PrismRT".into(), b)));
        out.extend(host.map(|v| ("OpenUSD".into(), v)));
        if let Prism::NotAvailable = s.about.asked.prism {
            out.push(("Libraries".into(), NOT_AVAILABLE.into()));
        }
        return out;
    };
    let local = if s.about.build.as_deref() == Some(LOCAL_BUILD) { format!(", {LOCAL_BUILD}") } else { String::new() };
    out.push(("PrismRT".into(), format!("{} ({}){local}", b.version, b.commit.replace(" (modified)", ", modified"))));
    for (name, version) in &b.libraries {
        // Another OpenUSD in the host is a mixed installation.
        let other = host
            .as_ref()
            .filter(|h| name == "OpenUSD" && *h != version)
            .map_or(String::new(), |h| format!(", host {h}"));
        out.push((library(name).into(), format!("{version}{other}")));
    }
    out
}

/// The name that the window shows for a library.
fn library(name: &str) -> &str {
    if name == "OIDN" { "Open Image Denoise" } else { name }
}

/// The versions in the window. A part that is not known has its row all the same, so nothing moves when it comes.
fn version_rows(s: &S) -> Vec<(String, String)> {
    let known = versions(s);
    let missing = match s.about.asked.prism {
        Prism::Known(_) => return known,
        Prism::Waiting => READING,
        Prism::NotAvailable => NOT_AVAILABLE,
    };
    let row = |name: &str| (name.to_string(), known.iter().find(|r| r.0 == name).map_or(missing, |r| &r.1).to_string());
    std::iter::once("PrismRT").chain(LIBRARIES.map(library)).map(row).collect()
}

fn machine(s: &S) -> Vec<(String, String)> {
    let device = (s.snap.stage != Stage::Empty).then(|| ("Device".into(), s.snap.device.clone()));
    let frames = (!s.snap.frames.is_empty()).then(|| ("Frames".into(), s.snap.frames.into()));
    device.into_iter().chain(frames).chain(s.about.asked.system.clone().map(|n| ("System".into(), n))).collect()
}

/// The lines for a report: versions, the device, the way of the frames and the system, no paths.
fn details(s: &S) -> String {
    let mut rows = versions(s);
    rows.extend(machine(s));
    if let Prism::Known(b) = &s.about.asked.prism {
        let more = [
            ("Commit date", &b.date),
            ("Compiler", &b.compiler),
            ("Platform", &b.platform),
            ("Built for the devices", &b.devices),
        ];
        rows.extend(more.into_iter().filter(|(_, v)| !v.is_empty()).map(|(n, v)| (n.into(), v.clone())));
    }
    if let Some((commands, _)) = app().core.lock().unwrap().versions {
        rows.push(("Host commands".into(), format!("version {commands}")));
    }
    rows.into_iter()
        .fold(format!("PrismRT Viewer {VERSION} (preview)"), |t, (name, value)| format!("{t}\n{name}: {value}"))
}

fn open_link(s: &mut S, url: &'static str, tx: &mut Tx) {
    let sent = tx.open_url_then(url, move |s: &mut S, r, _: &mut Tx| s.about.unopened = r.err().map(|_| url));
    s.about.unopened = sent.err().map(|_| url);
}

const ABOUT_W: f32 = 760.0;
const ABOUT_H: f32 = 540.0;
/// The space between the button for the application menu and the next part.
const MENU_GAP: f32 = 12.0;

pub fn view(s: &S, p: &Pal, window: (f32, f32)) -> El {
    // Below the header: the window's own buttons are drawn over everything there.
    let menu = app_menu::height(s);
    let menu = if menu > 0.0 { menu + MENU_GAP } else { 0.0 };
    let (w, h) = (ABOUT_W.min(window.0 - 24.0), (ABOUT_H + menu).min(window.1 - HEADER_H - 24.0));
    let title = row()
        .key("about-title")
        .h(HEADER_H)
        .w_full()
        .pl(16.0)
        .pr(10.0)
        .center_y()
        .child(segmented(
            p,
            "about-view",
            false,
            [
                cell("About", !s.about.licences, |s, _| s.about.licences = false),
                cell("Licences", s.about.licences, |s, _| show_licences(s)),
            ],
        ))
        .child(el().grow(1.0))
        .child(icon_button(p, "about-close", "Close", CLOSE, |s: &mut S, _| close(s)));
    let body = if s.about.licences { licences(s, p, w) } else { first(s, p, (w, h - HEADER_H - 1.0)) };
    let dialog = popup(p, "about", 10.0)
        .role("dialog")
        .label("About PrismRT Viewer")
        .modal(true, close)
        .w(w)
        .h(h)
        .clip_rounded(10.0)
        .child(title)
        .child(line(p))
        .child(body.w_full().grow(1.0).min_h(0.0));
    over_window(p, "about-backdrop", HEADER_H, dialog)
}

fn line(p: &Pal) -> El {
    el().w_full().h(1.0).fill(p.border)
}

/// The first view in the space it has. What its groups leave free is shared out between them; in a small window the
/// logo, the text and the spaces are smaller, and it scrolls when that is not enough.
fn first(s: &S, p: &Pal, (w, h): (f32, f32)) -> El {
    let large = w >= 700.0 && h >= 470.0;
    let (padding, gap, logo_h, title, body) =
        if large { (24.0, 10.0, 56.0, 20.0, 14.0) } else { (16.0, 3.0, 25.0, 18.0, 13.0) };
    let logo = if p.dark { &s.logo_white } else { &s.logo_black };
    let copyright = NOTICE.lines().nth(1).unwrap_or_default();
    let mut c = col()
        .w_full()
        .min_h(h)
        .padding(padding)
        .gap(gap)
        .justify_between()
        .items_center()
        .child(el().size(logo_h * 640.0 / 141.0, logo_h).pixels(logo).label("PrismRT"))
        .child(
            row()
                .gap(10.0)
                .items_baseline()
                .child(bold("PrismRT Viewer", title, p))
                .child(text(format!("{VERSION} (preview)")).font(ts(body, 400.0)).color(p.text).selectable(true)),
        )
        .child(
            col()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(text(format!("Opens {}, Mitsuba and MaterialX files and shows them rendered by PrismRT, a physically based path tracer.", scene::format_names(scene::offered()))).font(ts(body, 400.0)).color(p.text).w(600.0_f32.min(w - 2.0 * padding)).wrap().align(Align::Center))
                .child(muted(format!("{copyright}. Apache License 2.0."), 12.0, p).w_full().wrap().align(Align::Center)),
        )
        .child(line(p));
    let between = if large { 8.0 } else { 4.0 };
    let list = |rows: &[(String, String)], names: f32| {
        rows.iter().fold(col().grow(1.0).min_w(0.0).gap(between), |c, (name, value)| {
            c.child(
                row().w_full().child(muted(name.clone(), 12.0, p).w(names)).child(
                    text(value.clone())
                        .font(ts(12.0, 400.0))
                        .color(if value == READING { p.muted } else { p.text })
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap()
                        .selectable(true),
                ),
            )
        })
    };
    // The short names are in the first of two columns, and the longest one is in the second.
    let (columns, short, long) = if w >= 560.0 { (2, 90.0, 130.0) } else { (1, 130.0, 130.0) };
    let versions = version_rows(s);
    let rows = versions.len().max(1 + LIBRARIES.len()).div_ceil(columns);
    let mut facts =
        row().key("about-versions").w_full().min_h(rows as f32 * (15.0 + between) - between).gap(24.0).items_start();
    for (i, part) in versions.chunks(rows).enumerate() {
        facts = facts.child(list(part, if i == 0 { short } else { long }));
    }
    let copy = outline_button(p, "about-copy")
        .px(12.0)
        .gap(8.0)
        .label("Copy details")
        .help("Copies the versions, the device, the way of the frames and the system, for a report")
        .on_press(|s: &mut S, tx: &mut Tx| {
            tx.copy(details(s));
            s.about.copied = true;
        })
        .child(icon(COPY, p.text, ICON_SMALL))
        .child(label(if s.about.copied { "Copied" } else { "Copy details" }, p));
    let mut machine = machine(s);
    if s.about.asked.system.is_none() {
        machine.push(("System".into(), READING.into()));
    }
    let machine = row().w_full().gap(16.0).center_y().child(list(&machine, short)).child(copy);
    c = c.child(col().w_full().gap(between).child(facts).child(machine)).child(line(p));
    if let Some(menu) = app_menu::control(s, p, "about-menu") {
        c = c.child(menu);
    }
    let mut links = row().w_full().flex_wrap().center().gap(8.0);
    for (name, url) in LINKS {
        links = links.child(
            outline_button(p, name)
                .role("link")
                .label(name)
                .help(url)
                .px(12.0)
                .on_press(move |s: &mut S, tx: &mut Tx| open_link(s, url, tx))
                .child(text(name).font(ts(13.0, 400.0)).color(p.link)),
        );
    }
    c = c.child(links);
    if let Some(url) = s.about.unopened {
        c = c.child(
            text(format!("The browser did not open. The address is {url}"))
                .key("about-unopened")
                .font(ts(12.0, 500.0))
                .color(theme::error_text())
                .w_full()
                .wrap()
                .selectable(true),
        );
    }
    col().key("about-first").scroll(ScrollSpec::default()).child(c)
}

/// The list of texts beside the chosen one, above it in a narrow window.
fn licences(s: &S, p: &Pal, w: f32) -> El {
    let narrow = w < 560.0;
    let mut names = col()
        .key("about-files")
        .role("listbox")
        .label("Licence texts")
        .focus_group()
        .focus_follows()
        .padding(8.0)
        .gap(2.0)
        .scroll(ScrollSpec::default());
    names = if narrow { names.w_full().h(116.0) } else { names.w(230.0).h_full() };
    let ours = (None, "PrismRT Viewer".to_string());
    for (i, (file, name)) in
        std::iter::once(ours).chain(files(s).iter().map(|(f, n)| (Some(f.clone()), n.clone()))).enumerate()
    {
        let active = s.about.chosen == file;
        let help = file.as_deref().map_or_else(|| name.clone(), file_name);
        names = names.child(
            row()
                .key(format!("licence-{i}"))
                .role("option")
                .label(name.clone())
                .checked(active)
                .focusable(true)
                .help(help)
                .min_h(28.0)
                .px(10.0)
                .py(5.0)
                .center_y()
                .radius(6.0)
                .fill(if active { p.surface2 } else { Color::TRANSPARENT })
                .hover(p.hover)
                .on_press(move |s: &mut S, _: &mut Tx| choose(s, file.clone()))
                .child(text(name).font(ts(12.0, if active { 600.0 } else { 400.0 })).color(p.text).shrink().wrap()),
        );
    }
    let body = if narrow {
        col().child(names).child(line(p))
    } else {
        row().child(names).child(el().w(1.0).h_full().fill(p.border))
    };
    let note = match &s.about.files {
        None => "Reading the licence folder…".into(),
        Some(Ok(f)) => format!("PrismRT Viewer's licence and the {} files in the package's licence folder.", f.len()),
        Some(Err(e)) => e.clone(),
    };
    col()
        .key("about-licences")
        .child(body.w_full().grow(1.0).min_h(0.0).child(licence_text(s, p)))
        .child(line(p))
        .child(row().w_full().px(16.0).py(10.0).child(muted(note, 12.0, p).w_full().wrap()))
}

fn file_name(file: &Path) -> String {
    file.to_string_lossy().replace('\\', "/")
}

/// The chosen text under its file's name. Only the lines in view are laid out: a long file scrolls like a short one.
fn licence_text(s: &S, p: &Pal) -> El {
    let name = s.about.chosen.as_deref().map_or_else(|| "PrismRT Viewer".into(), file_name);
    let mut out = col().grow(1.0).min_w(0.0).min_h(0.0);
    if s.about.chosen.is_some() {
        out = out.child(
            row()
                .key("licence-file")
                .w_full()
                .px(16.0)
                .pt(12.0)
                .child(muted(name.clone(), 11.0, p).w_full().wrap().selectable(true)),
        );
    }
    let page = col()
        .key(format!("licence-text-{name}"))
        .role("document")
        .label(name)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(16.0)
        .py(12.0);
    let Some(lines) = s.about.lines.clone() else {
        return out.child(page.child(muted("Reading…", 12.0, p)));
    };
    let (p, shown) = (*p, lines.clone());
    let rows = col()
        .key("licence-lines")
        .w_full()
        .selection_group(true)
        .selection_color(Color::srgb(theme::DOT_REFINING).alpha(0.35))
        .growth(GrowthSpec::default())
        .virtual_rows(
            lines.len(),
            17.0,
            |_: &S, i| i.to_string().into(),
            move |_: &S, i| {
                let l = &shown[i];
                let font = match l.style {
                    Style::Prose => ts(12.0, 400.0),
                    Style::Heading => ts(13.0, 600.0),
                    Style::Fixed => ts(11.0, 400.0).mono(),
                };
                text(l.text.clone()).font(font).color(p.text).w_full().min_h(17.0).wrap().selectable(true)
            },
        )
        .virtual_rows_version(0)
        .virtual_document_copy(0, move |r| {
            let (a, b) = (r.start(), r.end());
            let mut out = String::new();
            for i in a.row_index()..=b.row_index() {
                let t = &lines.get(i)?.text;
                let from = if i == a.row_index() {
                    a.byte_offset()
                } else {
                    out.push('\n');
                    0
                };
                out += t.get(from..if i == b.row_index() { b.byte_offset() } else { t.len() })?;
            }
            Some(out)
        });
    out.child(page.focusable(true).scroll(ScrollSpec::default()).child(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    /// Runs the tool that writes the list: it needs Python 3.
    #[test]
    fn the_licence_list_names_tabler_icons() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-notices-{}", std::process::id()));
        let rustc = std::process::Command::new("rustc").arg("-vV").output().unwrap();
        let rustc = String::from_utf8(rustc.stdout).unwrap();
        let target = rustc.lines().find_map(|l| l.strip_prefix("host: ")).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/third_party_notices.py");
        let python = if cfg!(windows) { "python" } else { "python3" };
        let status = std::process::Command::new(python)
            .arg(script)
            .args(["--target", target, "--output"])
            .arg(&dir)
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        let notices = std::fs::read_to_string(dir.join("third-party-notices.txt")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        for part in
            ["- Tabler Icons 3.61.0 (MIT)", "Copyright (c) 2020-2026 Paweł Kuna", "Permission is hereby granted"]
        {
            assert!(notices.contains(part), "no {part}");
        }
    }

    #[test]
    fn every_licence_file_is_listed() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-licences-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("images").join("zlib")).unwrap();
        let names = [
            "THIRD_PARTY_NOTICES.md",
            "embree-LICENSE",
            "MDL-LICENSE.md",
            "Zlib é.txt",
            "images/png.html",
            "images/zlib/LICENSE",
        ];
        for n in names {
            std::fs::write(dir.join(n), "text").unwrap();
        }
        let found: Vec<String> = list(Some(&dir)).unwrap().into_iter().map(|f| file_name(&f.0)).collect();
        assert_eq!(found, names);
        std::fs::remove_dir_all(&dir).unwrap();
        for missing in [None, Some(dir.as_path())] {
            assert!(list(missing).unwrap_err().contains("come with the viewer's package"));
        }
    }

    /// The licence files of a Windows package.
    const PACKAGE: &str = "
        DXC-LICENSE.txt Embree-LICENSE.txt Embree-third-party-programs.txt MDL-SDK-LICENSE.md MDL-SDK-LICENSE_IMAGES.md MDL-SDK-LICENSE_THIRDPARTY.md
        MaterialX-LICENSE.txt MaterialX-THIRD-PARTY.md NVIDIA-OptiX-samples-LICENSE.txt OpenImageDenoise-LICENSE.txt
        OpenImageDenoise-third-party-programs-oneTBB.txt OpenImageDenoise-third-party-programs.txt OpenSubdiv-LICENSE.txt OpenUSD-LICENSE.txt
        OpenUSD-NOTICE.txt PrismRT-LICENSE.txt PrismRT-NOTICE.txt PrismRT-Viewer-LICENSE.txt PrismRT-Viewer-NOTICE.txt
        PrismRT-Viewer-Rust-COPYRIGHT-library.html PrismRT-Viewer-host-LICENSE.txt PrismRT-Viewer-host-NOTICE.txt PrismRT-Viewer-third-party-notices.txt
        PyOpenGL-LICENSE.txt PySide6-Qt-NOTICE.txt Python-LICENSE.txt Qt-GPL-3.0.txt Qt-LGPL-3.0.txt Qt-third-party-notices.txt StandardShaderBall-LICENCE.txt
        THIRD_PARTY_NOTICES.md Vulkan-Loader-LICENSE.txt embree-tinyobj-example-LICENSE.txt image-libraries/expat/COPYING image-libraries/fmt/LICENSE
        image-libraries/imath/LICENSE.md image-libraries/ktx/LICENSE.md image-libraries/ktx/LICENSES/Apache-2.0.txt
        image-libraries/ktx/LICENSES/BSD-1-Clause.txt image-libraries/ktx/LICENSES/BSD-2-Clause.txt image-libraries/ktx/LICENSES/BSD-3-Clause.txt
        image-libraries/ktx/LICENSES/BSL-1.0.txt image-libraries/ktx/LICENSES/CC-BY-3.0.txt image-libraries/ktx/LICENSES/CC-BY-4.0.txt
        image-libraries/ktx/LICENSES/CC0-1.0.txt image-libraries/ktx/LICENSES/LicenseRef-Cesium-Trademark-Terms.txt
        image-libraries/ktx/LICENSES/LicenseRef-ETCSLA.txt image-libraries/ktx/LICENSES/LicenseRef-HI-Trademark.txt
        image-libraries/ktx/LICENSES/LicenseRef-Kodak.txt image-libraries/ktx/LICENSES/LicenseRef-PNGSuite.txt image-libraries/ktx/LICENSES/LicenseRef-fmt.txt
        image-libraries/ktx/LICENSES/MIT.txt image-libraries/ktx/LICENSES/Zlib.txt image-libraries/libdeflate/COPYING image-libraries/libjpeg-turbo/LICENSE.md
        image-libraries/libjpeg-turbo/README.ijg image-libraries/libpng/LICENSE image-libraries/libpng/LICENSES/MIT-0.txt
        image-libraries/libpng/LICENSES/MIT.txt image-libraries/libwebp/COPYING image-libraries/libwebp/PATENTS image-libraries/minizip-ng/LICENSE
        image-libraries/opencolorio/LICENSE image-libraries/opencolorio/THIRD-PARTY.md image-libraries/openexr/LICENSE.md image-libraries/openexr/PATENTS
        image-libraries/openimageio/LICENSE.md image-libraries/openimageio/THIRD-PARTY.md image-libraries/openjph/LICENSE image-libraries/pystring/LICENSE
        image-libraries/robin-map/LICENSE image-libraries/tiff/LICENSE.md image-libraries/yaml-cpp/LICENSE image-libraries/zlib/LICENSE
        image-libraries/zstd/COPYING image-libraries/zstd/LICENSE nanobind-LICENSE.txt nlohmann-json-LICENSE.txt oidn-weights-LICENSE.txt oneTBB-LICENSE.txt
        oneTBB-third-party-programs.txt python/numpy-2.2.6-LICENSE.txt python/opencolorio-2.6.0-LICENSE tinygltf-LICENSE.txt tinyobjloader-LICENSE.txt
        usd-fileformats-LICENSE-2.0.txt usd-fileformats-fastfloat-LICENSE-APACHE usd-fileformats-fastfloat-LICENSE-MIT usd-fileformats-fmt-LICENSE.rst
        usd-fileformats-nlohmann-json-LICENSE.MIT usd-fileformats-tinygltf-LICENSE usdMitsuba-LICENSE usdMitsuba-NOTICE usdMitsuba-core-LICENSE
        usdMitsuba-core-NOTICE usdMitsuba-core-third_party-pugixml-LICENSE.md usdMitsuba-core-third_party-stb-LICENSE
        usdMitsuba-core-third_party-tinyexr-LICENSE usdMitsuba-core-third_party-tinyexr-OpenEXR-LICENSE usdMitsuba-core-third_party-tinyexr-deps-miniz-LICENSE
        usdMitsuba-core-third_party-tinyobjloader-LICENSE usdMitsuba-core-third_party-tinyobjloader-fast_float-LICENSE-APACHE
        usdMitsuba-core-third_party-tinyobjloader-fast_float-LICENSE-BOOST usdMitsuba-core-third_party-tinyobjloader-fast_float-LICENSE-MIT
        usdMitsuba-core-third_party-tinyply-LICENSE usdPbrt-LICENSE usdPbrt-NOTICE usdPbrt-core-LICENSE usdPbrt-core-NOTICE
        usdPbrt-core-third_party-pugixml-LICENSE.md usdPbrt-core-third_party-stb-LICENSE usdPbrt-core-third_party-tinyexr-LICENSE
        usdPbrt-core-third_party-tinyexr-OpenEXR-LICENSE usdPbrt-core-third_party-tinyexr-deps-miniz-LICENSE usdPbrt-core-third_party-tinyobjloader-LICENSE
        usdPbrt-core-third_party-tinyobjloader-fast_float-LICENSE-APACHE usdPbrt-core-third_party-tinyobjloader-fast_float-LICENSE-BOOST
        usdPbrt-core-third_party-tinyobjloader-fast_float-LICENSE-MIT usdPbrt-core-third_party-tinyply-LICENSE vk_oidn-LICENSE.txt vk_oidn-NOTICE.txt";

    #[test]
    fn every_licence_file_has_a_name_of_its_own() {
        let files: Vec<String> = PACKAGE.split_whitespace().map(String::from).collect();
        let found = names(&files);
        assert_eq!((files.len(), found.len()), (121, 121));
        for (file, name) in files.iter().zip(&found) {
            assert!(
                !name.is_empty() && !name.ends_with("LICENSE") && !name.ends_with(".txt") && !name.ends_with(".md"),
                "{file} is named {name}"
            );
            assert_eq!(found.iter().filter(|n| n.eq_ignore_ascii_case(name)).count(), 1, "{name}");
        }
        let name = |f: &str| found[files.iter().position(|x| x == f).unwrap()].as_str();
        assert_eq!(name("THIRD_PARTY_NOTICES.md"), "Third-party notices");
        assert_eq!(name("DXC-LICENSE.txt"), "DXC");
        assert_eq!(name("StandardShaderBall-LICENCE.txt"), "StandardShaderBall");
        assert_eq!(name("Embree-third-party-programs.txt"), "Embree-third-party-programs");
        assert_eq!(name("image-libraries/zlib/LICENSE"), "image-libraries/zlib");
        assert_eq!(name("python/opencolorio-2.6.0-LICENSE"), "python/opencolorio-2.6.0");
        assert_eq!(name("usd-fileformats-nlohmann-json-LICENSE.MIT"), "usd-fileformats-nlohmann-json-LICENSE.MIT");
    }

    #[test]
    fn files_that_would_share_a_name_keep_their_file_names() {
        let names = |f: &[&str]| names(&f.iter().map(|f| f.to_string()).collect::<Vec<_>>());
        assert_eq!(
            names(&["zlib-LICENSE.txt", "Zlib.md", "png-LICENSE", "LICENSE"]),
            ["zlib-LICENSE.txt", "Zlib.md", "png", "LICENSE"]
        );
        // The file name of one is the short name of another.
        assert_eq!(names(&["a", "a-LICENSE", "a-LICENSE-LICENSE"]), ["a", "a-LICENSE", "a-LICENSE-LICENSE"]);
    }

    #[test]
    fn the_details_hold_versions_and_no_path() {
        let dir = std::env::temp_dir().join(format!("prismrt-viewer-build-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(prismrt_build(Some(&dir)), None);
        std::fs::write(dir.join("VERSION.txt"), "1234abc\r\nversion 1.1.0\r\n").unwrap();
        let _app = crate::testing::one_app();
        let mut s = crate::window::init();
        s.about.build = prismrt_build(Some(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        s.snap.device = "Vulkan · Some GPU".into();
        assert_eq!(details(&s), format!("PrismRT Viewer {VERSION} (preview)\nPrismRT: 1.1.0 (1234abc)"));
        s.snap.stage = Stage::Converged;
        s.snap.frames = "through memory";
        app().core.lock().unwrap().versions = Some((1, 2611));
        let t = details(&s);
        assert_eq!(
            t,
            format!(
                "PrismRT Viewer {VERSION} (preview)\nPrismRT: 1.1.0 (1234abc)\nOpenUSD: 26.11\nDevice: Vulkan · Some GPU\nFrames: through memory\nHost commands: version 1"
            )
        );
        s.about.asked.prism = Prism::Known(built(VERSION_TEXT).unwrap());
        s.about.asked.system = Some("Some Linux (Linux 6.1)".into());
        let t = details(&s);
        let last = "\nDevice: Vulkan · Some GPU\nFrames: through memory\nSystem: Some Linux (Linux 6.1)\nCommit date: 2026-01-02\nCompiler: GCC 14.2.1\nPlatform: linux x64\nBuilt for the devices: cpu, vulkan\nHost commands: version 1";
        assert!(t.contains("\nMaterialX: 1.39.6\n") && t.ends_with(last), "{t}");
        assert!(!t.contains(['/', '\\']), "{t}");
    }

    const VERSION_TEXT: &str = "PrismRT 1.1.0
commit: 1234abc (modified), 2026-01-02
built: 2026-01-02T06:52:02Z
configuration: RelWithDebInfo
compiler: GCC 14.2.1
platform: linux x64
devices: cpu, vulkan
dependencies:
  oneTBB 2022.2.0
  New Library 7
  OpenUSD 26.11
  MDL SDK 2026.0.2
  OIDN 2.5.1
  MaterialX 1.39.6
3d inputs: usd usda obj
mdl sdk: /opt/mdl/libmdl_sdk.so
  version: 2026.0.2, build 391700.2276
";

    #[test]
    fn the_versions_are_read_from_prismrt() {
        let b = built(VERSION_TEXT).unwrap();
        assert_eq!(
            [&b.version, &b.commit, &b.date, &b.compiler, &b.platform, &b.devices],
            ["1.1.0", "1234abc (modified)", "2026-01-02", "GCC 14.2.1", "linux x64", "cpu, vulkan"]
        );
        let libraries: Vec<_> = b.libraries.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        assert_eq!(
            libraries,
            [
                ("OpenUSD", "26.11"),
                ("MaterialX", "1.39.6"),
                ("MDL SDK", "2026.0.2"),
                ("OIDN", "2.5.1"),
                ("oneTBB", "2022.2.0"),
                ("New Library", "7")
            ]
        );
        assert_eq!(built(&VERSION_TEXT.replace('\n', "\r\n")), Some(b));
        // An older text without the block, and what is no version text.
        let b = built(
            "PrismRT 1.0.0
commit: 1234abc, 2026-01-02
  OpenUSD 26.08
",
        )
        .unwrap();
        assert_eq!((b.version.as_str(), b.libraries.len()), ("1.0.0", 0));
        for t in [
            "",
            "error: no such option --version",
            "dependencies:
  OpenUSD 26.11",
        ] {
            assert_eq!(built(t), None);
        }
    }

    #[test]
    fn the_rows_follow_what_is_known() {
        let _app = crate::testing::one_app();
        let rows = |s: &S| versions(s).into_iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>();
        let mut s = crate::window::init();
        s.about.build = Some("1.1.0 (1234abc)".into());
        assert_eq!(rows(&s), ["PrismRT=1.1.0 (1234abc)"]);
        app().core.lock().unwrap().versions = Some((1, 2608));
        s.about.asked.prism = Prism::NotAvailable;
        assert_eq!(rows(&s), ["PrismRT=1.1.0 (1234abc)", "OpenUSD=26.08", "Libraries=not available"]);
        s.about.asked.prism = Prism::Known(built(VERSION_TEXT).unwrap());
        s.about.build = Some(LOCAL_BUILD.into());
        // The host runs with another OpenUSD.
        assert_eq!(
            rows(&s)[..4],
            [
                "PrismRT=1.1.0 (1234abc, modified), local build",
                "OpenUSD=26.11, host 26.08",
                "MaterialX=1.39.6",
                "MDL SDK=2026.0.2"
            ]
        );
        assert_eq!(rows(&s)[4..], ["Open Image Denoise=2.5.1", "oneTBB=2022.2.0", "New Library=7"]);
        app().core.lock().unwrap().versions = Some((1, 2611));
        assert_eq!(rows(&s)[1], "OpenUSD=26.11");
    }

    #[test]
    fn a_program_that_is_late_or_missing_is_no_error() {
        let none = scene::Pkg { dir: "no-such-package".into(), env: None };
        assert_eq!(none.version_text(), None);
        let mut seen = Vec::new();
        in_time(|| Some(0), Duration::from_secs(60), |t| seen.push(t));
        assert_eq!(seen, [Some(0)]);
        // This one ends only after the limit has passed.
        let (passed, late) = mpsc::channel();
        let mut seen = Vec::new();
        let slow = move || late.recv().ok();
        in_time(slow, Duration::from_millis(50), |t| {
            seen.push(t);
            let _ = passed.send(1);
        });
        assert_eq!(seen, [None, Some(1)]);
        let mut seen = Vec::new();
        in_time(|| None::<u8>, Duration::from_secs(60), |t| seen.push(t));
        assert_eq!(seen, [None]);
    }

    #[test]
    fn the_answers_stay_when_the_window_closes() {
        let _app = crate::testing::one_app();
        let mut s = crate::window::init();
        open(&mut s);
        s.about.asked.prism = Prism::Known(built(VERSION_TEXT).unwrap());
        close(&mut s);
        assert!(!s.about.open);
        open(&mut s);
        assert!(s.about.open && matches!(&s.about.asked.prism, Prism::Known(b) if b.version == "1.1.0"));
    }

    #[test]
    fn the_system_has_a_name_and_a_version() {
        let name = system();
        assert!(name.contains(|c: char| c.is_ascii_digit()) && !name.contains(['\n', '\r']), "{name}");
        #[cfg(windows)]
        {
            let t = |build: &str| {
                format!(
                    "\r\nHKEY_LOCAL_MACHINE\\x\r\n    CurrentBuildNumber    REG_SZ    1\r\n    CurrentBuild    REG_SZ    {build}\r\n    ProductName    REG_SZ    Windows 10 Pro\r\n    DisplayVersion    REG_SZ    25H2\r\n    UBR    REG_DWORD    0x1\r\n"
                )
            };
            assert_eq!(windows_name(&t("26200")), "Windows 11 Pro 25H2 (build 26200)");
            assert_eq!(windows_name(&t("19045")), "Windows 10 Pro 25H2 (build 19045)");
            assert_eq!(windows_name(""), "Windows");
        }
    }

    #[test]
    fn home_and_end_move_the_licence_text() {
        fn page(s: &S, cx: &mut rune::Cx<S>) -> El {
            view(s, &Pal::new(true), cx.window_size())
        }
        let one = crate::testing::one_app();
        one.show("a.usda");
        app().core.lock().unwrap().camera = "/World/Camera".into();
        let mut s = crate::window::init();
        open(&mut s);
        show_licences(&mut s);
        let mut rt = Runtime::new(s, page, (640.0, 480.0), Env::new(true, 1.0));
        rt.on_key = Some(crate::on_key);
        rt.frame(0.0);
        rt.update(|_, tx| tx.focus("licence-text-PrismRT Viewer", true));
        rt.frame(0.0);
        let shown =
            |rt: &Runtime<S>, t: &str| rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|x| x.contains(t)));
        for (key, first) in [(Key::End, false), (Key::Home, true)] {
            rt.key(KeyEvent::from(key));
            for _ in 0..5 {
                rt.frame(0.1);
            }
            assert_eq!(
                (shown(&rt, "Copyright 2025"), shown(&rt, LICENSE.trim_end().lines().last().unwrap())),
                (first, !first)
            );
        }
        assert_eq!(app().core.lock().unwrap().camera, "/World/Camera");
    }

    /// The first view ends at the window's lower edge with its padding, and nothing in it is cut off or covered,
    /// with a file and without one.
    #[test]
    fn the_first_view_fills_the_window_and_fits() {
        fn page(s: &S, cx: &mut rune::Cx<S>) -> El {
            view(s, &Pal::new(true), cx.window_size())
        }
        let _app = crate::testing::one_app();
        let sizes = [((1280.0, 800.0), 24.0), ((800.0, 600.0), 24.0), ((640.0, 480.0), 16.0)];
        for ((size, padding), device) in
            sizes.into_iter().flat_map(|s| [(s, None), (s, Some("GPU · Some Vendor Graphics Card 1234 Ti SUPER"))])
        {
            let mut s = crate::window::init();
            open(&mut s);
            s.about.build = Some(LOCAL_BUILD.into());
            s.about.asked.prism = Prism::Known(built(VERSION_TEXT).unwrap());
            s.about.asked.system = Some("Windows 11 Pro 25H2 (build 26200)".into());
            s.snap.stage = if device.is_some() { Stage::Converged } else { Stage::Empty };
            s.snap.device = device.unwrap_or_default().into();
            s.snap.frames = if device.is_some() { "shared on the graphics card" } else { "" };
            app().core.lock().unwrap().versions = device.map(|_| (1, 2611));
            let mut rt = Runtime::new(s, page, size, Env::new(true, 1.0));
            rt.frame(0.0);
            let all = rt.elements();
            let of =
                |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}"));
            let ([x, y, w, h], first) = (of("about").rect, of("about-first"));
            assert_eq!((w, h), (ABOUT_W.min(size.0 - 24.0), ABOUT_H.min(size.1 - HEADER_H - 24.0)));
            let last = of("Report a problem").rect;
            assert!(
                (y + h - last[1] - last[3] - padding).abs() < 1.0,
                "{size:?}, {device:?}: the links are at {last:?} in {:?}",
                [x, y, w, h]
            );
            // Under the logo, in the middle: the name and the version, on one line.
            let text =
                |t: &str| all.iter().find(|e| e.text.as_deref() == Some(t)).unwrap_or_else(|| panic!("no {t}")).rect;
            let (name, version) = (text("PrismRT Viewer"), text(&format!("{VERSION} (preview)")));
            assert!(
                name[0] + name[2] < version[0] && version[1] < name[1] + name[3] && name[1] < version[1] + version[3],
                "{size:?}: {name:?}, {version:?}"
            );
            assert!(
                (name[0] + version[0] + version[2] - 2.0 * x - w).abs() < 2.0,
                "{size:?}: {name:?}, {version:?} in {x} to {}",
                x + w
            );
            let shown =
                |e: &&rune::ElementInfo| e.text.is_some() || e.focusable || e.label.as_deref() == Some("PrismRT");
            let parts: Vec<_> =
                all.iter().filter(|e| e.path.starts_with(&first.path) && e.path != first.path).filter(shown).collect();
            assert!(parts.len() > 12 && parts.iter().any(|e| e.text.as_deref() == Some("PrismRT Viewer")));
            for (i, a) in parts.iter().enumerate() {
                let name = |e: &rune::ElementInfo| {
                    format!("{size:?}, {device:?}: {:?} at {:?}", e.text.as_ref().or(e.key.as_ref()), e.rect)
                };
                let r = a.rect;
                assert!(
                    r[0] >= x + padding
                        && r[0] + r[2] < x + w - padding + 1.0
                        && r[1] >= y + HEADER_H + padding
                        && r[1] + r[3] < y + h - padding + 1.0,
                    "{}",
                    name(a)
                );
                for b in &parts[i + 1..] {
                    let q = b.rect;
                    let apart =
                        r[0] + r[2] <= q[0] || q[0] + q[2] <= r[0] || r[1] + r[3] <= q[1] || q[1] + q[3] <= r[1];
                    assert!(apart || b.path.starts_with(&a.path), "{} covers {}", name(a), name(b));
                }
            }
        }
        app().core.lock().unwrap().versions = None;
    }

    /// Every part that is still read has its row, and nothing moves when its answer comes, late or never.
    #[test]
    fn what_is_still_read_has_its_place() {
        fn page(s: &S, cx: &mut rune::Cx<S>) -> El {
            view(s, &Pal::new(true), cx.window_size())
        }
        let _app = crate::testing::one_app();
        // In the smallest window only a package's build fits on one line.
        let (local, package) = ((LOCAL_BUILD, "1234abcde (modified)"), ("1.1.0 (1234abcde)", "1234abcde"));
        for (size, (build, commit)) in [((1280.0, 800.0), local), ((800.0, 600.0), local), ((640.0, 480.0), package)] {
            let mut s = crate::window::init();
            open(&mut s);
            s.about.build = Some(build.into());
            app().core.lock().unwrap().versions = Some((1, 2611));
            let mut rt = Runtime::new(s, page, size, Env::new(true, 1.0));
            // PrismRT and OpenUSD are known already, the other eight libraries come with PrismRT's answer.
            let known = Read::Prism(built(&VERSION_TEXT.replace("1234abc (modified)", commit)));
            let steps = [
                (None, 9, 0),
                (Some(Read::System("Windows 11 Pro".into())), 8, 0),
                (Some(Read::Prism(None)), 0, 8),
                (Some(known), 0, 0),
            ];
            let mut first = None;
            for (answer, reading, missing) in steps {
                READ.lock().unwrap().extend(answer);
                rt.update(|s, _| _ = poll(s));
                for _ in 0..5 {
                    rt.frame(0.1);
                }
                let all = rt.elements();
                let count = |t: &str| all.iter().filter(|e| e.text.as_deref() == Some(t)).count();
                assert_eq!((count(READING), count(NOT_AVAILABLE)), (reading, missing), "{size:?}");
                assert_eq!(
                    (count("PrismRT"), count("OpenUSD"), count("MaterialX"), count("System")),
                    (1, 1, 1, 1),
                    "{size:?}"
                );
                let of = |name: &str| {
                    all.iter().find(|e| e.key.as_deref() == Some(name) || e.text.as_deref() == Some(name)).unwrap().rect
                };
                let places = ["PrismRT", "OpenUSD", "MaterialX", "System", "about-copy", "Website"].map(of);
                assert_eq!(*first.get_or_insert(places), places, "{size:?}");
            }
            assert!(!details(&rt.state).contains(READING));
        }
        app().core.lock().unwrap().versions = None;
    }

    /// The window opens with F1 and with its step, its parts are reached with Tab, and Escape closes it.
    #[test]
    fn the_window_works_with_the_keyboard() {
        fn page(s: &S, cx: &mut rune::Cx<S>) -> El {
            cx.press_on_return();
            if s.about.open { view(s, &Pal::new(true), cx.window_size()) } else { el() }
        }
        let _app = crate::testing::one_app();
        let press = |rt: &mut Runtime<S>, key: Key| {
            rt.key(KeyEvent { key, mods: Mods::NONE });
            rt.frame(0.0);
        };
        let mut rt = Runtime::new(crate::window::init(), page, (400.0, 300.0), Env::new(true, 1.0));
        rt.on_key = Some(crate::on_key);
        rt.frame(0.0);
        press(&mut rt, Key::Function(1));
        assert!(rt.state.about.open);
        let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("about")).unwrap().rect;
        assert!(r[1] >= HEADER_H && r[1] + r[3] <= 300.0, "{r:?} is not below the header");
        let mut seen = Vec::new();
        for _ in 0..12 {
            press(&mut rt, Key::Tab);
            let Some(e) = rt.elements().into_iter().find(|e| e.focused) else { continue };
            assert!(
                e.rect[1] >= r[1] && e.rect[1] + e.rect[3] <= r[1] + r[3],
                "{:?} is out of view at {:?}",
                e.key,
                e.rect
            );
            let Some(k) = e.key else { continue };
            if k == "Website" && !seen.contains(&k) {
                press(&mut rt, Key::Enter);
                assert_eq!(rt.take_url_requests(), [LINKS[0].1]);
            }
            seen.push(k);
        }
        for k in ["about-close", "about-copy", "Website", "Documentation", "Source code", "Report a problem"] {
            assert!(seen.iter().any(|s| s == k), "Tab does not reach {k}: {seen:?}");
        }
        press(&mut rt, Key::Escape);
        assert!(!rt.state.about.open);

        step("licences");
        rt.update(|s, _| assert!(poll(s)));
        rt.frame(0.0);
        let shown =
            |rt: &Runtime<S>, t: &str| rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|x| x.contains(t)));
        assert!(rt.state.about.licences && shown(&rt, "Copyright") && shown(&rt, "Apache License"));
        press(&mut rt, Key::Escape);
        assert!(!rt.state.about.open && rt.state.about.lines.is_none());
    }
}
