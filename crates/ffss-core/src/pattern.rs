//! A pattern that names are held against: what a list's filter keeps,
//! and what Select by pattern selects.
//!
//! `*` stands for any run of characters, also none, and `?` for one
//! character, so `*.jpg` is every name that ends in `.jpg` and
//! `img_????.*` every name that starts with `img_` and four characters
//! before a dot. A text without either is looked for anywhere in the
//! name: `report` is every name that contains it. The case of letters
//! never counts.
//!
//! Several patterns go into one text with `;` between them, and a name
//! matches when it matches one of them: `*.jpg;*.png`. A name cannot
//! hold a `;` and be asked for this way; that is rare enough.
//!
//! A filter can also match loosely ([`Pattern::fuzzy`]): then a text
//! without `*` or `?` keeps a name that has its letters in the same
//! order, with anything between them, and a letter with a mark counts
//! as the plain one. `bch24` keeps `beach 2024.jpg`, and `zolw` keeps
//! `Żółw.png`. Spaces in such a text do not count. A part with `*` or
//! `?` is a shape either way.
//!
//! Written here from that description, as the patterns of a shell and of
//! other file managers are known to behave.

/// One of the patterns of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// Without `*` or `?`: the name contains this, in lower case.
    Contains(String),
    /// With one of them: the whole name has this shape, in lower case.
    Shape(Vec<char>),
    /// Without them, matched loosely: the name has these letters in
    /// this order, in lower case and without marks.
    Letters(Vec<char>),
}

/// What a name has to be like. See the module.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pattern {
    parts: Vec<Part>,
}

impl Pattern {
    /// The pattern that `text` says. Spaces around each part of it do
    /// not count, and neither does a part that is empty.
    pub fn new(text: &str) -> Pattern {
        Pattern::with(text, false)
    }

    /// The pattern that `text` says, where a part without `*` or `?`
    /// keeps the names that have its letters in order (see the module).
    pub fn fuzzy(text: &str) -> Pattern {
        Pattern::with(text, true)
    }

    fn with(text: &str, fuzzy: bool) -> Pattern {
        let parts = text
            .split(';')
            .map(|part| part.trim().to_lowercase())
            .filter(|part| !part.is_empty())
            .map(|part| match (part.contains(['*', '?']), fuzzy) {
                (true, _) => Part::Shape(part.chars().collect()),
                (false, false) => Part::Contains(part),
                (false, true) => Part::Letters(
                    (crate::index::plain(&part).chars())
                        .filter(|c| !c.is_whitespace())
                        .collect(),
                ),
            })
            .filter(|part| !matches!(part, Part::Letters(letters) if letters.is_empty()))
            .collect();
        Pattern { parts }
    }

    /// Whether it says nothing: then every name matches.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Whether `name` matches one of the patterns, or there is none.
    pub fn matches(&self, name: &str) -> bool {
        if self.parts.is_empty() {
            return true;
        }
        let name = name.to_lowercase();
        // The characters of the name, only when a shape asks for them.
        let mut chars: Option<Vec<char>> = None;
        // The name without marks, only when letters are looked for.
        let mut plain: Option<String> = None;
        self.parts.iter().any(|part| match part {
            Part::Letters(letters) => {
                let plain = plain.get_or_insert_with(|| crate::index::plain(&name));
                in_order(plain, letters)
            }
            Part::Contains(text) => name.contains(text.as_str()),
            Part::Shape(shape) => {
                let chars = chars.get_or_insert_with(|| name.chars().collect());
                has_shape(chars, shape)
            }
        })
    }
}

/// Whether `name` has the `letters` in their order, with anything
/// between them.
fn in_order(name: &str, letters: &[char]) -> bool {
    let mut left = letters.iter().peekable();
    for c in name.chars() {
        if left.peek() == Some(&&c) {
            left.next();
        }
    }
    left.peek().is_none()
}

/// Whether all of `name` has the `shape`.
///
/// One pass with a way back: when the characters after a `*` stop
/// matching, the `*` takes one more character of the name and the rest
/// is tried again from there. Only the last `*` needs to be gone back
/// to, so a long name with many of them is still quick.
fn has_shape(name: &[char], shape: &[char]) -> bool {
    let (mut n, mut s) = (0, 0);
    // The last `*`: where it is in the shape, and how far it reaches in
    // the name.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match shape.get(s) {
            Some('*') => {
                star = Some((s, n));
                s += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => {
                n += 1;
                s += 1;
            }
            _ => match star {
                Some((at, reach)) => {
                    star = Some((at, reach + 1));
                    n = reach + 1;
                    s = at + 1;
                }
                None => return false,
            },
        }
    }
    shape[s..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, name: &str) -> bool {
        Pattern::new(pattern).matches(name)
    }

    #[test]
    fn a_star_stands_for_any_run_of_characters() {
        assert!(matches("*.jpg", "beach.jpg"));
        assert!(matches("*.jpg", ".jpg"));
        assert!(!matches("*.jpg", "beach.jpeg"));
        assert!(!matches("*.jpg", "beach.jpg.txt"));
        assert!(matches("img*", "img_0001.png"));
        assert!(!matches("img*", "an img"));
        assert!(matches("*", "anything at all"));
        assert!(matches("a*b*c", "a-b-b-c"));
        assert!(!matches("a*b*c", "a-b-b-cd"));
        assert!(matches("*.tar.*", "backup.tar.gz"));
    }

    #[test]
    fn a_question_mark_stands_for_one_character() {
        assert!(matches("file?.txt", "file1.txt"));
        assert!(!matches("file?.txt", "file.txt"));
        assert!(!matches("file?.txt", "file10.txt"));
        assert!(matches("img_????.*", "img_0001.png"));
        // One character, however many bytes it takes.
        assert!(matches("caf?", "café"));
        assert!(matches("?", "ż"));
    }

    #[test]
    fn a_text_without_either_is_looked_for_anywhere_in_the_name() {
        assert!(matches("report", "Yearly Report.pdf"));
        assert!(matches(".jpg", "beach.jpg"));
        assert!(!matches("report", "notes.txt"));
    }

    #[test]
    fn the_case_of_letters_does_not_count() {
        assert!(matches("*.JPG", "beach.jpg"));
        assert!(matches("*.jpg", "BEACH.JPG"));
        assert!(matches("ŻÓŁW*", "żółw.txt"));
    }

    #[test]
    fn one_of_several_patterns_is_enough() {
        let pictures = Pattern::new("*.jpg; *.png ;;");
        assert!(pictures.matches("a.jpg"));
        assert!(pictures.matches("b.PNG"));
        assert!(!pictures.matches("c.gif"));
        assert!(matches("*.txt;budget", "budget.csv"));
    }

    #[test]
    fn a_pattern_that_says_nothing_matches_every_name() {
        for nothing in ["", "  ", ";", " ; "] {
            let pattern = Pattern::new(nothing);
            assert!(pattern.is_empty(), "{nothing:?}");
            assert!(pattern.matches("notes.txt"));
        }
        assert!(!Pattern::new("*").is_empty());
    }

    #[test]
    fn a_fuzzy_text_keeps_the_names_that_have_its_letters_in_order() {
        let fuzzy = |text: &str, name: &str| Pattern::fuzzy(text).matches(name);
        assert!(fuzzy("bch24", "beach 2024.jpg"));
        assert!(fuzzy("beach", "Beach.jpg"));
        assert!(fuzzy("bea ch", "beach.jpg"));
        assert!(!fuzzy("hcaeb", "beach.jpg"));
        assert!(!fuzzy("beachx", "beach.jpg"));
        // A letter with a mark is the plain one, typed either way.
        assert!(fuzzy("zolw", "Żółw.png"));
        assert!(fuzzy("żółw", "zolw.png"));
        // A shape is a shape, and one part of several is enough.
        assert!(fuzzy("*.jpg", "beach.jpg"));
        assert!(!fuzzy("*.jpg", "beach.jpeg"));
        assert!(fuzzy("*.png;bch", "beach.jpg"));
        // What the exact filter keeps, the fuzzy one keeps too.
        assert!(Pattern::new("ach 2").matches("beach 2024.jpg"));
        assert!(fuzzy("ach 2", "beach 2024.jpg"));
        assert!(!matches("bch24", "beach 2024.jpg"));
    }

    #[test]
    fn a_fuzzy_text_of_spaces_says_nothing() {
        assert!(Pattern::fuzzy("   ").is_empty());
        assert!(Pattern::fuzzy(" ; ").is_empty());
        assert_ne!(Pattern::fuzzy("ab"), Pattern::new("ab"));
    }

    #[test]
    fn many_stars_do_not_take_long() {
        let name = "a".repeat(5_000);
        let shape = format!("{}b", "*a".repeat(40));
        assert!(!matches(&shape, &name));
    }
}
