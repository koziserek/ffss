//! What the desktop offers to do with files: the programs that open
//! their kind, and the actions that other programs added for it, as the
//! desktop's own file manager lists them in its menu.
//!
//! Both are files of text in the data folders of the desktop
//! (`/usr/share`, `~/.local/share`), read by [`crate::desktop`]:
//!
//! - A program is a file in `applications`. `MimeType` says the kinds of
//!   file it opens. The files `mimeapps.list` say what the user chose:
//!   the program that opens a kind first, the programs added for a kind,
//!   and the ones taken away from it.
//! - An action is in a service menu of KDE Plasma, a file in
//!   `kio/servicemenus`. Its `MimeType` says the kinds it is for
//!   (`image/*`, `all/allfiles`), `Actions` names its actions, and each
//!   of those has a group with a name and a command.
//!
//! A [`Catalog`] is all of them, read once. [`Catalog::offers`] is asked
//! with the files a menu is about, and gives what fits every one of
//! them. Both read the disk: they are called on a thread.
//!
//! Left out: a program that runs in a terminal, and an action that is to
//! show only while some other program runs, which nothing here can tell.
//! The actions that Plasma's file manager gets from libraries, not from
//! files of text, cannot be read at all: packing with Ark and sending to
//! a phone are of that kind.
//!
//! On macOS and Windows a catalog is empty: [`Sources::of_system`] names
//! no folder there.
//!
//! Written from the specifications of freedesktop.org (Desktop Entry,
//! MIME applications, base directories) and from KDE's description of
//! service menus.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::desktop::{self, About, Entry, Locale, MAIN};
use crate::mime::{self, Types};

/// Where the desktop keeps what it knows, and who reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    /// The data folders, the user's own first: a file in an earlier one
    /// stands for the file of that name in a later one.
    pub data: Vec<PathBuf>,
    /// The folders of settings, the user's own first.
    pub config: Vec<PathBuf>,
    /// The names of the desktop that runs, in lower case: `kde`.
    pub desktops: Vec<String>,
    /// The languages names are shown in.
    pub locale: Locale,
}

impl Sources {
    /// The folders of the desktop this machine runs. From a Flatpak they
    /// are asked of the system, whose settings the sandbox does not
    /// have. None on macOS and Windows, which have no such folders.
    pub fn of_system() -> Sources {
        if !cfg!(all(unix, not(target_os = "macos"))) {
            return Sources::default();
        }
        let names = [
            "XDG_DATA_HOME",
            "XDG_DATA_DIRS",
            "XDG_CONFIG_HOME",
            "XDG_CONFIG_DIRS",
            "XDG_CURRENT_DESKTOP",
        ];
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        let mut values: Vec<String> = names.iter().map(|name| var(name)).collect();
        if crate::host::in_flatpak() {
            // One line for each setting, in the order of `names`.
            let line = names.map(|name| format!("printf '%s\\n' \"${name}\""));
            match crate::host::asked(&line.join("; ")) {
                Some(said) => {
                    values = said.lines().map(str::to_owned).collect();
                    values.resize(names.len(), String::new());
                }
                // The sandbox's own are of no use: they name its folders.
                None => values = vec![String::new(); names.len()],
            }
        }
        let home = crate::places::home().unwrap_or_else(|| "/".into());
        let one = |value: &str, usual: &str| match value.is_empty() {
            true => home.join(usual),
            false => PathBuf::from(value),
        };
        let many = |value: &str, usual: &str| -> Vec<PathBuf> {
            let value = if value.is_empty() { usual } else { value };
            (value.split(':').filter(|dir| !dir.is_empty()))
                .map(|dir| crate::host::sandbox_path(Path::new(dir)))
                .collect()
        };
        let mut data = vec![one(&values[0], ".local/share")];
        data.extend(many(&values[1], "/usr/local/share:/usr/share"));
        let mut config = vec![one(&values[2], ".config")];
        config.extend(many(&values[3], "/etc/xdg"));
        Sources {
            data,
            config,
            desktops: (values[4].split(':').filter(|d| !d.is_empty()))
                .map(str::to_lowercase)
                .collect(),
            locale: Locale::of_system(),
        }
    }
}

/// Something of the desktop that can be started with files: a program,
/// or an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// What it is called in a menu.
    pub name: String,
    /// The command, as its file has it.
    exec: String,
    about: About,
    /// The folder its file wants it started in.
    dir: Option<PathBuf>,
    /// Whether it is a program, which is given the files also where its
    /// command names no place for them.
    program: bool,
}

impl Run {
    /// Starts it with `files`. It is started in the folder of the first
    /// of them unless its file names another, as the desktop's own file
    /// manager does. Returns once it was started.
    pub fn start(&self, files: &[PathBuf]) -> Result<(), String> {
        let dir = (self.dir.as_deref()).or_else(|| files.first().and_then(|f| f.parent()));
        for line in desktop::lines(&self.exec, files, &self.about, self.program) {
            crate::host::sh(&line, dir.filter(|dir| dir.is_dir()))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(|mut child| {
                    // It has to be waited for, or it stays a dead
                    // process of ffss's when it ends.
                    std::thread::spawn(move || child.wait());
                })
                .map_err(|e| format!("Could not start {}: {e}", self.name))?;
        }
        Ok(())
    }

    /// The commands it would run for `files`, for a test to look at.
    pub fn lines(&self, files: &[PathBuf]) -> Vec<String> {
        (desktop::lines(&self.exec, files, &self.about, self.program).iter())
            .map(|line| line.to_string_lossy().into_owned())
            .collect()
    }
}

/// An action of a service menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// The menu inside the menu that its file wants it in.
    pub submenu: Option<String>,
    pub run: Run,
}

/// What is offered for some files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offers {
    /// The programs that open them: first the one the desktop opens
    /// them with, then those made for just their kind, then those for a
    /// wider kind.
    pub programs: Vec<Run>,
    /// The actions for them, in the order of their files.
    pub actions: Vec<Action>,
}

impl Offers {
    pub fn is_empty(&self) -> bool {
        self.programs.is_empty() && self.actions.is_empty()
    }
}

/// A program, and the kinds of file it says it opens.
#[derive(Debug)]
struct Program {
    id: String,
    mimes: HashSet<String>,
    run: Run,
}

/// A service menu: the files it is for, and its actions.
#[derive(Debug)]
struct Menu {
    mimes: Vec<String>,
    excluded: Vec<String>,
    /// How many files it is for: one of these, if any are named.
    counts: Vec<usize>,
    min: Option<usize>,
    max: Option<usize>,
    actions: Vec<Action>,
}

/// What the files `mimeapps.list` say about one kind of file.
#[derive(Debug, Default)]
struct Chosen {
    /// The programs to open it with, the one wanted most first.
    first: Vec<String>,
    added: Vec<String>,
    removed: HashSet<String>,
}

/// All the desktop offers. See the module.
#[derive(Debug, Default)]
pub struct Catalog {
    types: Types,
    programs: Vec<Program>,
    menus: Vec<Menu>,
    chosen: HashMap<String, Chosen>,
}

impl Catalog {
    /// Reads all that `sources` name. Folders and files that are not
    /// there are passed over.
    pub fn read(sources: &Sources) -> Catalog {
        let mimes: Vec<PathBuf> = sources.data.iter().map(|d| d.join("mime")).collect();
        let types = Types::read(&mimes);
        let mut catalog = Catalog {
            types,
            ..Catalog::default()
        };
        let mut seen = HashSet::new();
        for dir in &sources.data {
            let mut files = Vec::new();
            desktop_files(&dir.join("applications"), "", 0, &mut files);
            for (id, file) in files {
                // A file of the user's stands for the system's of the
                // same name, also when it only says the program is gone.
                if !seen.insert(id.clone()) {
                    continue;
                }
                let found = Entry::read(&file).and_then(|e| program(&e, id, &file, sources));
                if let Some(mut program) = found {
                    program.mimes = (program.mimes.iter())
                        .map(|mime| catalog.types.listed(mime).to_owned())
                        .collect();
                    catalog.programs.push(program);
                }
            }
        }
        let mut seen = HashSet::new();
        for dir in &sources.data {
            for folder in ["kio/servicemenus", "kservices5/ServiceMenus"] {
                let mut files = Vec::new();
                desktop_files(&dir.join(folder), "", MAX_DEPTH, &mut files);
                for (id, file) in files {
                    if !seen.insert(id) {
                        continue;
                    }
                    let found = Entry::read(&file).and_then(|e| menu(&e, &file, sources));
                    catalog.menus.extend(found);
                }
            }
        }
        for file in choices(sources) {
            if let Some(entry) = Entry::read(&file) {
                catalog.choose(&entry);
            }
        }
        catalog
    }

    /// Takes in one `mimeapps.list`. They come with the one that counts
    /// most first: what an earlier one took away from a kind, a later
    /// one cannot add to it.
    fn choose(&mut self, entry: &Entry) {
        for (group, what) in [
            ("Added Associations", 1),
            ("Removed Associations", 2),
            ("Default Applications", 0),
        ] {
            for mime in entry.keys(group) {
                let ids = entry.list(group, &mime);
                let chosen = (self.chosen)
                    .entry(self.types.listed(&mime).to_owned())
                    .or_default();
                for id in ids {
                    match what {
                        0 if !chosen.first.contains(&id) => chosen.first.push(id),
                        1 if !chosen.removed.contains(&id) && !chosen.added.contains(&id) => {
                            chosen.added.push(id);
                        }
                        2 if !chosen.added.contains(&id) => {
                            chosen.removed.insert(id);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Whether there is an action for any kind of file.
    pub fn has_actions(&self) -> bool {
        !self.menus.is_empty()
    }

    /// What it knows of the types of files.
    pub fn types(&self) -> &Types {
        &self.types
    }

    /// Every program it has, as the name of its file (`gimp.desktop`)
    /// and what a menu calls it, in the order of those.
    pub fn programs(&self) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = (self.programs.iter())
            .map(|program| (program.id.clone(), program.run.name.clone()))
            .collect();
        all.sort_by_cached_key(|(id, name)| (name.to_lowercase(), id.clone()));
        all
    }

    /// The program whose file is called `id` (`gimp.desktop`).
    pub fn program(&self, id: &str) -> Option<&Run> {
        let found = self.programs.iter().find(|program| program.id == id);
        found.map(|program| &program.run)
    }

    /// The programs that open plain text, the one the desktop opens it
    /// with first: the text editors.
    pub fn text_editors(&self) -> Vec<Run> {
        self.programs_for(&[self.types.line(mime::TEXT)])
    }

    /// The type of the file at `path`. This asks the disk.
    pub fn type_of(&self, path: &Path) -> String {
        self.types.of(path)
    }

    /// What is offered for `files` together: the programs that open
    /// every one of them, and the actions that are for every one of them
    /// and for as many as they are. This asks the disk about each file.
    pub fn offers(&self, files: &[PathBuf]) -> Offers {
        if files.is_empty() || (self.programs.is_empty() && self.menus.is_empty()) {
            return Offers::default();
        }
        // Each kind once, with the kinds it also is.
        let mut lines: Vec<Vec<String>> = Vec::new();
        for file in files {
            let mime = self.types.of(file);
            if !lines.iter().any(|line| line[0] == self.types.listed(&mime)) {
                lines.push(self.types.line(&mime));
            }
        }
        Offers {
            programs: self.programs_for(&lines),
            actions: (self.menus.iter())
                .filter(|menu| menu.fits(&lines, files.len(), &self.types))
                .flat_map(|menu| menu.actions.iter().cloned())
                .collect(),
        }
    }

    /// The programs that open all the kinds `lines`, the best first.
    fn programs_for(&self, lines: &[Vec<String>]) -> Vec<Run> {
        // How far up from a kind a program was found, and whether the
        // user added it there: the nearer the better.
        let near = |program: &Program, line: &[String]| -> Option<(usize, bool)> {
            line.iter().enumerate().find_map(|(up, mime)| {
                let chosen = self.chosen.get(mime);
                if chosen.is_some_and(|c| c.removed.contains(&program.id)) {
                    return None;
                }
                let added = chosen.is_some_and(|c| c.added.contains(&program.id));
                (added || program.mimes.contains(mime)).then_some((up, !added))
            })
        };
        let mut found: Vec<((usize, bool), &Program)> = (self.programs.iter())
            .filter_map(|program| {
                let nears: Option<Vec<_>> = lines.iter().map(|l| near(program, l)).collect();
                Some((nears?.into_iter().max()?, program))
            })
            .collect();
        found.sort_by_cached_key(|(near, program)| (*near, program.run.name.to_lowercase()));
        // The one the desktop opens the kind with goes first, where all
        // the files are of one kind.
        if let [line] = lines {
            let first = (line.iter())
                .filter_map(|mime| self.chosen.get(mime))
                .flat_map(|chosen| chosen.first.iter())
                .find_map(|id| found.iter().position(|(_, program)| program.id == *id));
            if let Some(at) = first {
                let program = found.remove(at);
                found.insert(0, program);
            }
        }
        found.iter().map(|(_, p)| p.run.clone()).collect()
    }
}

impl Menu {
    /// Whether the menu is for `count` files of the kinds `lines`.
    fn fits(&self, lines: &[Vec<String>], count: usize, types: &Types) -> bool {
        if !self.counts.is_empty() && !self.counts.contains(&count) {
            return false;
        }
        if self.min.is_some_and(|min| count < min) || self.max.is_some_and(|max| count > max) {
            return false;
        }
        let names = |named: &[String], line: &[String]| {
            named.iter().any(|mime| match mime.as_str() {
                "all/all" => true,
                "all/allfiles" => line[0] != mime::FOLDER,
                // `image/*` is for what is an image itself. Held against
                // the wider kinds too, `application/*` would be for
                // every file.
                _ if mime.ends_with("/*") => line[0].starts_with(&mime[..mime.len() - 1]),
                _ => line.iter().any(|l| l == types.listed(mime)),
            })
        };
        (lines.iter()).all(|line| names(&self.mimes, line) && !names(&self.excluded, line))
    }
}

/// How deep the folders of `applications` are gone into.
const MAX_DEPTH: usize = 3;

/// Adds the `.desktop` files under `dir` to `found`, each with the name
/// it is known by: its path from `dir` with `-` between the folders.
/// Service menus are not looked for in folders (`depth` starts at the
/// limit for them).
fn desktop_files(dir: &Path, prefix: &str, depth: usize, found: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut here: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if name.ends_with(".desktop") {
            if path.is_file() {
                here.push((format!("{prefix}{name}"), path));
            }
        } else if depth < MAX_DEPTH && path.is_dir() {
            desktop_files(&path, &format!("{prefix}{name}-"), depth + 1, found);
        }
    }
    // The order of a folder on the disk is no order at all.
    here.sort();
    found.extend(here);
}

/// The files `mimeapps.list` that `sources` have, the one that counts
/// most first: the user's before the system's, and one for the desktop
/// that runs (`kde-mimeapps.list`) before the one for all.
fn choices(sources: &Sources) -> Vec<PathBuf> {
    let mut names: Vec<String> = (sources.desktops.iter())
        .map(|desktop| format!("{desktop}-mimeapps.list"))
        .collect();
    names.push("mimeapps.list".to_owned());
    let dirs = (sources.config.iter().cloned())
        .chain(sources.data.iter().map(|dir| dir.join("applications")));
    dirs.flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .collect()
}

/// The program that the file `file` describes, or `None` if it is none
/// to offer: not a program, taken away, not for this desktop, not
/// installed, or one that runs in a terminal.
fn program(entry: &Entry, id: String, file: &Path, sources: &Sources) -> Option<Program> {
    if entry.get(MAIN, "Type")? != "Application"
        || entry.is(MAIN, "Hidden")
        || entry.is(MAIN, "Terminal")
    {
        return None;
    }
    let among = |key: &str| {
        (entry.list(MAIN, key).iter()).any(|d| sources.desktops.contains(&d.to_lowercase()))
    };
    if (entry.has_key(MAIN, "OnlyShowIn") && !among("OnlyShowIn")) || among("NotShowIn") {
        return None;
    }
    if entry.get(MAIN, "TryExec").is_some_and(|p| !installed(&p)) {
        return None;
    }
    let name = entry.text(MAIN, "Name", &sources.locale)?;
    Some(Program {
        id,
        mimes: entry.list(MAIN, "MimeType").into_iter().collect(),
        run: Run {
            exec: entry.get(MAIN, "Exec").filter(|exec| !exec.is_empty())?,
            about: About {
                name: name.clone(),
                icon: entry.get(MAIN, "Icon"),
                file: file.to_owned(),
            },
            name,
            dir: entry.get(MAIN, "Path").map(PathBuf::from),
            program: true,
        },
    })
}

/// The service menu that the file `file` describes, or `None` if it has
/// nothing to offer here.
fn menu(entry: &Entry, file: &Path, sources: &Sources) -> Option<Menu> {
    if entry.is(MAIN, "Hidden")
        || entry.get(MAIN, "Type").is_some_and(|t| t != "Service")
        || entry.get(MAIN, "TryExec").is_some_and(|p| !installed(&p))
    {
        return None;
    }
    // Whether another program runs cannot be told here: an action that
    // is for then only is left out, since it would fail.
    if ["X-KDE-ShowIfRunning", "X-KDE-ShowIfDBusCall"]
        .iter()
        .any(|key| entry.has_key(MAIN, key))
    {
        return None;
    }
    // Only what is for files of this machine.
    let mut protocols = entry.list(MAIN, "X-KDE-Protocols");
    protocols.extend(entry.list(MAIN, "X-KDE-Protocol"));
    if !protocols.is_empty() && !protocols.iter().any(|p| p == "file") {
        return None;
    }
    // Older files name the kinds among the service types.
    let mut mimes = entry.list(MAIN, "MimeType");
    for key in ["X-KDE-ServiceTypes", "ServiceTypes"] {
        mimes.extend(entry.list(MAIN, key));
    }
    mimes.retain(|mime| mime.contains('/') && mime != "KonqPopupMenu/Plugin");
    let mut excluded = entry.list(MAIN, "X-KDE-ExcludeServiceTypes");
    excluded.extend(entry.list(MAIN, "ExcludeServiceTypes"));
    let number = |key: &str| entry.get(MAIN, key).and_then(|n| n.trim().parse().ok());
    let submenu = (entry.text(MAIN, "X-KDE-Submenu", &sources.locale)).filter(|s| !s.is_empty());
    let icon = entry.get(MAIN, "Icon");
    let actions: Vec<Action> = (entry.list(MAIN, "Actions").iter())
        .filter_map(|id| {
            let group = format!("Desktop Action {id}");
            let name = entry.text(&group, "Name", &sources.locale)?;
            Some(Action {
                submenu: submenu.clone(),
                run: Run {
                    exec: entry.get(&group, "Exec").filter(|exec| !exec.is_empty())?,
                    about: About {
                        name: name.clone(),
                        icon: entry.get(&group, "Icon").or_else(|| icon.clone()),
                        file: file.to_owned(),
                    },
                    name,
                    dir: None,
                    program: false,
                },
            })
        })
        .collect();
    (!mimes.is_empty() && !actions.is_empty()).then(|| Menu {
        mimes,
        excluded,
        counts: (entry.list(MAIN, "X-KDE-RequiredNumberOfUrls").iter())
            .filter_map(|n| n.parse().ok())
            .collect(),
        min: number("X-KDE-MinNumberOfUrls"),
        max: number("X-KDE-MaxNumberOfUrls"),
        actions,
    })
}

/// Whether the program `program` is there to be run: a path that
/// exists, or a name that one of the folders of `PATH` has. From a
/// Flatpak the folders of the system cannot be told, and a name counts
/// as there.
fn installed(program: &str) -> bool {
    let path = Path::new(program);
    if path.is_absolute() {
        return crate::host::sandbox_path(path).exists();
    }
    if crate::host::in_flatpak() {
        return true;
    }
    std::env::var_os("PATH")
        .is_some_and(|dirs| std::env::split_paths(&dirs).any(|dir| dir.join(program).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A machine's folders: the user's and the system's data, and the
    /// user's settings.
    struct Machine {
        dir: tempfile::TempDir,
        sources: Sources,
    }

    impl Machine {
        fn new() -> Machine {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path();
            let sources = Sources {
                data: vec![at.join("home/share"), at.join("usr/share")],
                config: vec![at.join("home/config")],
                desktops: vec!["kde".into()],
                locale: Locale::of(&["de_DE.UTF-8"]),
            };
            let machine = Machine { dir, sources };
            machine.write(
                "usr/share/mime/globs2",
                "50:image/png:*.png\n50:image/jpeg:*.jpg\n50:text/x-python:*.py\n\
                 50:text/plain:*.txt\n50:application/pdf:*.pdf\n",
            );
            machine.write("usr/share/mime/aliases", "image/x-png image/png\n");
            machine
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// A program of the system that opens the kinds `mimes`.
        fn program(&self, id: &str, name: &str, mimes: &str) {
            self.write(
                &format!("usr/share/applications/{id}.desktop"),
                &format!(
                    "[Desktop Entry]\nType=Application\nName={name}\n\
                     Exec={id} %F\nMimeType={mimes}\n"
                ),
            );
        }

        /// The files `names`, made in a folder of the machine.
        fn files(&self, names: &[&str]) -> Vec<PathBuf> {
            let at = self.dir.path().join("files");
            fs::create_dir_all(&at).unwrap();
            (names.iter())
                .map(|name| {
                    let path = at.join(name);
                    match name.ends_with('/') {
                        true => fs::create_dir_all(&path).unwrap(),
                        false => fs::write(&path, "x").unwrap(),
                    }
                    path
                })
                .collect()
        }

        fn offers(&self, names: &[&str]) -> Offers {
            Catalog::read(&self.sources).offers(&self.files(names))
        }

        fn programs(&self, names: &[&str]) -> Vec<String> {
            let offers = self.offers(names);
            offers.programs.into_iter().map(|p| p.name).collect()
        }

        fn actions(&self, names: &[&str]) -> Vec<String> {
            let offers = self.offers(names);
            offers.actions.into_iter().map(|a| a.run.name).collect()
        }
    }

    #[test]
    fn the_programs_for_a_kind_are_listed_the_nearest_first() {
        let machine = Machine::new();
        machine.program("gimp", "Gimp", "image/png;image/jpeg;");
        machine.program("viewer", "A viewer", "image/png;");
        machine.program("kate", "Kate", "text/plain;");
        machine.program("idle", "Idle", "text/x-python;");
        machine.program("hex", "Hex", "application/octet-stream;");
        assert_eq!(machine.programs(&["a.png"]), ["A viewer", "Gimp", "Hex"]);
        // A Python file is text too, and any file is bytes.
        assert_eq!(machine.programs(&["a.py"]), ["Idle", "Kate", "Hex"]);
        assert_eq!(machine.programs(&["a.txt"]), ["Kate", "Hex"]);
        // Only what opens every one of several files.
        assert_eq!(machine.programs(&["a.png", "b.jpg"]), ["Gimp", "Hex"]);
        assert_eq!(machine.programs(&["a.png", "a.txt"]), ["Hex"]);
        assert!(machine.programs(&["folder/"]).is_empty());
        assert!(machine.programs(&[]).is_empty());
    }

    #[test]
    fn the_text_editor_is_the_program_the_desktop_opens_text_with() {
        let machine = Machine::new();
        machine.program("kate", "Kate", "text/plain;");
        machine.program("gedit", "Gedit", "text/plain;");
        machine.program("gimp", "Gimp", "image/png;");
        let names =
            |c: &Catalog| -> Vec<String> { c.text_editors().into_iter().map(|p| p.name).collect() };
        assert_eq!(names(&Catalog::read(&machine.sources)), ["Gedit", "Kate"]);
        machine.write(
            "home/config/mimeapps.list",
            "[Default Applications]\ntext/plain=kate.desktop;\n",
        );
        assert_eq!(names(&Catalog::read(&machine.sources)), ["Kate", "Gedit"]);
        assert!(Catalog::default().text_editors().is_empty());
    }

    #[test]
    fn a_program_is_started_with_the_files() {
        let machine = Machine::new();
        machine.program("gimp", "Gimp", "image/png;");
        let files = machine.files(&["a.png", "b c.png"]);
        let offers = Catalog::read(&machine.sources).offers(&files);
        let wanted = format!("gimp '{}' '{}'", files[0].display(), files[1].display());
        assert_eq!(offers.programs[0].lines(&files), [wanted]);
    }

    #[test]
    fn what_the_user_chose_comes_first_and_what_they_took_away_is_gone() {
        let machine = Machine::new();
        machine.program("gimp", "Gimp", "image/png;");
        machine.program("viewer", "A viewer", "image/png;");
        machine.program("krita", "Krita", "image/png;");
        machine.program("kate", "Kate", "text/plain;");
        machine.write(
            "home/config/mimeapps.list",
            "[Default Applications]\nimage/x-png=gone.desktop;krita.desktop;\n\
             [Added Associations]\nimage/png=kate.desktop;\n\
             [Removed Associations]\nimage/png=viewer.desktop;\n",
        );
        // The system adds back what the user took away, in vain.
        machine.write(
            "usr/share/applications/mimeapps.list",
            "[Added Associations]\nimage/png=viewer.desktop;\n\
             [Default Applications]\nimage/png=gimp.desktop;\n",
        );
        assert_eq!(machine.programs(&["a.png"]), ["Krita", "Kate", "Gimp"]);
    }

    #[test]
    fn the_file_for_the_desktop_that_runs_counts_before_the_one_for_all() {
        let machine = Machine::new();
        machine.program("gimp", "Gimp", "image/png;");
        machine.program("krita", "Krita", "image/png;");
        machine.write(
            "home/config/mimeapps.list",
            "[Default Applications]\nimage/png=gimp.desktop\n",
        );
        machine.write(
            "home/config/kde-mimeapps.list",
            "[Default Applications]\nimage/png=krita.desktop\n",
        );
        assert_eq!(machine.programs(&["a.png"]), ["Krita", "Gimp"]);
    }

    #[test]
    fn a_program_that_is_not_to_be_offered_is_left_out() {
        let machine = Machine::new();
        let write = |id: &str, more: &str| {
            machine.write(
                &format!("usr/share/applications/{id}.desktop"),
                &format!(
                    "[Desktop Entry]\nType=Application\nName={id}\nExec={id} %f\n\
                     MimeType=image/png;\n{more}\n"
                ),
            );
        };
        write("plain", "");
        write("hidden", "Hidden=true");
        write("vim", "Terminal=true");
        write("gnome-only", "OnlyShowIn=GNOME;");
        write("kde-only", "OnlyShowIn=GNOME;KDE;");
        write("not-kde", "NotShowIn=KDE;");
        write("missing", "TryExec=/no/such/program");
        write("quiet", "NoDisplay=true");
        // The user took this one away, and changed that one.
        write("removed", "");
        machine.write(
            "home/share/applications/removed.desktop",
            "[Desktop Entry]\nHidden=true\n",
        );
        write("renamed", "");
        machine.write(
            "home/share/applications/renamed.desktop",
            "[Desktop Entry]\nType=Application\nName=Mine\nName[de]=Meins\n\
             Exec=mine %f\nMimeType=image/png;\n",
        );
        // In a folder, as the programs of KDE once were.
        machine.write(
            "usr/share/applications/kde4/old.desktop",
            "[Desktop Entry]\nType=Application\nName=old\nExec=old\nMimeType=image/png;\n",
        );
        machine.write(
            "home/config/mimeapps.list",
            "[Default Applications]\nimage/png=kde4-old.desktop\n",
        );
        assert_eq!(
            machine.programs(&["a.png"]),
            ["old", "kde-only", "Meins", "plain", "quiet"]
        );
    }

    const RESIZE: &str = "\
[Desktop Entry]
Type=Service
MimeType=image/*;
Actions=half;_SEPARATOR_;web;broken;
X-KDE-Submenu=Resize
X-KDE-Submenu[de]=Verkleinern

[Desktop Action half]
Name=To half the size
Name[de]=Auf die Hälfte
Icon=image
Exec=convert %f -resize 50% %f

[Desktop Action web]
Name=For the web
Exec=sh -c 'for f; do convert \"$f\" web-\"$f\"; done' _ %F

[Desktop Action broken]
Name=Without a command
";

    #[test]
    fn the_actions_for_a_kind_are_listed() {
        let machine = Machine::new();
        machine.write("usr/share/kio/servicemenus/resize.desktop", RESIZE);
        machine.write(
            "usr/share/kio/servicemenus/checksum.desktop",
            "[Desktop Entry]\nType=Service\nMimeType=all/allfiles;\nActions=sum;\n\
             X-KDE-ExcludeServiceTypes=application/pdf\n\
             [Desktop Action sum]\nName=Checksum\nExec=sha256sum %F\n",
        );
        // An older file, in the older folder, with its kinds elsewhere.
        machine.write(
            "home/share/kservices5/ServiceMenus/here.desktop",
            "[Desktop Entry]\nType=Service\n\
             X-KDE-ServiceTypes=KonqPopupMenu/Plugin,inode/directory\nActions=term\n\
             [Desktop Action term]\nName=Terminal here\nExec=konsole --workdir %f\n",
        );
        let offers = machine.offers(&["a.png"]);
        let names: Vec<&str> = offers.actions.iter().map(|a| a.run.name.as_str()).collect();
        assert_eq!(names, ["Checksum", "Auf die Hälfte", "For the web"]);
        assert_eq!(offers.actions[0].submenu, None);
        assert_eq!(offers.actions[1].submenu.as_deref(), Some("Verkleinern"));
        assert_eq!(machine.actions(&["a.txt"]), ["Checksum"]);
        assert!(machine.actions(&["a.pdf"]).is_empty());
        assert_eq!(machine.actions(&["folder/"]), ["Terminal here"]);
        // For every one of several files, or not at all.
        assert_eq!(machine.actions(&["a.png", "b.jpg"]).len(), 3);
        assert_eq!(machine.actions(&["a.png", "a.txt"]), ["Checksum"]);
        assert!(machine.actions(&["a.png", "folder/"]).is_empty());
    }

    #[test]
    fn an_action_is_run_with_the_files() {
        let machine = Machine::new();
        machine.write("usr/share/kio/servicemenus/resize.desktop", RESIZE);
        let files = machine.files(&["a.png", "it's.png"]);
        let offers = Catalog::read(&machine.sources).offers(&files);
        // As the shell is given them: the `'` of the second set off.
        let a = files[0].display().to_string();
        let b = files[1].display().to_string().replace('\'', "'\\''");
        // One that takes a single file is run once for each.
        assert_eq!(
            offers.actions[0].run.lines(&files),
            [
                format!("convert '{a}' -resize 50% '{a}'"),
                format!("convert '{b}' -resize 50% '{b}'"),
            ]
        );
        assert_eq!(
            offers.actions[1].run.lines(&files),
            [format!(
                "sh -c 'for f; do convert \"$f\" web-\"$f\"; done' _ '{a}' '{b}'"
            )]
        );
    }

    #[test]
    fn an_action_is_for_so_many_files() {
        let machine = Machine::new();
        let write = |name: &str, more: &str| {
            machine.write(
                &format!("usr/share/kio/servicemenus/{name}.desktop"),
                &format!(
                    "[Desktop Entry]\nType=Service\nMimeType=all/all;\nActions=a;\n{more}\n\
                     [Desktop Action a]\nName={name}\nExec=true %F\n"
                ),
            );
        };
        write("any", "");
        write("compare", "X-KDE-RequiredNumberOfUrls=2,3");
        write("many", "X-KDE-MinNumberOfUrls=2");
        write("few", "X-KDE-MaxNumberOfUrls=1");
        assert_eq!(machine.actions(&["a"]), ["any", "few"]);
        assert_eq!(machine.actions(&["a", "b"]), ["any", "compare", "many"]);
        assert_eq!(machine.actions(&["a", "b", "c", "d"]), ["any", "many"]);
    }

    #[test]
    fn an_action_that_cannot_be_offered_is_left_out() {
        let machine = Machine::new();
        let write = |at: &str, name: &str, more: &str| {
            machine.write(
                &format!("{at}/{name}.desktop"),
                &format!(
                    "[Desktop Entry]\nType=Service\nMimeType=all/all;\nActions=a;\n{more}\n\
                     [Desktop Action a]\nName={name}\nExec=true %F\n"
                ),
            );
        };
        let system = "usr/share/kio/servicemenus";
        write(system, "plain", "");
        write(system, "hidden", "Hidden=true");
        write(system, "remote", "X-KDE-Protocols=sftp,smb");
        write(system, "local", "X-KDE-Protocols=file,sftp");
        write(system, "while-running", "X-KDE-ShowIfRunning=kget");
        write(system, "missing", "TryExec=/no/such/program");
        // The user's file stands for the system's of the same name.
        write(system, "mine", "");
        write("home/share/kio/servicemenus", "mine", "Hidden=true");
        // Not in a folder inside the folder.
        write("usr/share/kio/servicemenus/more", "deeper", "");
        // A program is no service menu.
        machine.write(
            "usr/share/kio/servicemenus/app.desktop",
            "[Desktop Entry]\nType=Application\nMimeType=all/all;\nActions=a;\n\
             [Desktop Action a]\nName=app\nExec=true\n",
        );
        assert_eq!(machine.actions(&["a.png"]), ["local", "plain"]);
    }

    #[test]
    fn a_machine_without_a_desktop_offers_nothing() {
        let machine = Machine::new();
        let files = machine.files(&["a.png"]);
        assert!(Catalog::read(&machine.sources).offers(&files).is_empty());
        assert!(Catalog::read(&Sources::default()).offers(&files).is_empty());
    }

    #[test]
    fn the_folders_of_this_machine_are_named_on_linux_only() {
        let sources = Sources::of_system();
        match cfg!(all(unix, not(target_os = "macos"))) {
            true => assert!(sources.data.len() >= 2 && !sources.config.is_empty()),
            false => assert_eq!(sources, Sources::default()),
        }
        // Whatever this machine has is read without a failure.
        let catalog = Catalog::read(&sources);
        let _ = catalog.offers(&[std::env::temp_dir()]);
    }
}
