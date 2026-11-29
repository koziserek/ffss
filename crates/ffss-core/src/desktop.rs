//! The files a desktop of Linux describes a program or an action with
//! (`gimp.desktop`), and the command such a file says to run.
//!
//! A file is groups of keys: `[Desktop Entry]` and then lines of
//! `Key=value`. A key may be there once for each language
//! (`Name[de]=…`), and [`Locale`] says which of them the user reads. The
//! value of `Exec` is a command in which `%f` stands for a file, `%F` for
//! all the files, `%u` and `%U` for them as addresses: [`lines`] puts the
//! files in, and what it gives is run by the system's shell.
//!
//! The files are let through the shell because many are written for one:
//! the quoting the specification asks for is the shell's own between
//! double quotes, and a file made by hand often goes past it, with a
//! pipe or a `;`. Each path is put in so that the shell reads it as one
//! word whatever is in the name: between single quotes where the command
//! has none, and with what counts there set off where the command put
//! quotes around it.
//!
//! Written from the Desktop Entry specification of freedesktop.org.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The group that says what a file is about.
pub const MAIN: &str = "Desktop Entry";

/// A file of groups and keys, as it was read.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    groups: Vec<(String, Vec<(String, String)>)>,
}

impl Entry {
    /// Reads `text`. A line that is neither a group nor a key is passed
    /// over, as a comment is.
    pub fn parse(text: &str) -> Entry {
        let mut groups: Vec<(String, Vec<(String, String)>)> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                groups.push((name.to_owned(), Vec::new()));
            } else if let Some((key, value)) = line.split_once('=')
                && let Some((_, keys)) = groups.last_mut()
            {
                keys.push((key.trim_end().to_owned(), value.trim_start().to_owned()));
            }
        }
        Entry { groups }
    }

    /// Reads the file at `path`, or `None` when it cannot be read.
    pub fn read(path: &Path) -> Option<Entry> {
        // Not every file is UTF-8: an old one may have a name in Latin-1.
        let bytes = std::fs::read(path).ok()?;
        Some(Entry::parse(&String::from_utf8_lossy(&bytes)))
    }

    /// Whether the file has the group `group`.
    pub fn has(&self, group: &str) -> bool {
        self.groups.iter().any(|(name, _)| name == group)
    }

    /// Whether `group` has the key `key`.
    pub fn has_key(&self, group: &str, key: &str) -> bool {
        self.raw(group, key).is_some()
    }

    /// The keys of `group`, in the order they are written in.
    pub fn keys(&self, group: &str) -> Vec<String> {
        (self.groups.iter().filter(|(name, _)| name == group))
            .flat_map(|(_, keys)| keys.iter().map(|(key, _)| key.clone()))
            .collect()
    }

    /// The value of `key` in `group` as it is written.
    fn raw(&self, group: &str, key: &str) -> Option<&str> {
        let (_, keys) = self.groups.iter().find(|(name, _)| name == group)?;
        let (_, value) = keys.iter().find(|(k, _)| k == key)?;
        Some(value)
    }

    /// The value of `key` in `group`, as text.
    pub fn get(&self, group: &str, key: &str) -> Option<String> {
        self.raw(group, key).map(plain)
    }

    /// The value of `key` in `group` in the language of `locale`, or the
    /// one without a language.
    pub fn text(&self, group: &str, key: &str, locale: &Locale) -> Option<String> {
        (locale.0.iter())
            .find_map(|lang| self.raw(group, &format!("{key}[{lang}]")))
            .or_else(|| self.raw(group, key))
            .map(plain)
    }

    /// Whether `key` in `group` says `true`.
    pub fn is(&self, group: &str, key: &str) -> bool {
        self.raw(group, key) == Some("true")
    }

    /// The values of `key` in `group`, which holds several with `;`
    /// between them. Files of KDE also put a `,` there.
    pub fn list(&self, group: &str, key: &str) -> Vec<String> {
        let Some(raw) = self.raw(group, key) else {
            return Vec::new();
        };
        let mut list = Vec::new();
        let mut word = String::new();
        let mut chars = raw.chars();
        while let Some(c) = chars.next() {
            match c {
                // A `;` that is part of a value has a `\` before it.
                '\\' => match chars.next() {
                    Some(';') => word.push(';'),
                    Some(next) => {
                        word.push('\\');
                        word.push(next);
                    }
                    None => word.push('\\'),
                },
                ';' | ',' => list.push(std::mem::take(&mut word)),
                c => word.push(c),
            }
        }
        list.push(word);
        (list.iter().map(|word| plain(word.trim())))
            .filter(|word| !word.is_empty())
            .collect()
    }
}

/// A value without the marks it is written with: `\n` is a new line,
/// `\s` a space, `\\` one `\`.
fn plain(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => text.push(' '),
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('r') => text.push('\r'),
            Some('\\') => text.push('\\'),
            Some(other) => {
                text.push('\\');
                text.push(other);
            }
            None => text.push('\\'),
        }
    }
    text
}

/// The languages the user reads, the one wanted most first, each as a
/// key of a file names it: `de_AT`, `de`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Locale(Vec<String>);

impl Locale {
    /// The languages that `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG`
    /// say, as the system's own programs read them.
    pub fn of_system() -> Locale {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let one = (var("LC_ALL").or_else(|| var("LC_MESSAGES"))).or_else(|| var("LANG"));
        // `LANGUAGE` is a list, and counts only where a language is set.
        let many = match &one {
            Some(one) if !matches!(one.as_str(), "C" | "POSIX") => var("LANGUAGE"),
            _ => None,
        };
        let named: Vec<String> = match many {
            Some(many) => many.split(':').map(str::to_owned).collect(),
            None => one.into_iter().collect(),
        };
        Locale::of(&named.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// The languages that `names` say, each written as a setting of the
    /// system is: `de_AT.UTF-8@euro`. A file is asked for all of it
    /// first, then without the country, then without what follows `@`.
    pub fn of(names: &[&str]) -> Locale {
        let mut keys = Vec::new();
        for name in names {
            let (rest, modifier) = match name.split_once('@') {
                Some((rest, modifier)) => (rest, Some(modifier)),
                None => (*name, None),
            };
            let rest = rest.split('.').next().unwrap_or(rest);
            let (lang, country) = match rest.split_once('_') {
                Some((lang, country)) => (lang, Some(country)),
                None => (rest, None),
            };
            if lang.is_empty() || matches!(lang, "C" | "POSIX") {
                continue;
            }
            let found = [
                country
                    .zip(modifier)
                    .map(|(c, m)| format!("{lang}_{c}@{m}")),
                country.map(|c| format!("{lang}_{c}")),
                modifier.map(|m| format!("{lang}@{m}")),
                Some(lang.to_owned()),
            ];
            for key in found.into_iter().flatten() {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        Locale(keys)
    }
}

/// What a command may ask for beside the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    /// The name of the program, for `%c`.
    pub name: String,
    /// The name of its icon, for `%i`.
    pub icon: Option<String>,
    /// The file that describes it, for `%k`.
    pub file: PathBuf,
}

/// Where a `%f` stands in a command.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Quoted {
    No,
    Single,
    Double,
}

/// The commands that `exec` says to run for `files`, each a line for the
/// system's shell. A command that takes one file (`%f`, `%u`) is run
/// once for each of them; one that takes them all (`%F`, `%U`), or none,
/// is run once. With `add`, a command that names no place for files is
/// given them at its end: a program that is listed for a kind of file
/// takes one.
pub fn lines(exec: &str, files: &[PathBuf], about: &About, add: bool) -> Vec<OsString> {
    // The letters after a `%`. `%%` is a `%` and no code.
    let mut codes: Vec<char> = Vec::new();
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            codes.extend(chars.next());
        }
    }
    let takes = |c: char| codes.contains(&c);
    let (one, all) = (takes('f') || takes('u'), takes('F') || takes('U'));
    let mut exec = exec.to_owned();
    if !one && !all && add {
        exec.push_str(" %F");
    }
    match one && !all && files.len() > 1 {
        true => (files.iter())
            .map(|file| line(&exec, std::slice::from_ref(file), about))
            .collect(),
        false => vec![line(&exec, files, about)],
    }
}

/// One command, with `files` put in.
fn line(exec: &str, files: &[PathBuf], about: &About) -> OsString {
    let mut out: Vec<u8> = Vec::with_capacity(exec.len() + 64);
    let mut quoted = Quoted::No;
    let mut chars = exec.chars().peekable();
    let put = |out: &mut Vec<u8>, c: char| out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('\\', Quoted::No | Quoted::Double) => {
                // What follows a `\` is itself, also a quote.
                put(&mut out, c);
                if let Some(next) = chars.next() {
                    put(&mut out, next);
                }
            }
            ('\'', Quoted::No) => {
                quoted = Quoted::Single;
                put(&mut out, c);
            }
            ('\'', Quoted::Single) | ('"', Quoted::Double) => {
                quoted = Quoted::No;
                put(&mut out, c);
            }
            ('"', Quoted::No) => {
                quoted = Quoted::Double;
                put(&mut out, c);
            }
            ('%', _) => {
                // Only a letter is a code: `50% off` is as it is
                // written, though a file should say `%%` there.
                let Some(code) = chars.next_if(|c| c.is_ascii_alphabetic() || *c == '%') else {
                    out.push(b'%');
                    continue;
                };
                let word = |out: &mut Vec<u8>, bytes: &[u8]| quote(out, bytes, quoted);
                // Several words, with a space between them. Between
                // quotes they are one word to the shell anyway.
                let words = |out: &mut Vec<u8>, each: &dyn Fn(&Path) -> Vec<u8>| {
                    for (i, file) in files.iter().enumerate() {
                        if i > 0 {
                            out.push(b' ');
                        }
                        quote(out, &each(file), quoted);
                    }
                };
                match code {
                    '%' => out.push(b'%'),
                    'f' => words(&mut out, &|f| bytes(f.as_os_str())),
                    'F' => words(&mut out, &|f| bytes(f.as_os_str())),
                    'u' | 'U' => words(&mut out, &|f| address(f)),
                    'c' => word(&mut out, about.name.as_bytes()),
                    'k' => word(&mut out, &bytes(about.file.as_os_str())),
                    'i' => {
                        if let Some(icon) = &about.icon {
                            out.extend(b"--icon ");
                            word(&mut out, icon.as_bytes());
                        }
                    }
                    // The codes that are no longer used stand for
                    // nothing, and so does one that is not known.
                    _ => {}
                }
            }
            (c, _) => put(&mut out, c),
        }
    }
    text(out)
}

/// Adds `word` to a command so that the shell reads it as it is,
/// wherever in the command it comes to stand.
fn quote(out: &mut Vec<u8>, word: &[u8], quoted: Quoted) {
    match quoted {
        Quoted::No => {
            out.push(b'\'');
            quote(out, word, Quoted::Single);
            out.push(b'\'');
        }
        // Nothing counts between single quotes but the quote itself,
        // which ends them: it is put between two runs of them.
        Quoted::Single => {
            for b in word {
                match b {
                    b'\'' => out.extend(b"'\\''"),
                    b => out.push(*b),
                }
            }
        }
        Quoted::Double => {
            for b in word {
                if matches!(b, b'"' | b'\\' | b'$' | b'`') {
                    out.push(b'\\');
                }
                out.push(*b);
            }
        }
    }
}

/// The path `file` as an address: `file:///home/anna/a%20b.txt`.
fn address(file: &Path) -> Vec<u8> {
    let mut out = b"file://".to_vec();
    for b in bytes(file.as_os_str()) {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b);
            }
            b => out.extend(format!("%{b:02X}").as_bytes()),
        }
    }
    out
}

/// A name as the bytes the disk has for it.
fn bytes(name: &OsStr) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        name.as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        name.to_string_lossy().into_owned().into_bytes()
    }
}

/// The bytes of a command as what a program is started with.
fn text(bytes: Vec<u8>) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(bytes)
    }
    #[cfg(not(unix))]
    {
        String::from_utf8_lossy(&bytes).into_owned().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIMP: &str = "\
# A comment.
[Desktop Entry]
Type=Application
Name=GNU Image Manipulation Program
Name[de]=GNU Bildbearbeitungsprogramm
Name[de_AT]=GIMP aus Wien
Name[sr@latin]=Gimp
Comment=Create images\\nand edit\\sphotographs
Exec=gimp-3.0 %U
Terminal=false
MimeType=image/png;image/jpeg;
Actions=new;

[Desktop Action new]
Name=New picture
Exec=gimp-3.0 --new
";

    #[test]
    fn a_file_is_groups_of_keys() {
        let entry = Entry::parse(GIMP);
        let get = |group: &str, key: &str| entry.get(group, key);
        assert_eq!(get(MAIN, "Exec").as_deref(), Some("gimp-3.0 %U"));
        assert_eq!(
            get("Desktop Action new", "Name").as_deref(),
            Some("New picture")
        );
        assert_eq!(
            get(MAIN, "Comment").as_deref(),
            Some("Create images\nand edit photographs")
        );
        assert_eq!(get(MAIN, "Icon"), None);
        assert_eq!(get("Desktop Action old", "Name"), None);
        assert!(entry.has("Desktop Action new") && !entry.has("Desktop Action old"));
        assert!(!entry.is(MAIN, "Terminal") && !entry.is(MAIN, "Hidden"));
        assert_eq!(entry.list(MAIN, "MimeType"), ["image/png", "image/jpeg"]);
        assert_eq!(entry.list(MAIN, "Actions"), ["new"]);
        assert!(entry.list(MAIN, "Keywords").is_empty());
    }

    #[test]
    fn a_list_of_kde_has_commas_and_a_value_may_hold_a_semicolon() {
        let entry = Entry::parse("[Desktop Entry]\nA=one, two\nB=a\\;b;c\n");
        assert_eq!(entry.list(MAIN, "A"), ["one", "two"]);
        assert_eq!(entry.list(MAIN, "B"), ["a;b", "c"]);
    }

    #[test]
    fn a_name_is_in_the_language_of_the_user() {
        let entry = Entry::parse(GIMP);
        let name = |names: &[&str]| entry.text(MAIN, "Name", &Locale::of(names)).unwrap();
        assert_eq!(name(&["de_AT.UTF-8"]), "GIMP aus Wien");
        assert_eq!(name(&["de_DE.UTF-8"]), "GNU Bildbearbeitungsprogramm");
        assert_eq!(name(&["sr_RS@latin"]), "Gimp");
        assert_eq!(name(&["fr_FR", "de"]), "GNU Bildbearbeitungsprogramm");
        assert_eq!(name(&["fr_FR.UTF-8"]), "GNU Image Manipulation Program");
        assert_eq!(name(&["C"]), "GNU Image Manipulation Program");
        assert_eq!(name(&[]), "GNU Image Manipulation Program");
    }

    fn about() -> About {
        About {
            name: "Gimp's".into(),
            icon: Some("gimp".into()),
            file: "/usr/share/applications/gimp.desktop".into(),
        }
    }

    fn run(exec: &str, files: &[&str]) -> Vec<String> {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        (lines(exec, &files, &about(), false).iter())
            .map(|line| line.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_files_are_put_into_the_command() {
        assert_eq!(run("gimp %f", &["/a/b.png"]), ["gimp '/a/b.png'"]);
        assert_eq!(
            run("gimp %F", &["/a/b.png", "/a/c d.png"]),
            ["gimp '/a/b.png' '/a/c d.png'"]
        );
        assert_eq!(
            run("gimp %u", &["/a/c d.png"]),
            ["gimp 'file:///a/c%20d.png'"]
        );
        assert_eq!(
            run("gimp %U", &["/a/b.png", "/a/ü.png"]),
            ["gimp 'file:///a/b.png' 'file:///a/%C3%BC.png'"]
        );
        // One that takes a single file is run once for each.
        assert_eq!(
            run("gimp %f", &["/a/b.png", "/a/c.png"]),
            ["gimp '/a/b.png'", "gimp '/a/c.png'"]
        );
        // What it does not ask for it is not given.
        assert_eq!(run("gimp --new", &["/a/b.png"]), ["gimp --new"]);
    }

    #[test]
    fn a_program_that_names_no_place_for_files_is_given_them_at_its_end() {
        let files = [PathBuf::from("/a/b.png"), PathBuf::from("/a/c.png")];
        let lines = lines("gimp", &files, &about(), true);
        assert_eq!(lines, ["gimp '/a/b.png' '/a/c.png'"]);
    }

    #[test]
    fn the_other_codes_stand_for_what_the_file_says() {
        assert_eq!(
            run("gimp %i --title %c %k 100%% 50% %d%n%v", &[]),
            [
                "gimp --icon 'gimp' --title 'Gimp'\\''s' '/usr/share/applications/gimp.desktop' 100% 50% "
            ]
        );
    }

    #[test]
    fn a_name_cannot_be_read_as_part_of_the_command() {
        let bad = "/a/it's $(rm -rf ~) `x` \"q\" \\ ;.png";
        assert_eq!(
            run("see %f", &[bad]),
            ["see '/a/it'\\''s $(rm -rf ~) `x` \"q\" \\ ;.png'"]
        );
        // Where the command put quotes around the place, the name is
        // made safe for those.
        assert_eq!(
            run("sh -c \"see %f\"", &[bad]),
            ["sh -c \"see /a/it's \\$(rm -rf ~) \\`x\\` \\\"q\\\" \\\\ ;.png\""]
        );
        assert_eq!(
            run("sh -c 'see \"$1\"' _ %f; echo '%f'", &["/a/it's.png"]),
            ["sh -c 'see \"$1\"' _ '/a/it'\\''s.png'; echo '/a/it'\\''s.png'"]
        );
        // A quote with a `\` before it does not open anything.
        assert_eq!(run("see \\\" %f", &["/a b"]), ["see \\\" '/a b'"]);
    }

    /// What the shell makes of a command is what was put into it.
    #[cfg(unix)]
    #[test]
    fn the_shell_reads_a_name_as_one_word() {
        use std::os::unix::ffi::OsStrExt;
        let name = "/a/it's $(echo no) `x` \"q\" \\ ;\n*.png";
        let files = [PathBuf::from(name)];
        for exec in ["printf %%s %f", "printf %%s \"%f\"", "printf %%s '%f'"] {
            let lines = lines(exec, &files, &about(), false);
            let out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&lines[0])
                .output()
                .unwrap();
            assert_eq!(OsStr::from_bytes(&out.stdout), OsStr::new(name), "{exec}");
        }
    }
}
