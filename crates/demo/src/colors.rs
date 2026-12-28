//! Just enough of Racket's tokens to show what the editor does with them:
//! comments to the end of a line, strings, numbers, booleans, and brackets. The
//! `rust-racket` project has the rest, but it depends on this one.

use embeditor_core::is_embed_char;
use embeditor_core::syntax::{Kind, Token};

pub fn tokens(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let (kind, len) = match c {
            '(' | ')' | '[' | ']' | '{' | '}' => (Kind::Paren, 1),
            ';' => {
                let line = chars[at..].iter().take_while(|&&c| c != '\n');
                (Kind::Comment, line.count())
            }
            '"' => string(&chars[at..]),
            _ => {
                let word = chars[at..].iter().take_while(|&&c| in_word(c));
                let word: String = word.collect();
                let len = word.chars().count().max(1);
                let Some(kind) = word_kind(&word) else {
                    at += len;
                    continue;
                };
                (kind, len)
            }
        };
        out.push(Token {
            range: at..at + len,
            kind,
            ignored: false,
        });
        at += len;
    }
    out
}

fn in_word(c: char) -> bool {
    !c.is_whitespace() && !"()[]{};\"".contains(c) && !is_embed_char(c)
}

/// Only whole numbers, decimals, and fractions.
fn word_kind(word: &str) -> Option<Kind> {
    if ["#true", "#false"].contains(&word) {
        return Some(Kind::Boolean);
    }
    let digits = word.strip_prefix(['+', '-']).unwrap_or(word);
    let all_digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let is_number = match digits.split_once(['.', '/']) {
        Some((before, after)) if digits.contains('/') => {
            !before.is_empty() && !after.is_empty() && all_digits(before) && all_digits(after)
        }
        Some((before, after)) => digits.len() > 1 && all_digits(before) && all_digits(after),
        None => !digits.is_empty() && all_digits(digits),
    };
    is_number.then_some(Kind::Number)
}

/// A string, which is an error if it has no end.
fn string(chars: &[char]) -> (Kind, usize) {
    let mut i = 1;
    while let Some(&c) = chars.get(i) {
        match c {
            '"' => return (Kind::String, i + 1),
            '\\' => i += 2,
            _ => i += 1,
        }
    }
    (Kind::Error, chars.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brackets_in_strings_and_comments_dont_count() {
        let kinds = |text| -> Vec<_> {
            let tokens = tokens(text).into_iter();
            tokens.map(|t| (t.range, t.kind)).collect()
        };
        assert_eq!(
            kinds(
                r#"(a "(\"" ; (
]"#
            ),
            [
                (0..1, Kind::Paren),
                (3..8, Kind::String),
                (9..12, Kind::Comment),
                (13..14, Kind::Paren),
            ]
        );
        assert_eq!(kinds(r#""a\"#), [(0..3, Kind::Error)]);
    }

    #[test]
    fn numbers_and_booleans() {
        for (word, kind) in [
            ("90", Some(Kind::Number)),
            ("-1.5", Some(Kind::Number)),
            (".5", Some(Kind::Number)),
            ("2/3", Some(Kind::Number)),
            ("#true", Some(Kind::Boolean)),
            ("-", None),
            (".", None),
            ("/", None),
            ("1/", None),
            ("x1", None),
            ("1.2.3", None),
        ] {
            let kinds: Vec<_> = tokens(word).into_iter().map(|t| t.kind).collect();
            assert_eq!(kinds, Vec::from_iter(kind), "{word}");
        }
    }
}
