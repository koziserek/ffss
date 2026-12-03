//! Names that are close to a word that is in none as it was typed: what
//! a search falls back on when it found next to nothing.
//!
//! A word is close to a name in one of two ways:
//!
//! - **A slip of the keys** ([`slips`]): a part of the name is the word
//!   but for one letter that is wrong, missing, one too many, or swapped
//!   with the one beside it. `raport` and `reprot` find `report.pdf`. A
//!   word of nine letters or more may have two slips, and one of fewer
//!   than five none, since a short word with a wrong letter is close to
//!   too many names to say anything.
//! - **First letters** ([`starts`]): the word is made of the beginnings
//!   of the words of the name, in their order. `lta` and `letanna` find
//!   `Letter to Anna.txt`, and `mr` finds `myReport`.
//!
//! Both look at one name at a time and keep nothing. They take the name
//! as a search has it, in lower case and without marks (`fold.rs`).

use std::ops::Range;

/// The longest word, in bytes, that names are looked at this closely
/// for. A longer one is found as it is typed or not at all.
pub(super) const LONGEST: usize = 32;

/// How many slips a word may have and still find a name.
pub(super) fn slips_allowed(word: &[u8]) -> u8 {
    // Letters, not bytes: a letter of another alphabet has several.
    let letters = word.iter().filter(|b| **b & 0xc0 != 0x80).count();
    match letters {
        _ if word.len() > LONGEST => 0,
        0..5 => 0,
        5..9 => 1,
        _ => 2,
    }
}

/// The fewest slips with which `word` is a part of `name`, and where
/// that part ends. None when it takes more than `most`.
pub(super) fn slips(word: &[u8], name: &[u8], most: u8) -> Option<(u8, usize)> {
    let long = word.len();
    if long == 0 || long > LONGEST || name.len() + usize::from(most) < long {
        return None;
    }
    // What it costs to make the start of the word, up to each letter,
    // of a part of the name that ends here: for the letter of the name
    // before the last, for the last, and for this one.
    let mut last = [0u8; LONGEST + 1];
    for (cost, to) in last.iter_mut().enumerate() {
        *to = cost as u8;
    }
    let mut before = last;
    let mut best = (u8::MAX, 0);
    for (at, letter) in name.iter().enumerate() {
        let mut now = [0u8; LONGEST + 1];
        for i in 1..=long {
            let other = u8::from(word[i - 1] != *letter);
            let mut cost = (last[i - 1] + other).min(last[i] + 1).min(now[i - 1] + 1);
            // Two letters the wrong way round are one slip.
            if i > 1 && at > 0 && word[i - 1] == name[at - 1] && word[i - 2] == *letter {
                cost = cost.min(before[i - 2] + 1);
            }
            now[i] = cost;
        }
        // The last of the parts that are as near, which is the longest
        // where one goes on from another.
        if now[long] <= best.0 {
            best = (now[long], at + 1);
        }
        before = last;
        last = now;
    }
    (best.0 <= most).then_some(best)
}

/// The part of `name` that is `word` but for its slips: see [`slips`].
pub(super) fn slipped_part(word: &[u8], name: &[u8], most: u8) -> Option<Range<usize>> {
    let (cost, end) = slips(word, name, most)?;
    let reach = usize::from(cost);
    // The longest part that is as near: `lettr` is `Letter` with a
    // letter missing, more than it is `Lett` with one too many.
    (word.len().saturating_sub(reach)..=word.len() + reach)
        .rev()
        .filter(|long| *long <= end)
        .map(|long| end - long..end)
        .find(|part| apart(word, &name[part.clone()]) <= cost)
        .or(Some(end.saturating_sub(word.len())..end))
}

/// How many slips make `a` of `b`, both whole.
fn apart(a: &[u8], b: &[u8]) -> u8 {
    let wide = b.len() + 1;
    // A row for each letter of `a` and one before, a place for each of
    // `b` and one before.
    let mut costs = vec![0usize; (a.len() + 1) * wide];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            costs[i * wide + j] = match (i, j) {
                (0, j) => j,
                (i, 0) => i,
                (i, j) => {
                    let other = usize::from(a[i - 1] != b[j - 1]);
                    let mut cost = (costs[(i - 1) * wide + j - 1] + other)
                        .min(costs[(i - 1) * wide + j] + 1)
                        .min(costs[i * wide + j - 1] + 1);
                    if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                        cost = cost.min(costs[(i - 2) * wide + j - 2] + 1);
                    }
                    cost
                }
            };
        }
    }
    costs[costs.len() - 1].min(usize::from(u8::MAX)) as u8
}

/// Whether a word of the name starts at `at`: after something that is
/// neither a letter nor a digit, where letters and digits meet, and at a
/// capital letter after a small one, which `written` tells when it is
/// the name as it is written and as long as `name`.
pub(super) fn starts_word(name: &[u8], written: Option<&[u8]>, at: usize) -> bool {
    let wordy = |b: u8| b.is_ascii_alphanumeric() || b >= 0x80;
    if !wordy(name[at]) {
        return false;
    }
    if at == 0 || !wordy(name[at - 1]) {
        return true;
    }
    if name[at].is_ascii_digit() != name[at - 1].is_ascii_digit() {
        // Not in the middle of a letter of several bytes.
        return name[at] & 0xc0 != 0x80;
    }
    written.is_some_and(|w| w[at].is_ascii_uppercase() && w[at - 1].is_ascii_lowercase())
}

/// Where in `name` the letters of `word` are, when the word is made of
/// the beginnings of words of the name in their order: each letter is
/// the first of a word or follows the letter before it. None when it is
/// not, and for a name longer than 128 bytes. `written` is as for
/// [`starts_word`].
pub(super) fn starts(word: &[u8], name: &[u8], written: Option<&[u8]>) -> Option<[u8; LONGEST]> {
    let long = word.len();
    if !(2..=LONGEST).contains(&long) || name.len() > 128 || name.len() < long {
        return None;
    }
    // Before anything else, the cheapest way to say no: the first
    // letter is in the name at all.
    memchr::memchr(word[0], name)?;
    // Each a set of places in the name, one bit for each.
    let (mut firsts, mut places) = (0u128, [0u128; 256]);
    let mut seen = [false; 256];
    for letter in word {
        seen[usize::from(*letter)] = true;
    }
    for (at, letter) in name.iter().enumerate() {
        if seen[usize::from(*letter)] {
            places[usize::from(*letter)] |= 1 << at;
        }
        if starts_word(name, written, at) {
            firsts |= 1 << at;
        }
    }
    // Where each letter of the word can be, with all before it placed.
    let mut can = [0u128; LONGEST];
    can[0] = firsts & places[usize::from(word[0])];
    for i in 1..long {
        let so_far = can[i - 1];
        if so_far == 0 {
            return None;
        }
        // The next letter of the name, or the first of a later word.
        let earliest = so_far.trailing_zeros();
        let later = match earliest {
            127 => 0,
            earliest => firsts & (u128::MAX << (earliest + 1)),
        };
        can[i] = ((so_far << 1) | later) & places[usize::from(word[i])];
    }
    if can[long - 1] == 0 {
        return None;
    }
    // From the last letter back: each as near the next as it can be.
    let mut at = [0u8; LONGEST];
    let mut next = can[long - 1].trailing_zeros();
    at[long - 1] = next as u8;
    for i in (0..long - 1).rev() {
        let beside = next > 0 && can[i] & (1 << (next - 1)) != 0;
        let here = match beside {
            true => next - 1,
            // The next letter starts a word, so any place before it will
            // do: the last one.
            false => 127 - (can[i] & ((1u128 << next) - 1)).leading_zeros(),
        };
        at[i] = here as u8;
        next = here;
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slip(word: &str, name: &str) -> Option<u8> {
        let most = slips_allowed(word.as_bytes());
        slips(word.as_bytes(), name.as_bytes(), most).map(|(cost, _)| cost)
    }

    #[test]
    fn a_word_with_a_slip_is_a_part_of_a_name() {
        assert_eq!(slip("report", "annual report.pdf"), Some(0));
        // A wrong letter, a missing one, one too many, two swapped.
        assert_eq!(slip("raport", "annual report.pdf"), Some(1));
        assert_eq!(slip("reort", "annual report.pdf"), Some(1));
        assert_eq!(slip("repoort", "annual report.pdf"), Some(1));
        assert_eq!(slip("reprot", "annual report.pdf"), Some(1));
        // Two slips are too many for a word this short.
        assert_eq!(slip("rapirt", "annual report.pdf"), None);
        assert_eq!(slip("budgte", "notes.txt"), None);
        // A long word may have two.
        assert_eq!(slip("phtographz", "photographs"), Some(2));
        // A short one none: `rome` does not find `home`.
        assert_eq!(slip("rome", "home"), None);
        assert_eq!(slip("rome", "rome"), Some(0));
        assert_eq!(slips_allowed("žalias".as_bytes()), 1);
        assert_eq!(slips_allowed("žali".as_bytes()), 0);
    }

    #[test]
    fn the_part_with_the_slip_is_told() {
        let part = |word: &str, name: &str| {
            let most = slips_allowed(word.as_bytes());
            slipped_part(word.as_bytes(), name.as_bytes(), most).map(|part| name[part].to_owned())
        };
        assert_eq!(
            part("raport", "annual report.pdf").as_deref(),
            Some("report")
        );
        assert_eq!(
            part("reprot", "annual report.pdf").as_deref(),
            Some("report")
        );
        assert_eq!(part("reort", "a report").as_deref(), Some("report"));
        assert_eq!(part("zzzzz", "annual report.pdf"), None);
    }

    fn first_letters(word: &str, name: &str) -> Option<Vec<usize>> {
        let lower = name.to_ascii_lowercase();
        let at = starts(word.as_bytes(), lower.as_bytes(), Some(name.as_bytes()))?;
        Some(at[..word.len()].iter().map(|at| usize::from(*at)).collect())
    }

    #[test]
    fn a_word_is_made_of_the_beginnings_of_the_words_of_a_name() {
        assert_eq!(
            first_letters("lta", "Letter to Anna.txt"),
            Some(vec![0, 7, 10])
        );
        assert_eq!(
            first_letters("letanna", "Letter to Anna.txt"),
            Some(vec![0, 1, 7, 10, 11, 12, 13])
        );
        // A capital letter after a small one starts a word, and so does
        // a digit after a letter.
        assert_eq!(first_letters("mr", "myReport"), Some(vec![0, 2]));
        assert_eq!(first_letters("img26", "img_2026.jpg"), None);
        assert_eq!(first_letters("i2j", "img2026.jpg"), Some(vec![0, 3, 8]));
        // Not letters from the middle of words.
        assert_eq!(first_letters("ltr", "Letter to Anna.txt"), None);
        assert_eq!(first_letters("eta", "Letter to Anna.txt"), None);
        // The same letter twice: the way that works is found.
        assert_eq!(first_letters("aab", "a ab"), Some(vec![0, 2, 3]));
        assert_eq!(first_letters("ab", "aa ab"), Some(vec![3, 4]));
    }
}
