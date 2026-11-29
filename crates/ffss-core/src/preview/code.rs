//! What each part of a text is in the language it is written in: a
//! comment, a keyword, a number. A preview colours code by it.
//!
//! The languages are the grammars that Sublime Text reads, in the
//! collection the program `bat` comes with (`two-face`), and `syntect`
//! holds a text against one. This module is the only one that names
//! either: what it gives is a list of [`Span`]s with a [`Token`] each,
//! and the theme of the app says which colour a token has.
//!
//! A grammar names a part of a text by scopes, such as
//! `string.quoted.double.rust` inside `meta.function.rust`. [`token`]
//! takes the innermost scope that says something a colour is for.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// What a part of a text is, as far as a preview colours it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Token {
    /// Nothing that has a colour of its own.
    Plain,
    Comment,
    /// A word of the language: `fn`, `if`, `return`.
    Keyword,
    /// Text in quotes.
    String,
    /// A number, or a value with a name: `true`, `null`.
    Number,
    /// The name of a type, a class or a module.
    Type,
    /// The name of a function, where it is made and where it is called.
    Function,
    /// The name of a tag of markup, and the key of a value in JSON, YAML
    /// and TOML.
    Tag,
    /// The name of an attribute of a tag.
    Attribute,
}

/// A run of a text that is one [`Token`]: it goes from the end of the
/// span before it to `end`, in bytes of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub end: u32,
    pub token: Token,
}

/// A text as its language reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    /// What the language is called: `Rust`, `JSON`.
    pub language: &'static str,
    /// The spans, one after the other from the start of the text. What
    /// comes after the last one is plain.
    pub spans: Vec<Span>,
}

impl Code {
    /// The spans that have a part in the bytes `from..to` of the text,
    /// each with where it starts.
    pub fn within(&self, from: usize, to: usize) -> impl Iterator<Item = (usize, Span)> + '_ {
        let first = self.spans.partition_point(|span| span.end as usize <= from);
        let before = match first {
            0 => 0,
            n => self.spans[n - 1].end as usize,
        };
        let mut start = before;
        self.spans[first..]
            .iter()
            .take_while(move |_| start < to)
            .map(move |span| {
                let from = start;
                start = span.end as usize;
                (from, *span)
            })
    }
}

/// How much of a text is held against its grammar, in bytes. The rest
/// is plain: a grammar reads some tens of thousands of lines a second.
pub const MOST: usize = 256 * 1024;

/// How long a text is held against its grammar, once [`SURE`] bytes of
/// it are read. Some grammars are many times slower than others, and
/// what a preview shows must not wait for the colours of its end.
const LONGEST: Duration = Duration::from_millis(500);

/// How much of a text is read however long it takes.
const SURE: usize = 16 * 1024;

/// A text with a line longer than this is not held against a grammar
/// at all: it was written by a program, and one long line takes a
/// grammar longer than a whole file of short ones.
const LONGEST_LINE: usize = 4096;

/// Every grammar there is, read once.
fn grammars() -> &'static SyntaxSet {
    static ALL: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
    &ALL
}

/// The grammar for a file called `name` whose text is `text`: by its
/// whole name (`Makefile`), by what its name ends in (`.rs`), or by its
/// first line (`#!/bin/sh`). None for a text in no language.
fn grammar_of(name: &str, text: &str) -> Option<&'static SyntaxReference> {
    let all = grammars();
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    let lower = ending.map(str::to_ascii_lowercase);
    let found = all
        .find_syntax_by_extension(name)
        .or_else(|| ending.and_then(|e| all.find_syntax_by_extension(e)))
        .or_else(|| lower.and_then(|e| all.find_syntax_by_extension(&e)))
        .or_else(|| all.find_syntax_by_first_line(text.lines().next().unwrap_or("")))?;
    (found.name != "Plain Text").then_some(found)
}

/// The text of a file called `name`, as its language reads it. None
/// when it is in no language that is known, or has a line too long to
/// read.
pub fn of_file(name: &str, text: &str) -> Option<Code> {
    read(grammar_of(name, text)?, text, Some(LONGEST))
}

/// A text in the language that `word` names, as the first line of a
/// block of code in a Markdown file does: `rust`, `py`, `sh`.
pub fn of_language(word: &str, text: &str) -> Option<Code> {
    // What follows the word is for other programs: `rust,ignore`.
    let word = word
        .split(|c: char| c == ',' || c.is_whitespace())
        .next()
        .filter(|word| !word.is_empty())?;
    let found = grammars().find_syntax_by_token(word)?;
    match found.name.as_str() {
        "Plain Text" => None,
        _ => read(found, text, Some(LONGEST)),
    }
}

/// Holds `text` against `grammar`, for no longer than `longest` once
/// the first [`SURE`] bytes are read.
fn read(grammar: &'static SyntaxReference, text: &str, longest: Option<Duration>) -> Option<Code> {
    let all = grammars();
    let started = Instant::now();
    let mut state = ParseState::new(grammar);
    let mut scopes = ScopeStack::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut put = |end: usize, token: Token| match spans.last_mut() {
        Some(last) if last.token == token => last.end = end as u32,
        _ => spans.push(Span {
            end: end as u32,
            token,
        }),
    };
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if line.len() > LONGEST_LINE {
            return None;
        }
        if start >= MOST {
            break;
        }
        if start >= SURE && longest.is_some_and(|longest| started.elapsed() > longest) {
            break;
        }
        // A grammar that fails on a line leaves the rest plain.
        let Ok(changes) = state.parse_line(line, all) else {
            break;
        };
        let mut at = 0;
        for (to, change) in changes {
            let to = to.min(line.len());
            if to > at {
                put(start + to, token(&scopes, &line[at..to]));
                at = to;
            }
            if scopes.apply(&change).is_err() {
                return Some(Code {
                    language: grammar.name.as_str(),
                    spans,
                });
            }
        }
        if at < line.len() {
            put(start + line.len(), token(&scopes, &line[at..]));
        }
        start += line.len();
    }
    Some(Code {
        language: grammar.name.as_str(),
        spans,
    })
}

/// What scopes that start with a text are shown as. The first line
/// that fits a scope counts, so a narrower one comes before a wider.
const MEANINGS: &[(&str, Token)] = &[
    ("comment", Token::Comment),
    ("constant.character.escape", Token::Number),
    ("string", Token::String),
    ("constant", Token::Number),
    ("support.constant", Token::Number),
    ("keyword", Token::Keyword),
    ("storage", Token::Keyword),
    ("variable.language", Token::Keyword),
    ("variable.function", Token::Function),
    ("variable.parameter", Token::Plain),
    ("entity.name.function", Token::Function),
    ("support.function", Token::Function),
    ("support.macro", Token::Function),
    ("entity.name.tag", Token::Tag),
    ("entity.other.attribute-name", Token::Attribute),
    ("entity.name.section", Token::Keyword),
    ("entity.name", Token::Type),
    ("entity.other.inherited-class", Token::Type),
    ("support.type", Token::Type),
    ("support.class", Token::Type),
    ("markup.heading", Token::Keyword),
    ("markup.raw", Token::String),
    ("markup.inserted", Token::String),
    ("markup.deleted", Token::Tag),
    ("markup.underline.link", Token::Function),
    ("meta.diff", Token::Keyword),
];

/// [`MEANINGS`] and what marks a key, as the scopes that grammars are
/// read with.
struct Meanings {
    all: Vec<(Scope, Token)>,
    operator: Scope,
    key: Scope,
    storage: Scope,
}

fn meanings() -> &'static Meanings {
    static READ: LazyLock<Meanings> = LazyLock::new(|| {
        let scope = |text: &str| Scope::new(text).expect("a scope of a few words");
        Meanings {
            all: (MEANINGS.iter())
                .map(|(text, token)| (scope(text), *token))
                .collect(),
            operator: scope("keyword.operator"),
            key: scope("meta.mapping.key"),
            storage: scope("storage.type"),
        }
    });
    &READ
}

/// What `text` is, which the grammar put under `scopes`: the innermost
/// scope that has a meaning says.
fn token(scopes: &ScopeStack, text: &str) -> Token {
    let meanings = meanings();
    let scopes = scopes.as_slice();
    for scope in scopes.iter().rev() {
        // An operator written as a word is a keyword (`and`, `in`), one
        // written as signs is left as it is: a line of code is full of
        // them.
        if meanings.operator.is_prefix_of(*scope) {
            let word = text.trim().chars().all(char::is_alphabetic) && !text.trim().is_empty();
            return match word {
                true => Token::Keyword,
                false => Token::Plain,
            };
        }
        // Grammars call two things `storage.type`: a type that the
        // language has itself (`int`, `u8`), and a word that starts
        // something new (`let`, `const`). The words are few.
        if meanings.storage.is_prefix_of(*scope) && scope.len() == 3 {
            const WORDS: &[&str] = &[
                "let", "const", "var", "val", "def", "fn", "func", "function", "class", "struct",
                "enum", "type", "auto",
            ];
            return match WORDS.contains(&text.trim()) {
                true => Token::Keyword,
                false => Token::Type,
            };
        }
        let Some((_, token)) = (meanings.all.iter()).find(|(of, _)| of.is_prefix_of(*scope)) else {
            continue;
        };
        // The key of a value in JSON is text in quotes, in YAML it is
        // not: both are keys.
        let key = *token == Token::String && scopes.iter().any(|s| meanings.key.is_prefix_of(*s));
        return match key {
            true => Token::Tag,
            false => *token,
        };
    }
    Token::Plain
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts of `text` that are not plain, each with what it is.
    fn tokens<'a>(code: &Code, text: &'a str) -> Vec<(&'a str, Token)> {
        code.within(0, text.len())
            .filter(|(_, span)| span.token != Token::Plain)
            .map(|(from, span)| (&text[from..span.end as usize], span.token))
            .collect()
    }

    #[test]
    fn rust_is_read_as_rust() {
        let text = "// Adds.\nfn add(a: u32) -> Vec<u8> {\n    let s = \"x\";\n    a + 42\n}\n";
        let code = of_file("add.rs", text).expect("a language");
        assert_eq!(code.language, "Rust");
        let tokens = tokens(&code, text);
        for part in [
            ("// Adds.\n", Token::Comment),
            ("fn", Token::Keyword),
            ("add", Token::Function),
            ("u32", Token::Type),
            ("Vec", Token::Type),
            ("let", Token::Keyword),
            ("\"x\"", Token::String),
            ("42", Token::Number),
        ] {
            assert!(tokens.contains(&part), "{part:?} is not in {tokens:?}");
        }
        // The signs are left plain.
        assert!(!tokens.iter().any(|(text, _)| text.contains('+')));
    }

    #[test]
    fn a_language_is_told_by_name_ending_and_first_line() {
        let named = |name, text| of_file(name, text).map(|code| code.language);
        assert_eq!(named("Makefile", "all:\n\ttrue\n"), Some("Makefile"));
        assert_eq!(
            named("Cargo.toml", "[package]\nname = \"a\"\n"),
            Some("TOML")
        );
        assert_eq!(named("PHOTO.JSON", "{}"), Some("JSON"));
        assert_eq!(
            named("run", "#!/bin/sh\necho hi\n"),
            Some("Bourne Again Shell (bash)")
        );
        assert_eq!(named("notes.txt", "buy milk\n"), None);
        assert_eq!(named("notes", "buy milk\n"), None);
    }

    #[test]
    fn keys_and_tags_are_told_from_text_in_quotes() {
        let text = "{\"name\": \"anna\", \"age\": 7, \"here\": true}";
        let code = of_file("a.json", text).unwrap();
        let tokens = tokens(&code, text);
        assert!(tokens.contains(&("\"name\"", Token::Tag)), "{tokens:?}");
        assert!(tokens.contains(&("\"anna\"", Token::String)), "{tokens:?}");
        assert!(tokens.contains(&("7", Token::Number)), "{tokens:?}");
        assert!(tokens.contains(&("true", Token::Number)), "{tokens:?}");

        let text = "<a href=\"x\">hi</a>";
        let code = of_file("a.html", text).unwrap();
        let tokens = self::tokens(&code, text);
        assert!(tokens.contains(&("a", Token::Tag)), "{tokens:?}");
        assert!(tokens.contains(&("href", Token::Attribute)), "{tokens:?}");
        assert!(tokens.contains(&("\"x\"", Token::String)), "{tokens:?}");
    }

    #[test]
    fn a_word_names_the_language_of_a_block() {
        let code = of_language("py", "def f():\n    return 1 and 2\n").unwrap();
        assert_eq!(code.language, "Python");
        let text = "def f():\n    return 1 and 2\n";
        let tokens = tokens(&code, text);
        assert!(tokens.contains(&("and", Token::Keyword)), "{tokens:?}");
        assert_eq!(
            of_language("rust,ignore", "fn a() {}").unwrap().language,
            "Rust"
        );
        assert_eq!(of_language("", "x"), None);
        assert_eq!(of_language("no-such-language", "x"), None);
        assert_eq!(of_language("text", "x"), None);
    }

    #[test]
    fn the_spans_of_a_line_are_found() {
        let text = "let a = 1;\nlet b = \"two\";\n";
        let code = of_file("a.rs", text).unwrap();
        let second = text.find('\n').unwrap() + 1;
        let parts: Vec<_> = code
            .within(second, text.len())
            .map(|(from, span)| &text[from.max(second)..span.end as usize])
            .collect();
        assert_eq!(parts.concat(), "let b = \"two\";\n");
        assert_eq!(code.within(text.len(), text.len()).count(), 0);
    }

    #[test]
    fn a_text_of_one_long_line_is_left_alone() {
        let long = format!("var a = \"{}\";", "x".repeat(LONGEST_LINE));
        assert_eq!(of_file("a.js", &long), None);
        // A long text is read as far as MOST, and is plain after it.
        let line = "let a = 1;\n";
        let text = line.repeat(MOST / line.len() + 100);
        let code = read(grammar_of("a.rs", &text).unwrap(), &text, None).unwrap();
        let end = code.spans.last().unwrap().end as usize;
        assert!((MOST..MOST + line.len()).contains(&end), "{end}");
        // And no longer than a time, past its start.
        let code = read(
            grammar_of("a.rs", &text).unwrap(),
            &text,
            Some(Duration::ZERO),
        )
        .unwrap();
        let end = code.spans.last().unwrap().end as usize;
        assert!((SURE..SURE + line.len()).contains(&end), "{end}");
    }
}
