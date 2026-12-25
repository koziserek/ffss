//! Which names of different sources stand for one thing: `#people/anna`
//! of a vault of notes and the person "Anna Kowalska" of a library of
//! photos. The user says so in the Relations pane, and the graph then
//! has one tag for them.
//!
//! - **A name belongs to a source** ([`Name`], [`Origin`]): the same
//!   word in two sources is two names, which are one tag only while
//!   the rules here say so.
//! - **Equal names are one tag**, whatever their case, as long as
//!   [`Matching::join_equal`] is on, the source of neither keeps its
//!   names to itself ([`Matching::separate`]) and neither name was taken
//!   out by hand ([`Matching::alone`]).
//! - **Names the user matched are one tag** ([`Same`]), however they are
//!   written. A matched name that is also joined by its equals brings
//!   them along: the tag holds all of them.
//! - **What the tag is called** is the name of it that most things
//!   carry, the longest, or the first ([`Shown`]), unless the user chose
//!   one for it ([`Same::shown`]).
//!
//! Nothing of this is written to a source: it is the app's own note,
//! applied each time the graph is put together ([`Resolver`]).

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Source, SourceKind};

/// The source a name is of: its kind and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Origin {
    pub kind: SourceKind,
    pub path: PathBuf,
}

impl Origin {
    pub fn of(source: &Source) -> Origin {
        Origin {
            kind: source.kind,
            path: source.path.clone(),
        }
    }
}

/// One name of one source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Name {
    pub origin: Origin,
    /// As it is written in the source. Two that differ only in case
    /// are the same name.
    pub name: String,
}

impl Name {
    /// Whether it is the name `name` of `origin`, whatever its case.
    fn is(&self, origin: &Origin, name: &str) -> bool {
        self.origin == *origin && plain(&self.name) == plain(name)
    }

    fn same_as(&self, other: &Name) -> bool {
        self.is(&other.origin, &other.name)
    }
}

/// A name as it is compared: without `#` and spaces round it, in lower
/// case.
pub fn plain(name: &str) -> String {
    (name.trim().trim_start_matches('#').trim()).to_lowercase()
}

/// Names that are one thing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Same {
    pub names: Vec<Name>,
    /// What the tag is called, where the user chose it.
    #[serde(default)]
    pub shown: Option<String>,
}

/// Which of its names a tag of several is called by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shown {
    /// The one most things carry.
    #[default]
    Most,
    /// The longest.
    Longest,
    /// The one of the source that is read first.
    First,
}

impl Shown {
    pub const ALL: [Shown; 3] = [Shown::Most, Shown::Longest, Shown::First];

    pub fn label(self) -> &'static str {
        match self {
            Shown::Most => "The name most things carry",
            Shown::Longest => "The longest name",
            Shown::First => "The name of the first source",
        }
    }
}

/// What the user said about the names of the sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Matching {
    /// Whether equal names of different sources are one tag.
    pub join_equal: bool,
    /// The sources whose names are not joined with the equal names of
    /// the others.
    pub separate: Vec<Origin>,
    /// The names that are not joined with their equals.
    pub alone: Vec<Name>,
    /// The names that are one, set by set.
    pub same: Vec<Same>,
    /// What a tag of several names is called.
    pub shown: Shown,
}

impl Default for Matching {
    fn default() -> Matching {
        Matching {
            join_equal: true,
            separate: Vec::new(),
            alone: Vec::new(),
            same: Vec::new(),
            shown: Shown::Most,
        }
    }
}

impl Matching {
    /// Says that the tag of the names `a` and the tag of the names `b`
    /// are one: every name of both is in one set from now on, with the
    /// sets any of them was in.
    pub fn join(&mut self, a: &[Name], b: &[Name]) {
        let mut names: Vec<Name> = Vec::new();
        let mut shown = None;
        let touched = |set: &Same| {
            (set.names.iter()).any(|had| a.iter().chain(b).any(|name| name.same_as(had)))
        };
        for set in self.same.iter().filter(|set| touched(set)) {
            names.extend(set.names.iter().cloned());
            shown = shown.or_else(|| set.shown.clone());
        }
        self.same.retain(|set| !touched(set));
        for name in a.iter().chain(b) {
            if !names.iter().any(|had| had.same_as(name)) {
                names.push(name.clone());
            }
        }
        if names.len() > 1 {
            self.same.push(Same { names, shown });
        }
    }

    /// Takes `name` out of the tag it is in: out of its set, and away
    /// from its equals in other sources. `with` are the names the tag
    /// has: those that held together only through `name` are kept
    /// together.
    pub fn take_out(&mut self, name: &Name, with: &[Name]) {
        let mut found = false;
        for set in &mut self.same {
            let before = set.names.len();
            set.names.retain(|had| !had.same_as(name));
            found |= set.names.len() != before;
        }
        if !found {
            // It was there by its equals only: the others stay one tag.
            let rest: Vec<Name> = (with.iter())
                .filter(|other| !other.same_as(name))
                .cloned()
                .collect();
            let differ = (rest.iter()).any(|other| plain(&other.name) != plain(&name.name));
            if differ {
                self.join(&rest, &[]);
            }
        }
        self.same.retain(|set| set.names.len() > 1);
        if !self.alone.iter().any(|had| had.same_as(name)) {
            self.alone.push(name.clone());
        }
    }

    /// Calls the tag of `names` `shown`, or as the rule says with None.
    pub fn call(&mut self, names: &[Name], shown: Option<String>) {
        let at = (self.same.iter())
            .position(|set| (set.names.iter()).any(|had| names.iter().any(|n| n.same_as(had))));
        match at {
            Some(at) => self.same[at].shown = shown,
            None if names.len() > 1 && shown.is_some() => self.same.push(Same {
                names: names.to_vec(),
                shown,
            }),
            None => {}
        }
    }

    /// Whether the names of `origin` are kept to themselves.
    pub fn is_separate(&self, origin: &Origin) -> bool {
        self.separate.contains(origin)
    }

    /// Keeps the names of `origin` to themselves, or joins them with
    /// their equals again.
    pub fn set_separate(&mut self, origin: &Origin, separate: bool) {
        self.separate.retain(|had| had != origin);
        if separate {
            self.separate.push(origin.clone());
        }
    }
}

/// Says which tag a name of a source is, for one set of sources.
#[derive(Debug)]
pub struct Resolver<'a> {
    matching: &'a Matching,
    origins: Vec<Origin>,
    /// For each set, the first set of those it is joined with through
    /// equal names.
    root: Vec<usize>,
    /// The set a name of a source is in, by the place of the source.
    set_of: HashMap<(usize, String), usize>,
    /// The set an equal name is joined to, where one of its names is
    /// joined by its equals.
    claimed: HashMap<String, usize>,
}

impl<'a> Resolver<'a> {
    pub fn new(matching: &'a Matching, sources: &[Source]) -> Resolver<'a> {
        let origins: Vec<Origin> = sources.iter().map(Origin::of).collect();
        let mut resolver = Resolver {
            matching,
            origins,
            root: (0..matching.same.len()).collect(),
            set_of: HashMap::new(),
            claimed: HashMap::new(),
        };
        for (at, set) in matching.same.iter().enumerate() {
            for name in &set.names {
                let word = plain(&name.name);
                let places: Vec<usize> = (resolver.origins.iter().enumerate())
                    .filter(|(_, origin)| **origin == name.origin)
                    .map(|(place, _)| place)
                    .collect();
                for place in &places {
                    resolver.set_of.insert((*place, word.clone()), at);
                }
                if !places.is_empty() && resolver.joined(&name.origin, &word) {
                    match resolver.claimed.get(&word).copied() {
                        Some(other) => resolver.unite(at, other),
                        None => {
                            resolver.claimed.insert(word, at);
                        }
                    }
                }
            }
        }
        resolver
    }

    fn first(&self, mut set: usize) -> usize {
        while self.root[set] != set {
            set = self.root[set];
        }
        set
    }

    fn unite(&mut self, a: usize, b: usize) {
        let (a, b) = (self.first(a), self.first(b));
        self.root[a.max(b)] = a.min(b);
    }

    /// Whether the name `word` of `origin` is one with its equals.
    fn joined(&self, origin: &Origin, word: &str) -> bool {
        self.matching.join_equal
            && !self.matching.is_separate(origin)
            && !(self.matching.alone.iter()).any(|name| name.is(origin, word))
    }

    fn key_of_set(&self, set: usize) -> String {
        let first = &self.matching.same[self.first(set)];
        let word = first
            .names
            .first()
            .map_or_else(String::new, |n| plain(&n.name));
        format!("#={word}")
    }

    /// The key of the tag that `name` of the source at `source` is, and
    /// what the user chose to call it.
    pub fn key(&self, source: usize, name: &str) -> (String, Option<&str>) {
        let word = plain(name);
        let Some(origin) = self.origins.get(source) else {
            return (format!("#{word}"), None);
        };
        let set = (self.set_of.get(&(source, word.clone())).copied()).or_else(|| {
            (self.joined(origin, &word))
                .then(|| self.claimed.get(&word).copied())
                .flatten()
        });
        if let Some(set) = set {
            let shown = (self.matching.same.iter().enumerate())
                .filter(|(at, _)| self.first(*at) == self.first(set))
                .find_map(|(_, same)| same.shown.as_deref());
            return (self.key_of_set(set), shown);
        }
        match self.joined(origin, &word) {
            true => (format!("#{word}"), None),
            false => (
                format!("#{word}\u{1f}{:?}:{}", origin.kind, origin.path.display()),
                None,
            ),
        }
    }

    pub fn shown(&self) -> Shown {
        self.matching.shown
    }
}

/// A name as it is looked for: in lower case, without the marks over
/// its letters, with `-` and `_` as spaces.
pub fn folded(name: &str) -> String {
    plain(name)
        .chars()
        .map(|c| match c {
            'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'ć' | 'č' | 'ç' => 'c',
            'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ł' => 'l',
            'ń' | 'ñ' | 'ň' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
            'ś' | 'š' => 's',
            'ú' | 'ù' | 'û' | 'ü' | 'ů' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            '-' | '_' | '.' => ' ',
            c => c,
        })
        .collect()
}

/// How alike two names are: 3 where they are the same once folded or
/// one is the last part of the other's path, 2 where one is the first
/// word of the other, 1 where one holds the other, else 0.
pub fn alike(a: &str, b: &str) -> u8 {
    let (a, b) = (folded(a), folded(b));
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let last = |text: &str| text.rsplit('/').next().unwrap_or("").to_owned();
    let (la, lb) = (last(&a), last(&b));
    if la == lb {
        return 3;
    }
    let starts = |long: &str, short: &str| {
        long.strip_prefix(short)
            .is_some_and(|rest| rest.starts_with(' '))
    };
    if starts(&la, &lb) || starts(&lb, &la) {
        return 2;
    }
    if (la.contains(&lb) && lb.chars().count() > 2) || (lb.contains(&la) && la.chars().count() > 2)
    {
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(kind: SourceKind, path: &str) -> Origin {
        Origin {
            kind,
            path: PathBuf::from(path),
        }
    }

    fn name(kind: SourceKind, path: &str, name: &str) -> Name {
        Name {
            origin: origin(kind, path),
            name: name.to_owned(),
        }
    }

    fn sources() -> Vec<Source> {
        [
            (SourceKind::Notes, "/vault"),
            (SourceKind::ApplePhotos, "/apple"),
            (SourceKind::DigiKam, "/digikam"),
        ]
        .into_iter()
        .map(|(kind, path)| Source {
            kind,
            path: PathBuf::from(path),
            on: true,
        })
        .collect()
    }

    #[test]
    fn equal_names_are_one_tag_until_told_otherwise() {
        let sources = sources();
        let mut matching = Matching::default();
        let key = |m: &Matching, source, name: &str| Resolver::new(m, &sources).key(source, name).0;
        assert_eq!(key(&matching, 0, "#Rose"), "#rose");
        assert_eq!(key(&matching, 1, "rose"), "#rose");
        // One name taken out: the two others are still one.
        matching.take_out(&name(SourceKind::Notes, "/vault", "rose"), &[]);
        assert_ne!(key(&matching, 0, "Rose"), "#rose");
        assert_eq!(key(&matching, 1, "rose"), key(&matching, 2, "Rose"));
        // A source that keeps its names to itself.
        matching.set_separate(&origin(SourceKind::DigiKam, "/digikam"), true);
        assert_ne!(key(&matching, 2, "sea"), key(&matching, 1, "sea"));
        assert_eq!(key(&matching, 2, "sea"), key(&matching, 2, "SEA"));
        matching.set_separate(&origin(SourceKind::DigiKam, "/digikam"), false);
        assert_eq!(key(&matching, 2, "sea"), key(&matching, 1, "sea"));
        // No equal names joined at all.
        matching.join_equal = false;
        assert_ne!(key(&matching, 0, "sea"), key(&matching, 1, "sea"));
    }

    #[test]
    fn matched_names_are_one_tag_with_their_equals() {
        let sources = sources();
        let mut matching = Matching::default();
        let anna = name(SourceKind::Notes, "/vault", "people/anna");
        let full = name(SourceKind::ApplePhotos, "/apple", "Anna Kowalska");
        matching.join(std::slice::from_ref(&anna), std::slice::from_ref(&full));
        let resolver = Resolver::new(&matching, &sources);
        let key = resolver.key(0, "#people/Anna").0;
        assert_eq!(key, resolver.key(1, "anna kowalska").0);
        // digiKam's equal name comes along, another name does not.
        assert_eq!(key, resolver.key(2, "Anna Kowalska").0);
        assert_ne!(key, resolver.key(2, "Anna").0);
        // A third name joins the set, and two sets become one.
        let short = name(SourceKind::DigiKam, "/digikam", "Anna");
        let nick = name(SourceKind::Notes, "/vault", "ania");
        matching.join(std::slice::from_ref(&short), std::slice::from_ref(&nick));
        matching.join(&[anna.clone(), full.clone()], std::slice::from_ref(&short));
        assert_eq!(matching.same.len(), 1);
        assert_eq!(matching.same[0].names.len(), 4);
        let resolver = Resolver::new(&matching, &sources);
        assert_eq!(
            resolver.key(0, "ania").0,
            resolver.key(1, "Anna Kowalska").0
        );
        // Called as the user chose.
        matching.call(std::slice::from_ref(&anna), Some("Ania".into()));
        let resolver = Resolver::new(&matching, &sources);
        assert_eq!(resolver.key(2, "anna").1, Some("Ania"));
        // Taken out again, and not joined by its equals either.
        matching.take_out(&full, &[]);
        let resolver = Resolver::new(&matching, &sources);
        assert_ne!(
            resolver.key(1, "Anna Kowalska").0,
            resolver.key(0, "ania").0
        );
        assert_ne!(
            resolver.key(1, "Anna Kowalska").0,
            resolver.key(2, "Anna Kowalska").0
        );
    }

    #[test]
    fn two_sets_that_share_an_equal_name_are_one_tag() {
        let sources = sources();
        let mut matching = Matching::default();
        matching.same.push(Same {
            names: vec![
                name(SourceKind::Notes, "/vault", "ania"),
                name(SourceKind::ApplePhotos, "/apple", "Anna"),
            ],
            shown: None,
        });
        matching.same.push(Same {
            names: vec![
                name(SourceKind::DigiKam, "/digikam", "anna"),
                name(SourceKind::Notes, "/vault", "people/anna"),
            ],
            shown: Some("Anna K.".into()),
        });
        let resolver = Resolver::new(&matching, &sources);
        assert_eq!(resolver.key(0, "ania"), resolver.key(0, "people/anna"));
        assert_eq!(resolver.key(0, "ania").1, Some("Anna K."));
        // A source that is not among those read changes nothing.
        let few = &sources[..1];
        let resolver = Resolver::new(&matching, few);
        assert_ne!(resolver.key(0, "ania").0, resolver.key(0, "people/anna").0);
        assert_eq!(resolver.key(7, "Sea").0, "#sea");
    }

    #[test]
    fn a_name_held_by_its_equals_leaves_the_others_together() {
        let mut matching = Matching::default();
        let a = name(SourceKind::Notes, "/vault", "anna");
        let b = name(SourceKind::ApplePhotos, "/apple", "Anna");
        let c = name(SourceKind::DigiKam, "/digikam", "Anna K");
        matching.join(std::slice::from_ref(&a), std::slice::from_ref(&c));
        // The tag holds a, b (by its equal a) and c. Taking a out leaves
        // b and c, which only a held together.
        matching.take_out(&a, &[a.clone(), b.clone(), c.clone()]);
        assert_eq!(matching.same.len(), 0, "a's set of two is gone");
        matching.join(std::slice::from_ref(&a), std::slice::from_ref(&c));
        matching.take_out(&b, &[a.clone(), b.clone(), c.clone()]);
        assert_eq!(matching.same.len(), 1);
        assert_eq!(matching.alone, vec![a.clone(), b.clone()]);
        // A name of a tag held by equals only, with another name in it.
        let mut matching = Matching::default();
        matching.take_out(&b, &[a.clone(), b.clone(), c.clone()]);
        assert_eq!(matching.same[0].names, vec![a, c]);
        // Calling a tag of one name is nothing.
        matching.call(std::slice::from_ref(&b), Some("B".into()));
        assert_eq!(matching.same.len(), 1);
    }

    #[test]
    fn names_are_alike_by_their_letters() {
        assert_eq!(alike("people/anna-kowalska", "Anna Kowalska"), 3);
        assert_eq!(alike("Gdańsk", "gdansk"), 3);
        assert_eq!(alike("#anna", "Anna Kowalska"), 2);
        assert_eq!(alike("kowalska", "Anna Kowalska"), 1);
        assert_eq!(alike("an", "Anna"), 0);
        assert_eq!(alike("sea", "Hel"), 0);
        assert_eq!(alike("", "Hel"), 0);
        assert_eq!(Shown::ALL.map(Shown::label).len(), 3);
    }
}
