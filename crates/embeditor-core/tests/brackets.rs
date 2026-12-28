//! Which brackets go together, and what's shaded when the cursor is by one.

use embeditor_core::syntax::{Brackets, Kind, Token};

/// Every bracket is a token, except in a comment, which starts with `;`.
fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut comment = false;
    for (at, c) in text.chars().enumerate() {
        comment = c != '\n' && (comment || c == ';');
        if "()[]{}".contains(c) && !comment {
            out.push(Token {
                range: at..at + 1,
                kind: Kind::Paren,
                ignored: false,
            });
        }
    }
    out
}

fn brackets(text: &str) -> Brackets {
    Brackets::new(text, &tokens(text))
}

/// Each bracket's depth, or `!` if it's wrong.
fn depths(text: &str) -> String {
    brackets(text)
        .iter()
        .map(|b| match b.wrong {
            true => "!".to_owned(),
            false => b.depth.to_string(),
        })
        .collect()
}

/// The parts that are shaded, with their depths, or `!` if they're wrong. The
/// cursor is at the `|`.
fn shades(text: &str) -> Vec<String> {
    let caret = text.chars().position(|c| c == '|').unwrap();
    let text = text.replace('|', "");
    let chars: Vec<char> = text.chars().collect();
    brackets(&text)
        .shades(caret)
        .into_iter()
        .map(|shade| {
            let depth = match shade.wrong {
                true => "!".to_owned(),
                false => shade.depth.to_string(),
            };
            format!("{depth} {}", chars[shade.range].iter().collect::<String>())
        })
        .collect()
}

#[test]
fn a_pair_has_one_depth() {
    for (text, expected) in [
        ("", ""),
        ("()", "00"),
        ("λ (a [b] {c (d)}) (e)", "0111221000"),
        ("(a ; )\n)", "00"),
    ] {
        assert_eq!(depths(text), expected, "in {text}");
    }
}

#[test]
fn wrong_brackets() {
    for (text, expected) in [
        (")", "!"),
        ("a) (b)", "!00"),
        ("(a]", "0!"),
        // The outer pair is still a pair.
        ("(a (b] c)", "01!0"),
        // One that isn't closed yet may only be unfinished.
        ("(a (b)", "011"),
    ] {
        assert_eq!(depths(text), expected, "in {text}");
    }
}

#[test]
fn depths_start_again_with_a_line() {
    // Typing the first bracket doesn't change the colors of the rest.
    assert_eq!(depths("(define\n(f (x))\n (g)"), "0011011");
    assert_eq!(depths("(a\n(b)\n(c)\n(d))"), "00000000");
}

#[test]
fn a_token_can_have_more_than_a_bracket() {
    let paren = |range| Token {
        range,
        kind: Kind::Paren,
        ignored: false,
    };
    let all = Brackets::new("#(a)", &[paren(0..2), paren(3..4)]);
    assert_eq!(all.shades(0).len(), 1);
    assert_eq!(all.shades(0)[0].range, 0..4);
    assert!(all.shades(1).is_empty());
}

#[test]
fn shades_are_nested() {
    assert_eq!(
        shades("a |(b [c (d)] {e}) (f)"),
        ["0 (b [c (d)] {e})", "1 [c (d)]", "2 (d)", "1 {e}"]
    );
    // After the closing bracket is the same as before the opening one.
    assert_eq!(shades("(b [c (d)] {e})|"), shades("|(b [c (d)] {e})"));
    assert_eq!(shades("(b [c (d)]| {e})"), ["1 [c (d)]", "2 (d)"]);
}

#[test]
fn only_brackets_next_to_the_cursor_shade() {
    let none: [&str; 0] = [];
    for text in ["|a (b)", "(|b)", "(b|)", "(b) |", "(b ; c)|\n)", "|"] {
        assert_eq!(shades(text), none, "in {text}");
    }
    assert_eq!(shades("(a)|(b)"), ["0 (a)", "0 (b)"]);
    assert_eq!(shades("(|(a))"), ["1 (a)"]);
    assert_eq!(shades("((a)|)"), ["1 (a)"]);
}

#[test]
fn wrong_pairs_are_shaded_differently() {
    assert_eq!(shades("|(a]"), ["! (a]"]);
    assert_eq!(shades("(a]|"), ["! (a]"]);
    assert_eq!(shades("|(a (b] c)"), ["0 (a (b] c)", "! (b]"]);
    // Only the bracket itself, if there's no other.
    assert_eq!(shades("a)| b"), ["! )"]);
    assert_eq!(shades("|(a (b)"), ["! ("]);
}

/// In every short text, what's shaded first is by the cursor, and a part is wrong
/// exactly when its ends don't match.
#[test]
fn all_short_texts() {
    let marks = ['(', ')', '[', ']', ' ', '\n'];
    for n in 0..marks.len().pow(6) {
        let text: String = (0..6)
            .map(|i| marks[n / marks.len().pow(i) % marks.len()])
            .collect();
        let all = brackets(&text);
        let chars: Vec<char> = text.chars().collect();
        for caret in 0..=chars.len() {
            let shades = all.shades(caret);
            let first = shades.first().map(|shade| &shade.range);
            assert!(first.is_none_or(|r| r.start == caret || r.end == caret));
            for shade in shades {
                assert!(shade.range.end <= chars.len());
                let [first, .., last] = chars[shade.range.clone()] else {
                    assert!(shade.wrong, "in {text:?}");
                    continue;
                };
                let pair = matches!((first, last), ('(', ')') | ('[', ']'));
                assert_eq!(pair, !shade.wrong, "in {text:?}");
            }
        }
    }
}
