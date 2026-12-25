//! Looking for a text among the things of a graph: which of them have
//! it, how well each fits, and which are found only because they are
//! tied to one that has it.
//!
//! - **What is asked** ([`Ask`]) is typed as in the Search pane: words
//!   that all have to be found, `"words in quotes"` as one, `-word` for
//!   what must not be there, `a|b` for either. `tag:sea` or `#sea` asks
//!   for a tag of that name only, and `kind:note` keeps what is found to
//!   one kind. A word is found whatever its case and whatever marks its
//!   letters have: `cafe` finds `Café`.
//! - **Where a word is found** says how much it counts: in the title
//!   most, then in the name of a tag the thing carries, in the name of
//!   its file, in what is written inside it, and in the line under its
//!   title. A word that few things have counts for more than one that
//!   many have.
//! - **What is written inside a thing** is kept beside the graph
//!   ([`Graph::say`]): the body of a note, the description of an event,
//!   what was typed with a highlight and the words it marks, the caption
//!   of a photo. At most [`LONGEST`] bytes of each. The words of a whole
//!   PDF file are not kept.
//! - **A thing tied to one that was found** gets a share of its score
//!   ([`share`]): the photo a note shows is found by a word of the note.
//!   One step only, and each such thing says through which tie it came
//!   ([`Why`]). Those found by their own words come first
//!   ([`Found::direct`]), the others after them ([`Found::related`]).
//!
//! Every thing is asked in turn, on every core. Nothing is kept for it
//! beside the texts: a hundred megabytes of them take some hundredths of
//! a second.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use regex::Regex;

use super::{Around, EdgeKind, Filter, Graph, Id, Node, NodeKind};

/// The most that is kept of what is written inside one thing, in bytes.
pub const LONGEST: usize = 64 << 10;

/// The most of a line that is shown with a thing that was found, in
/// characters.
const SHOWN: usize = 140;

/// How many of the things found by their own words pass a share of
/// their score on, the best first.
const PASS_ON: usize = 300;

/// A tag that more things carry than this ties them too loosely to
/// pass a score along.
const LOOSE: usize = 2000;

/// What `text` is cut to before it is kept with a thing: its start, to
/// the end of a character.
pub fn kept(text: &str) -> Arc<str> {
    let text = text.trim();
    let mut end = text.len().min(LONGEST);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Arc::from(&text[..end])
}

/// One thing a term asks for.
#[derive(Debug, Clone)]
struct Test {
    regex: Regex,
    /// Whether only the name of a tag is asked.
    tag: bool,
}

/// One thing asked of a node: any of its tests holds, or with `not`
/// none does.
#[derive(Debug, Clone)]
struct Term {
    not: bool,
    any: Vec<Test>,
}

/// What a search asks of the things of a graph. See the module.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    terms: Vec<Term>,
    /// The kinds it is kept to. Empty for every kind.
    kinds: Vec<NodeKind>,
}

/// The letters with a mark that are searched as each plain letter.
fn marked() -> &'static HashMap<char, String> {
    static MARKED: OnceLock<HashMap<char, String>> = OnceLock::new();
    MARKED.get_or_init(|| {
        let mut marked: HashMap<char, String> = HashMap::new();
        let ranges = [0xc0..=0x24f, 0x370..=0x45f, 0x1e00..=0x1eff];
        for c in ranges.into_iter().flatten().filter_map(char::from_u32) {
            let mut plain = crate::index::without_mark(c).unwrap_or("").chars();
            if let (Some(letter), None) = (plain.next(), plain.next()) {
                marked.entry(letter).or_default().push(c);
            }
        }
        marked
    })
}

/// A regular expression that finds `word` whatever its case and the
/// marks on its letters.
fn pattern(word: &str) -> String {
    let mut pattern = String::new();
    for c in word.chars().flat_map(char::to_lowercase) {
        if (0x300..=0x36f).contains(&(c as u32)) {
            continue;
        }
        let plain = match crate::index::without_mark(c) {
            Some(plain) if !plain.is_empty() => plain.to_owned(),
            _ => c.to_string(),
        };
        for letter in plain.chars() {
            match marked().get(&letter) {
                Some(with) => {
                    pattern.push('[');
                    pattern.push_str(&regex::escape(&letter.to_string()));
                    pattern.push_str(with);
                    pattern.push(']');
                }
                None => pattern.push_str(&regex::escape(&letter.to_string())),
            }
            // A mark written as a character of its own, after its letter.
            if letter.is_alphabetic() {
                pattern.push_str("[\u{300}-\u{36f}]*");
            }
        }
    }
    pattern
}

/// What was typed, as what a node is asked: each part between spaces
/// with the words it may be any of. A space inside quotes is part of a
/// word.
fn parts(text: &str) -> Vec<Vec<String>> {
    let mut all: Vec<Vec<String>> = Vec::new();
    let mut words = vec![String::new()];
    let (mut quoted, mut open) = (false, false);
    let mut end = |words: &mut Vec<String>, open: &mut bool| {
        let taken = std::mem::replace(words, vec![String::new()]);
        if taken.len() == 1 && taken[0].is_empty() {
            return;
        }
        let starts = taken.first().is_some_and(String::is_empty);
        let ends = taken.last().is_some_and(String::is_empty);
        let said: Vec<String> = taken.into_iter().filter(|w| !w.is_empty()).collect();
        match all.last_mut() {
            Some(last) if starts || *open => last.extend(said),
            _ if !said.is_empty() => all.push(said),
            _ => {}
        }
        *open = ends;
    };
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '|' if !quoted => words.push(String::new()),
            c if c.is_whitespace() && !quoted => end(&mut words, &mut open),
            c => {
                if let Some(word) = words.last_mut() {
                    word.push(c);
                }
            }
        }
    }
    end(&mut words, &mut open);
    all
}

impl Ask {
    /// What `text` asks for. An error says what is wrong with it, in
    /// words for the user.
    pub fn parse(text: &str) -> Result<Ask, String> {
        let mut ask = Ask::default();
        for mut words in parts(text) {
            let mut not = false;
            if let Some(first) = words.first_mut() {
                let rest = (first.strip_prefix("not:"))
                    .or_else(|| first.strip_prefix('-').filter(|rest| !rest.is_empty()));
                if let Some(rest) = rest {
                    not = true;
                    *first = rest.to_owned();
                }
            }
            if let [one] = words.as_slice()
                && let Some(kinds) = one.strip_prefix("kind:")
            {
                if not {
                    return Err(format!(
                        "-{one}: a kind cannot be left out here, hide it with its chip"
                    ));
                }
                for word in kinds.split([';', ',']).filter(|w| !w.is_empty()) {
                    let lower = word.to_lowercase();
                    let kind = (NodeKind::ALL.into_iter()).find(|kind| {
                        kind.one().to_lowercase() == lower
                            || kind.label().to_lowercase() == lower
                            || (*kind == NodeKind::Pdf && lower == "pdf")
                    });
                    match kind {
                        Some(kind) => ask.kinds.push(kind),
                        None => {
                            return Err(format!(
                                "{word} is no kind: photo, note, highlight, pdf, book, event or tag"
                            ));
                        }
                    }
                }
                continue;
            }
            let mut any = Vec::new();
            for word in &words {
                let (word, tag) = match word.strip_prefix("tag:").or_else(|| word.strip_prefix('#'))
                {
                    Some(name) => (name.trim_start_matches('#'), true),
                    None => (word.as_str(), false),
                };
                if word.is_empty() {
                    continue;
                }
                let regex = regex::RegexBuilder::new(&pattern(word))
                    .case_insensitive(true)
                    .build()
                    .map_err(|_| format!("{word} cannot be looked for"))?;
                any.push(Test { regex, tag });
            }
            if !any.is_empty() {
                ask.terms.push(Term { not, any });
            }
        }
        Ok(ask)
    }

    /// Whether nothing is asked.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty() && self.kinds.is_empty()
    }

    /// Whether a word is asked for, and not only what must not be
    /// there or a kind.
    fn asks_words(&self) -> bool {
        self.terms.iter().any(|term| !term.not)
    }

    /// Where in `text` what was asked for is, to mark it: the parts in
    /// their order, none inside another. With `tag` the text is the
    /// name of a tag, which `tag:` asks for too.
    pub fn marks(&self, text: &str, tag: bool) -> Vec<Range<usize>> {
        let mut found: Vec<Range<usize>> = (self.terms.iter())
            .filter(|term| !term.not)
            .flat_map(|term| term.any.iter())
            .filter(|test| tag || !test.tag)
            .flat_map(|test| test.regex.find_iter(text).map(|m| m.range()))
            .filter(|range| !range.is_empty())
            .collect();
        found.sort_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
        let mut marks: Vec<Range<usize>> = Vec::new();
        for range in found {
            match marks.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => marks.push(range),
            }
        }
        marks
    }
}

/// Why a thing was found.
#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// What was asked is in its title, or in a name of the tag it is.
    Title,
    /// In the name of this tag, which it carries.
    Tag(Id),
    /// In the name of its file.
    File,
    /// In what is written inside it: this line.
    Text(String),
    /// In the line under its title: the folder, the page, the place.
    Detail,
    /// It is tied so to this thing, which was found.
    Tie(EdgeKind, Id),
    /// It carries this tag, as does this thing, which was found.
    Shares(Id, Id),
    /// Nothing was asked of its words.
    Kind,
}

/// One thing that was found.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub id: Id,
    /// How well it fits: more is better.
    pub score: f32,
    pub why: Why,
}

/// What a search found, the best first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// What has what was asked for itself.
    pub direct: Vec<Hit>,
    /// What is tied to one of those, and has it not.
    pub related: Vec<Hit>,
}

impl Found {
    pub fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.related.is_empty()
    }

    /// What was found as the rings round what was asked: at most
    /// `limit` of those that have it on the inner ring, and `outer` of
    /// the others on the outer one. The tie of each inner one is
    /// `Tagged`, as what was asked is a name they all carry.
    pub fn around(&self, limit: usize, outer: usize) -> Around {
        Around {
            inner: (self.direct.iter().take(limit))
                .map(|hit| (hit.id, EdgeKind::Tagged))
                .collect(),
            outer: (self.related.iter().take(outer))
                .map(|hit| (hit.id, hit.score))
                .collect(),
            all: self.direct.len(),
        }
    }
}

/// How much of the score of a thing that was found goes to one tied to
/// it so. A shared tag is counted apart: see [`Graph::search`].
pub fn share(how: EdgeKind) -> f32 {
    match how {
        EdgeKind::In => 1.0,
        EdgeKind::Links => 0.8,
        EdgeKind::Tagged => 0.6,
        EdgeKind::During => 0.4,
        EdgeKind::SameDay => 0.25,
    }
}

/// Where a term was found in a node, by how much that counts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Title,
    Tag(Id),
    File,
    Text,
    Detail,
}

/// The line of `text` round the part `at`, cut to what is shown.
fn line_round(text: &str, at: Range<usize>) -> String {
    let start = text[..at.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at.end..].find('\n').map_or(text.len(), |i| at.end + i);
    let line = &text[start..end];
    let hit = at.start - start;
    // Some of what is before, so that the words found are seen.
    let lead = line[..hit]
        .chars()
        .rev()
        .take(SHOWN / 3)
        .map(char::len_utf8);
    let from = hit - lead.sum::<usize>();
    let shown: String = line[from..].chars().take(SHOWN).collect();
    let cut = from + shown.len() < line.len();
    format!(
        "{}{}{}",
        if from > 0 { "\u{2026}" } else { "" },
        shown.trim(),
        if cut { "\u{2026}" } else { "" }
    )
}

/// One node that has all that was asked: what each term counted for.
struct Fits {
    id: Id,
    /// For each term that is not turned round, how much, and where.
    terms: Vec<(f32, Place)>,
}

impl Graph {
    /// Keeps `text` as what is written inside the node `id`.
    pub fn say(&mut self, id: Id, text: Arc<str>) {
        if let Some(said) = self.said.get_mut(id as usize) {
            *said = text;
        }
    }

    /// What is written inside the node `id`, as far as it is kept.
    pub fn said(&self, id: Id) -> &str {
        self.said.get(id as usize).map_or("", |said| said)
    }

    /// How many bytes of text are kept beside the graph.
    pub fn said_bytes(&self) -> usize {
        self.said.iter().map(|said| said.len()).sum()
    }

    /// Whether `test` holds for the tag `tag`: in one of its names.
    fn tag_has(&self, tag: Id, test: &Test) -> bool {
        test.regex.is_match(&self.nodes[tag as usize].title)
            || (self.names(tag).iter()).any(|called| test.regex.is_match(&called.name))
    }

    /// How much `term` counts for the node `id`, and where it was
    /// found: the place that counts most. `tags` says for each tag
    /// whether the term is in its name.
    fn fits(&self, id: Id, node: &Node, term: &Term, tags: &[bool]) -> Option<(f32, Place)> {
        let mut best: Option<(f32, Place)> = None;
        let mut take = |score: f32, place: Place| {
            if best.is_none_or(|(had, _)| score > had) {
                best = Some((score, place));
            }
        };
        if node.kind == NodeKind::Tag {
            if tags[id as usize] {
                take(3.0, Place::Title);
            }
            return best;
        }
        for (to, how) in &self.ties[id as usize] {
            if *how == EdgeKind::Tagged && tags[*to as usize] {
                take(2.5, Place::Tag(*to));
                break;
            }
        }
        let said = self.said(id);
        for test in term.any.iter().filter(|test| !test.tag) {
            if test.regex.is_match(&node.title) {
                take(3.0, Place::Title);
                continue;
            }
            let name = (node.path.as_deref())
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy());
            if name.is_some_and(|name| test.regex.is_match(&name)) {
                take(2.0, Place::File);
            }
            if !said.is_empty() {
                let times = test.regex.find_iter(said).take(64).count();
                if times > 0 {
                    // What was typed with a highlight is all it says.
                    let weight = match node.kind {
                        NodeKind::Highlight => 2.0,
                        _ => 1.0,
                    };
                    take(weight * (1.0 + (times as f32).ln()), Place::Text);
                }
            }
            if test.regex.is_match(&node.detail) {
                take(1.0, Place::Detail);
            }
        }
        best
    }

    /// What `ask` finds among the nodes that `filter` shows, with
    /// `related` also what is tied to them. None when `stop` was set
    /// before the end.
    ///
    /// A thing that was found passes on to each thing it is tied to
    /// the [`share`] of its score that the tie stands for. Two things
    /// that carry one tag are tied through it, the less the more
    /// things carry that tag.
    pub fn search(
        &self,
        ask: &Ask,
        filter: &Filter,
        related: bool,
        stop: &AtomicBool,
    ) -> Option<Found> {
        if ask.is_empty() {
            return Some(Found::default());
        }
        let asked: Vec<&Term> = ask.terms.iter().filter(|term| !term.not).collect();
        let shows = |node: &Node| {
            filter.shows(node) && (ask.kinds.is_empty() || ask.kinds.contains(&node.kind))
        };
        // For each term, the tags that have it in a name.
        let tags: Vec<Vec<bool>> = (ask.terms.iter())
            .map(|term| {
                (self.nodes.iter().enumerate())
                    .map(|(id, node)| {
                        node.kind == NodeKind::Tag
                            && term.any.iter().any(|test| self.tag_has(id as Id, test))
                    })
                    .collect()
            })
            .collect();
        // Every node in turn, a part of them on each core.
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let each = self.nodes.len().div_ceil(cores).max(1024);
        let look = |from: usize| -> Option<(Vec<usize>, Vec<Fits>)> {
            let mut have = vec![0usize; asked.len()];
            let mut fits = Vec::new();
            let to = (from + each).min(self.nodes.len());
            for id in from..to {
                if id % 512 == 0 && stop.load(Relaxed) {
                    return None;
                }
                let node = &self.nodes[id];
                if !shows(node) {
                    continue;
                }
                let mut terms = Vec::with_capacity(asked.len());
                let mut out = false;
                for (term, tags) in ask.terms.iter().zip(&tags) {
                    let fit = self.fits(id as Id, node, term, tags);
                    match (term.not, fit) {
                        (true, Some(_)) => out = true,
                        (true, None) => {}
                        (false, Some(fit)) => {
                            have[terms.len()] += 1;
                            terms.push(Some(fit));
                        }
                        (false, None) => terms.push(None),
                    }
                }
                if !out && let Some(terms) = terms.into_iter().collect::<Option<Vec<_>>>() {
                    fits.push(Fits {
                        id: id as Id,
                        terms,
                    });
                }
            }
            Some((have, fits))
        };
        let looked: Vec<Option<(Vec<usize>, Vec<Fits>)>> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..self.nodes.len())
                .step_by(each)
                .map(|from| scope.spawn(move || look(from)))
                .collect();
            (threads.into_iter())
                .map(|thread| thread.join().ok().flatten())
                .collect()
        });
        let mut have = vec![0usize; asked.len()];
        let mut fits = Vec::new();
        for part in looked {
            let (had, fit) = part?;
            for (sum, n) in have.iter_mut().zip(had) {
                *sum += n;
            }
            fits.extend(fit);
        }
        // A word that few have counts for more.
        let all = self.nodes.len() as f32;
        let rare: Vec<f32> = (have.iter())
            .map(|n| (1.0 + all / (*n).max(1) as f32).ln())
            .collect();
        let mut direct: Vec<Hit> = (fits.iter())
            .map(|fit| {
                let counted = (fit.terms.iter().zip(&rare)).map(|((score, _), rare)| score * rare);
                let score: f32 = counted.clone().sum();
                let best = (fit.terms.iter().zip(counted))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|((_, place), _)| *place);
                let why = match best {
                    None => Why::Kind,
                    Some(Place::Title) => Why::Title,
                    Some(Place::Tag(tag)) => Why::Tag(tag),
                    Some(Place::File) => Why::File,
                    Some(Place::Detail) => Why::Detail,
                    Some(Place::Text) => {
                        let said = self.said(fit.id);
                        let at = (asked.iter())
                            .flat_map(|term| term.any.iter())
                            .filter(|test| !test.tag)
                            .filter_map(|test| test.regex.find(said))
                            .map(|found| found.range())
                            .min_by_key(|range| range.start);
                        match at {
                            Some(at) => Why::Text(line_round(said, at)),
                            None => Why::Title,
                        }
                    }
                };
                Hit {
                    id: fit.id,
                    score: if asked.is_empty() { 1.0 } else { score },
                    why,
                }
            })
            .collect();
        let by_score = |hits: &mut Vec<Hit>| {
            hits.sort_by(|a, b| {
                (b.score.total_cmp(&a.score)).then_with(|| {
                    let (a, b) = (&self.nodes[a.id as usize], &self.nodes[b.id as usize]);
                    a.title.cmp(&b.title).then_with(|| a.key.cmp(&b.key))
                })
            });
        };
        by_score(&mut direct);
        if !related || !ask.asks_words() {
            return Some(Found {
                direct,
                related: Vec::new(),
            });
        }
        // What each thing gets from those it is tied to: all of it, and
        // the most it got from one, with why.
        let mut got: HashMap<Id, (f32, f32, Why)> = HashMap::new();
        let mut give = |to: Id, score: f32, why: Why| {
            let had = got.entry(to).or_insert((0.0, 0.0, Why::Kind));
            had.0 += score;
            if score > had.1 {
                (had.1, had.2) = (score, why);
            }
        };
        for hit in direct.iter().take(PASS_ON) {
            if stop.load(Relaxed) {
                return None;
            }
            if self.nodes[hit.id as usize].kind == NodeKind::Tag {
                continue;
            }
            for (to, how) in &self.ties[hit.id as usize] {
                if *how != EdgeKind::Tagged {
                    give(*to, share(*how) * hit.score, Why::Tie(*how, hit.id));
                    continue;
                }
                let many = self.ties[*to as usize].len();
                if many > LOOSE {
                    continue;
                }
                let weight = share(*how) / (1.0 + many as f32).ln();
                for (other, _) in &self.ties[*to as usize] {
                    if *other != hit.id {
                        give(*other, weight * hit.score, Why::Shares(*to, hit.id));
                    }
                }
            }
        }
        for hit in &mut direct {
            if let Some((all, _, _)) = got.remove(&hit.id) {
                hit.score += all;
            }
        }
        by_score(&mut direct);
        let mut related: Vec<Hit> = (got.into_iter())
            .filter(|(id, _)| shows(&self.nodes[*id as usize]))
            .map(|(id, (score, _, why))| Hit { id, score, why })
            .collect();
        by_score(&mut related);
        Some(Found { direct, related })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relations::Store;
    use std::path::PathBuf;

    fn thing(graph: &mut Graph, kind: NodeKind, key: &str, title: &str) -> Id {
        graph.add(Node {
            kind,
            key: key.to_owned(),
            title: title.to_owned(),
            path: Some(PathBuf::from(format!("/lib/{key}"))),
            at: None,
            end: None,
            detail: String::new(),
            source: None,
        })
    }

    /// A trip to Lisbon: a note that shows a photo, a highlight, and a
    /// photo that only shares a tag.
    fn lisbon() -> (Graph, [Id; 4]) {
        let mut graph = Graph::default();
        let note = thing(&mut graph, NodeKind::Note, "trip.md", "Lisbon trip");
        let shown = thing(&mut graph, NodeKind::Photo, "IMG_1.jpg", "IMG_1.jpg");
        let mark = thing(
            &mut graph,
            NodeKind::Highlight,
            "guide.pdf#0",
            "Try in Belém",
        );
        let other = thing(&mut graph, NodeKind::Photo, "IMG_2.jpg", "IMG_2.jpg");
        graph.say(
            note,
            kept("We landed late.\nA pastel de nata by the river, then the tram.\n"),
        );
        graph.say(mark, kept("Try in Belém\nthe pastéis are best warm"));
        graph.tie(note, shown, EdgeKind::Links);
        graph.tag_all(note, &["Lisbon".to_owned()]);
        graph.tag_all(other, &["lisbon".to_owned(), "sea".to_owned()]);
        (graph, [note, shown, mark, other])
    }

    fn find(graph: &Graph, text: &str, related: bool) -> Found {
        let ask = Ask::parse(text).unwrap();
        let stop = AtomicBool::new(false);
        graph
            .search(&ask, &Filter::default(), related, &stop)
            .unwrap()
    }

    fn ids(hits: &[Hit]) -> Vec<Id> {
        hits.iter().map(|hit| hit.id).collect()
    }

    #[test]
    fn what_is_typed_is_split_into_what_is_asked() {
        let words = |text: &str| parts(text);
        assert_eq!(words("a  b"), vec![vec!["a"], vec!["b"]]);
        assert_eq!(words("\"a b\" c"), vec![vec!["a b"], vec!["c"]]);
        assert_eq!(words("a|b c"), vec![vec!["a", "b"], vec!["c"]]);
        assert_eq!(words("a | b c"), vec![vec!["a", "b"], vec!["c"]]);
        assert_eq!(words("a| b"), vec![vec!["a", "b"]]);
        assert!(Ask::parse("  ").unwrap().is_empty());
        assert!(Ask::parse("kind:film").is_err());
        assert!(!Ask::parse("kind:note").unwrap().is_empty());
    }

    #[test]
    fn a_word_is_found_in_the_text_whatever_its_case_and_marks() {
        let (graph, [note, _, mark, _]) = lisbon();
        let found = find(&graph, "PASTEL", false);
        assert_eq!(ids(&found.direct), vec![note]);
        assert_eq!(
            found.direct[0].why,
            Why::Text("A pastel de nata by the river, then the tram.".to_owned())
        );
        // Without the mark it finds the word written with one, and
        // with it the word written without.
        assert_eq!(ids(&find(&graph, "pasteis", false).direct), vec![mark]);
        assert_eq!(ids(&find(&graph, "belem", false).direct), vec![mark]);
        assert_eq!(ids(&find(&graph, "rivér", false).direct), vec![note]);
        assert!(find(&graph, "nothing", false).is_empty());
    }

    #[test]
    fn the_title_counts_for_more_than_the_text() {
        let mut graph = Graph::default();
        let inside = thing(&mut graph, NodeKind::Note, "a.md", "Monday");
        let titled = thing(&mut graph, NodeKind::Note, "b.md", "Tram lines");
        graph.say(inside, kept("the tram was full, the tram was late"));
        let found = find(&graph, "tram", false);
        assert_eq!(ids(&found.direct), vec![titled, inside]);
        assert_eq!(found.direct[0].why, Why::Title);
    }

    #[test]
    fn every_word_has_to_be_there_and_none_that_is_left_out() {
        let (graph, [note, _, mark, other]) = lisbon();
        assert_eq!(ids(&find(&graph, "river tram", false).direct), vec![note]);
        assert!(find(&graph, "river warm", false).is_empty());
        assert_eq!(
            ids(&find(&graph, "river|warm -tram", false).direct),
            vec![mark]
        );
        assert_eq!(ids(&find(&graph, "\"de nata\"", false).direct), vec![note]);
        // A word of a tag is a word of what carries it.
        let found = find(&graph, "lisbon river", false);
        assert_eq!(ids(&found.direct), vec![note]);
        // The tag alone: the tag itself, and what carries it.
        let tag = graph.find("#lisbon").unwrap();
        let found = find(&graph, "tag:lisbon", false);
        assert_eq!(found.direct.len(), 3);
        assert!(ids(&found.direct).contains(&tag));
        assert!(ids(&found.direct).contains(&other));
        let found = find(&graph, "#lisbon kind:photo", false);
        assert_eq!(ids(&found.direct), vec![other]);
        assert_eq!(found.direct[0].why, Why::Tag(tag));
    }

    #[test]
    fn what_is_tied_to_a_thing_that_was_found_is_found_through_it() {
        let (graph, [note, shown, _, other]) = lisbon();
        let found = find(&graph, "pastel", true);
        assert_eq!(ids(&found.direct), vec![note]);
        // The photo the note shows first, then the one that shares a
        // tag with it.
        let tag = graph.find("#lisbon").unwrap();
        assert_eq!(ids(&found.related), vec![shown, other]);
        assert_eq!(found.related[0].why, Why::Tie(EdgeKind::Links, note));
        assert_eq!(found.related[1].why, Why::Shares(tag, note));
        assert!(found.related[0].score > found.related[1].score);
        let around = found.around(24, 8);
        assert_eq!(around.inner, vec![(note, EdgeKind::Tagged)]);
        assert_eq!(around.outer.len(), 2);
        // A kind that is not shown is not found through a tie either.
        let ask = Ask::parse("pastel").unwrap();
        let mut filter = Filter::default();
        filter.kinds[NodeKind::Photo.index()] = false;
        let stop = AtomicBool::new(false);
        let found = graph.search(&ask, &filter, true, &stop).unwrap();
        assert!(found.related.is_empty());
        // A search that was stopped found nothing to show.
        let stop = AtomicBool::new(true);
        assert_eq!(graph.search(&ask, &Filter::default(), true, &stop), None);
    }

    #[test]
    fn what_was_asked_is_marked_where_it_is_written() {
        let ask = Ask::parse("cafe \"de nata\" -tram tag:sea").unwrap();
        let text = "Café: pastel de nata, by tram";
        let marks = ask.marks(text, false);
        let marked: Vec<&str> = marks.iter().map(|range| &text[range.clone()]).collect();
        assert_eq!(marked, vec!["Café", "de nata"]);
        assert!(ask.marks("Seaside", false).is_empty());
        assert_eq!(ask.marks("Seaside", true), vec![0..3]);
    }

    #[test]
    fn a_long_line_is_cut_round_what_was_found() {
        let long = format!("{} needle {}", "a ".repeat(200), "b ".repeat(200));
        let at = long.find("needle").unwrap();
        let line = line_round(&long, at..at + 6);
        assert!(line.starts_with('\u{2026}') && line.ends_with('\u{2026}'));
        assert!(line.contains("needle"));
        assert!(line.chars().count() <= SHOWN + 2);
        // A text is kept to a whole character.
        let text = "é".repeat(LONGEST);
        assert_eq!(kept(&text).len(), LONGEST);
    }
}
