//! The viewer in the application menu of a Linux desktop: the package's `add_to_menu.sh` adds it and takes it out.

use crate::app::app;
use crate::theme::{self, Pal};
use crate::ui::controls::{label, outline_button, text_w, ts};
use crate::window::S;
use crate::{helper, logbuf, options};
use rune::{Align, El, Tx, col, text};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The script in the package, and the program that it names in the menu.
const SCRIPT: &str = "add_to_menu.sh";
const PROGRAM: &str = "prism_viewer.sh";
/// The entry in the user's data folder.
const ENTRY: &str = "applications/prismrt-viewer.desktop";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Absent,
    /// It starts this package.
    Ours,
    /// It starts another package that is still there.
    Other,
    /// What it starts is gone: the folder was moved or deleted.
    Lost,
}

impl Entry {
    /// What the button does about it.
    fn action(self) -> &'static str {
        match self {
            Entry::Absent => "Add to the application menu",
            Entry::Ours => "Remove from the application menu",
            Entry::Other => "Use this version in the application menu",
            Entry::Lost => "Repair the entry in the application menu",
        }
    }
}

/// The package's folder and the user's data folder.
#[derive(Clone)]
struct Place {
    package: PathBuf,
    data: PathBuf,
}

impl Place {
    /// None where there is no such menu, or no package with the script.
    fn find() -> Option<Self> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let package = options::own_package().filter(|d| d.join(SCRIPT).is_file() && d.join(PROGRAM).is_file())?;
        let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let data = folder("XDG_DATA_HOME").or_else(|| Some(folder("HOME")?.join(".local/share")))?;
        Some(Self { package, data })
    }

    fn entry(&self) -> Entry {
        let Ok(text) = std::fs::read(self.data.join(ENTRY)) else { return Entry::Absent };
        match program(&String::from_utf8_lossy(&text)) {
            Some(p) if p == self.package.join(PROGRAM).to_string_lossy() => Entry::Ours,
            Some(p) if Path::new(&p).is_file() => Entry::Other,
            _ => Entry::Lost,
        }
    }

    /// Runs the script. The error is what it says, or why it did not run.
    fn run(&self, remove: bool) -> Result<(), String> {
        let mut cmd = helper::command(Path::new("/bin/bash"));
        cmd.current_dir(&self.package).env("XDG_DATA_HOME", &self.data).arg(self.package.join(SCRIPT));
        if remove {
            cmd.arg("--remove");
        }
        let out = helper::output(&mut cmd, SCRIPT, helper::MENU_LIMIT).map_err(|e| match e.kind() {
            ErrorKind::TimedOut => format!("{SCRIPT} did not finish and was stopped"),
            _ => format!("{SCRIPT} did not start: {e}"),
        })?;
        if out.status.success() {
            return Ok(());
        }
        // On one line, and not longer than the window has room for.
        let said = String::from_utf8_lossy(&out.stderr).split_whitespace().collect::<Vec<_>>().join(" ");
        let said: String = said.chars().take(300).collect();
        Err(if said.is_empty() { format!("{SCRIPT} failed: {}", out.status) } else { said })
    }
}

/// The program that a desktop entry starts. Its `Exec` line has two layers: the escapes of every value, then the
/// quotes with escapes of their own, in which `%%` is a percent sign.
fn program(entry: &str) -> Option<String> {
    let value = entry.lines().find_map(|l| l.strip_prefix("Exec="))?;
    let mut plain = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        plain.push(match c {
            '\\' => match chars.next()? {
                's' => ' ',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            },
            c => c,
        });
    }
    let Some(quoted) = plain.strip_prefix('"') else {
        return plain.split_whitespace().next().map(|p| p.replace("%%", "%"));
    };
    let mut path = String::new();
    let mut chars = quoted.chars();
    loop {
        match chars.next()? {
            '"' => return Some(path.replace("%%", "%")),
            '\\' => path.push(chars.next()?),
            c => path.push(c),
        }
    }
}

/// What the window knows about the menu.
pub struct AppMenu {
    place: Option<Place>,
    entry: Entry,
    /// The script runs.
    busy: bool,
    said: Option<Result<String, String>>,
}

impl AppMenu {
    pub fn new() -> Self {
        let place = Place::find();
        let entry = place.as_ref().map_or(Entry::Absent, Place::entry);
        Self { place, entry, busy: false, said: None }
    }

    /// Looks at the entry again: something else may have changed it.
    pub fn refresh(&mut self) {
        if let (Some(place), false) = (&self.place, self.busy) {
            (self.entry, self.said) = (place.entry(), None);
        }
    }
}

/// What a run of the script came to, for the window to take over.
static DONE: Mutex<Option<Result<String, String>>> = Mutex::new(None);

fn press(s: &mut S) {
    let m = &mut s.app_menu;
    let Some(place) = m.place.clone().filter(|_| !m.busy) else { return };
    let remove = m.entry == Entry::Ours;
    (m.busy, m.said) = (true, None);
    std::thread::spawn(move || {
        let done = place.run(remove).map(|()| {
            let now = if remove { "no longer" } else { "now" };
            format!("PrismRT Viewer is {now} in your application menu.")
        });
        if let Err(e) = &done {
            logbuf::mark_error();
            logbuf::log(&format!("application menu: {e}"));
        }
        *DONE.lock().unwrap() = Some(done);
        app().wake();
    });
}

/// Takes over the end of a run; true when the window changes.
pub fn poll(s: &mut S) -> bool {
    let Some(done) = DONE.lock().unwrap().take() else { return false };
    let m = &mut s.app_menu;
    m.busy = false;
    m.refresh();
    m.said = Some(done.map_err(|e| format!("The application menu was not changed: {e}")));
    true
}

const WIDTH: f32 = 520.0;
const GAP: f32 = 8.0;
const LINE: f32 = 18.0;

/// The height to allow for the button and its message; 0 without them.
pub fn height(s: &S) -> f32 {
    if s.app_menu.place.is_none() {
        return 0.0;
    }
    let lines = |t: &String| (text_w(t, ts(12.0, 500.0)) / (0.9 * WIDTH)).ceil();
    let said = s.app_menu.said.as_ref().map(|r| r.as_ref().unwrap_or_else(|e| e));
    32.0 + said.map_or(0.0, |t| GAP + LINE * lines(t))
}

/// The button, with what came of it; None where the viewer cannot be added to a menu.
pub fn control(s: &S, p: &Pal, key: &'static str) -> Option<El> {
    let m = &s.app_menu;
    m.place.as_ref()?;
    let name = if m.busy { "Changing the application menu…" } else { m.entry.action() };
    let button =
        outline_button(p, key).px(14.0).label(name).on_press(|s: &mut S, _: &mut Tx| press(s)).child(label(name, p));
    let c = col().w(WIDTH).items_center().gap(GAP).child(button);
    let Some(said) = &m.said else { return Some(c) };
    let (message, color) = match said {
        Ok(t) => (t, p.text),
        Err(e) => (e, theme::error_text()),
    };
    Some(c.child(text(message.clone()).font(ts(12.0, 500.0)).color(color).w_full().wrap().align(Align::Center)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Stage;
    use rune::{Env, Runtime};

    #[test]
    fn the_program_of_an_entry_is_read() {
        for (exec, want) in [
            (r#""/opt/a viewer/prism_viewer.sh" %f"#, Some("/opt/a viewer/prism_viewer.sh")),
            (r#""/a \\"b\\" \\$c \\`d\\` 100%%f \\\\s é/x" %f"#, Some(r#"/a "b" $c `d` 100%f \s é/x"#)),
            ("/opt/viewer %f", Some("/opt/viewer")),
            (r#""/no/end"#, None),
            ("", None),
        ] {
            let entry = format!("[Desktop Entry]\nName=PrismRT Viewer\nExec={exec}\nIcon=x\n");
            assert_eq!(program(&entry).as_deref(), want, "{exec}");
        }
        assert_eq!(program("[Desktop Entry]\nTryExec=a\n"), None);
    }

    /// A type without a definition would match no file; `model/mtl` is one of the desktop's own.
    #[test]
    fn the_entry_s_file_types_are_defined() {
        let entry = include_str!("../packaging/linux/prismrt-viewer.desktop");
        let types = include_str!("../packaging/linux/prismrt-viewer.xml");
        let named = entry.lines().find_map(|l| l.strip_prefix("MimeType=")).unwrap();
        let mut named: Vec<&str> = named.split_terminator(';').filter(|t| *t != "model/mtl").collect();
        let values = |start: &str| -> Vec<&str> {
            types.lines().filter_map(|l| l.trim().strip_prefix(start)?.split('"').next()).collect()
        };
        let mut defined = values("<mime-type type=\"");
        named.sort();
        defined.sort();
        assert_eq!(named, defined);
        let endings = values("<glob pattern=\"*.");
        assert_eq!(endings, ["usd", "usda", "usdc", "usdz", "mtlx"]);
        assert!(endings.iter().all(|e| crate::scene::kind_of(Path::new(&format!("a.{e}"))).is_some()));
    }

    #[cfg(unix)]
    fn place(name: &str) -> (PathBuf, Place) {
        // Without links, as the script sees its folder.
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let dir = temp.join(format!("prismrt-viewer-menu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let place = Place { package: dir.join("a package"), data: dir.join("data") };
        for folder in [place.package.clone(), dir.join("other"), place.data.join("applications")] {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(PROGRAM), "").unwrap();
        }
        (dir, place)
    }

    #[cfg(unix)]
    #[test]
    fn an_entry_is_ours_another_s_or_lost() {
        let (dir, place) = place("entry");
        assert_eq!(place.entry(), Entry::Absent);
        for (folder, want) in [("a package", Entry::Ours), ("other", Entry::Other), ("gone", Entry::Lost)] {
            let program = dir.join(folder).join(PROGRAM);
            std::fs::write(place.data.join(ENTRY), format!("Exec=\"{}\" %f\n", program.display())).unwrap();
            assert_eq!(place.entry(), want, "{folder}");
        }
        std::fs::write(place.data.join(ENTRY), "no entry").unwrap();
        assert_eq!(place.entry(), Entry::Lost);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A stand-in for the package's script.
    #[cfg(unix)]
    #[test]
    fn the_script_runs_and_its_error_is_told() {
        let (dir, place) = place("script");
        let script = |text: &str| std::fs::write(place.package.join(SCRIPT), text).unwrap();
        script(
            "printf 'Exec=\"%s/prism_viewer.sh\" %%f\\n' \"$PWD\" > \"$XDG_DATA_HOME/applications/prismrt-viewer.desktop\"",
        );
        assert_eq!((place.run(false), place.entry()), (Ok(()), Entry::Ours));
        script("test \"$1\" = --remove && rm \"$XDG_DATA_HOME/applications/prismrt-viewer.desktop\"");
        assert_eq!((place.run(true), place.entry()), (Ok(()), Entry::Absent));
        script("echo 'the folder is' >&2; echo '  read-only' >&2; exit 1");
        assert_eq!(place.run(false), Err("the folder is read-only".into()));
        script("exit 3");
        let error = place.run(false).unwrap_err();
        assert!(error.starts_with("add_to_menu.sh failed: ") && error.contains('3'), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_button_shows_only_with_a_script_on_the_start_page_and_in_the_about_window() {
        let _app = crate::testing::one_app();
        for (entry, said) in [
            (None, None),
            (Some(Entry::Absent), None),
            (Some(Entry::Lost), None),
            (Some(Entry::Ours), Some(Ok("PrismRT Viewer is now in your application menu.".to_string()))),
            (Some(Entry::Absent), Some(Err("a long reason ".repeat(20)))),
        ] {
            let mut s = crate::window::init();
            s.snap.stage = Stage::Empty;
            let place = entry.map(|_| Place { package: PathBuf::new(), data: PathBuf::new() });
            s.app_menu = AppMenu { place, entry: entry.unwrap_or(Entry::Absent), busy: false, said };
            let mut rt = Runtime::new(s, crate::ui::view, (1280.0, 800.0), Env::new(true, 1.0));
            rt.frame(0.0);
            let button = |rt: &Runtime<S>, key: &str| {
                rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| (e.rect, e.accessible_name))
            };
            let start = button(&rt, "empty-menu");
            assert_eq!(start.as_ref().and_then(|b| b.1.as_deref()), entry.map(Entry::action));
            // `open` would look at the entry again, which this test has not written.
            rt.state.about.open = true;
            rt.update(|_, _| {});
            rt.frame(0.1);
            let about = button(&rt, "about-menu");
            assert_eq!(about.as_ref().and_then(|b| b.1.as_deref()), entry.map(Entry::action));
            if let Some((r, _)) = about {
                let all = rt.elements();
                let of = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
                let (window, last) = (of("about"), of("Report a problem"));
                assert!(r[1] + r[3] < last[1] && last[1] + last[3] <= window[1] + window[3], "{r:?} {last:?}");
            }
        }
    }
}
