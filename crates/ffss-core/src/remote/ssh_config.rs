//! What `~/.ssh/config` says about a host: the machine a short name
//! stands for, the user, the port and the keys to sign in with. A name
//! that `ssh` takes on the command line is so one ffss takes as well.
//!
//! Only that is read. A `Match` block is left out, and so is what an
//! `Include` names.

use std::path::{Path, PathBuf};

/// What the file says about one host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Host {
    /// The machine the name stands for.
    pub name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// The files of the keys to sign in with, in the order given.
    pub keys: Vec<PathBuf>,
}

/// What the user's own file says about `host`. Nothing where there is
/// no such file.
pub(super) fn of(host: &str) -> Host {
    let Some(home) = crate::places::home() else {
        return Host::default();
    };
    match std::fs::read_to_string(home.join(".ssh").join("config")) {
        Ok(text) => read(&text, host, &home),
        Err(_) => Host::default(),
    }
}

/// What the text of such a file says about `host`. As `ssh` reads it:
/// for each setting, the first one that is under a `Host` line that
/// fits counts.
pub(super) fn read(text: &str, host: &str, home: &Path) -> Host {
    let mut found = Host::default();
    // Until the first `Host` line, a setting is for every host.
    let mut fits = true;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = match line.split_once(|c: char| c == '=' || c.is_whitespace()) {
            Some((key, value)) => (key, value.trim_start_matches([' ', '\t', '='])),
            None => continue,
        };
        let value = value.trim().trim_matches('"');
        match key.to_ascii_lowercase().as_str() {
            "host" => {
                let patterns: Vec<&str> = value.split_whitespace().collect();
                let no = |p: &&str| p.strip_prefix('!').is_some_and(|p| matches(p, host));
                let yes = |p: &&str| !p.starts_with('!') && matches(p, host);
                fits = patterns.iter().any(yes) && !patterns.iter().any(no);
            }
            "match" => fits = false,
            _ if !fits => {}
            "hostname" if found.name.is_none() => found.name = Some(value.to_owned()),
            "user" if found.user.is_none() => found.user = Some(value.to_owned()),
            "port" if found.port.is_none() => found.port = value.parse().ok(),
            "identityfile" => {
                let file = match value.strip_prefix("~/") {
                    Some(rest) => home.join(rest),
                    None => PathBuf::from(value),
                };
                if !found.keys.contains(&file) {
                    found.keys.push(file);
                }
            }
            _ => {}
        }
    }
    // `%h` in a HostName is the name that was given.
    found.name = found.name.map(|name| name.replace("%h", host));
    found
}

/// Whether `host` fits `pattern`, in which `*` is any text and `?` any
/// one letter.
fn matches(pattern: &str, host: &str) -> bool {
    let (pattern, host): (Vec<char>, Vec<char>) = (
        pattern.to_lowercase().chars().collect(),
        host.to_lowercase().chars().collect(),
    );
    fn fits(pattern: &[char], host: &[char]) -> bool {
        match pattern.split_first() {
            None => host.is_empty(),
            Some(('*', rest)) => (0..=host.len()).any(|n| fits(rest, &host[n..])),
            Some((c, rest)) => match host.split_first() {
                Some((h, host)) => (*c == '?' || c == h) && fits(rest, host),
                None => false,
            },
        }
    }
    fits(&pattern, &host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_name_stands_for_a_machine_a_user_and_keys() {
        let text = "\
# my machines
IdentityFile ~/.ssh/id_everywhere

Host nas backup-*
    HostName %h.example.com
    User anna
    Port 2222
    IdentityFile ~/.ssh/id_nas
    IdentityFile=\"/keys/other\"

Host * !secret
  User nobody
  Port 22

Match host elsewhere
  User matched
";
        let home = Path::new("/home/anna");
        let nas = read(text, "nas", home);
        assert_eq!(nas.name.as_deref(), Some("nas.example.com"));
        assert_eq!(nas.user.as_deref(), Some("anna"));
        assert_eq!(nas.port, Some(2222));
        assert_eq!(
            nas.keys,
            [
                PathBuf::from("/home/anna/.ssh/id_everywhere"),
                PathBuf::from("/home/anna/.ssh/id_nas"),
                PathBuf::from("/keys/other"),
            ]
        );
        let backup = read(text, "Backup-2", home);
        assert_eq!(backup.name.as_deref(), Some("Backup-2.example.com"));
        // Only what is for every host.
        let other = read(text, "other", home);
        assert_eq!((other.name, other.port), (None, Some(22)));
        assert_eq!(other.user.as_deref(), Some("nobody"));
        let secret = read(text, "secret", home);
        assert_eq!(secret.user, None);
        assert_eq!(secret.keys.len(), 1);
    }
}
