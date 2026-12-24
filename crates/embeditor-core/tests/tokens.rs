//! Our tokens against those of DrRacket's own lexer. See `tokens.rkt`.

use embeditor_core::syntax::{Kind, Language, Token};
use serde::Deserialize;

#[derive(Deserialize)]
struct Sample {
    text: String,
    /// Start, end, kind, and whether it's commented out with `#;`.
    tokens: Vec<(usize, usize, String, bool)>,
}

fn kind(name: &str) -> Kind {
    match name {
        "comment" | "sexp-comment" => Kind::Comment,
        "string" => Kind::String,
        "constant" => Kind::Constant,
        "symbol" => Kind::Symbol,
        "hash-colon-keyword" => Kind::Keyword,
        "parenthesis" => Kind::Paren,
        "error" => Kind::Error,
        "other" => Kind::Other,
        _ => panic!("unknown kind {name}"),
    }
}

#[test]
fn tokens_are_the_same_as_drrackets() {
    let path = std::env::var("EMBEDITOR_TOKENS").unwrap_or("tests/samples/tokens.jsonl".into());
    let samples = std::fs::read_to_string(path).unwrap();
    let mut wrong = 0;
    let mut count = 0;
    for line in samples.lines() {
        let sample: Sample = serde_json::from_str(line).unwrap();
        let expected = sample
            .tokens
            .iter()
            .map(|(start, end, name, ignored)| Token {
                range: *start..*end,
                kind: kind(name),
                ignored: *ignored,
            })
            .collect::<Vec<_>>();
        let found = Language::Racket.tokens(&sample.text);
        count += expected.len();
        if found == expected {
            continue;
        }
        wrong += 1;
        if wrong <= 20 {
            let i = (0..).find(|&i| found.get(i) != expected.get(i)).unwrap();
            let at = expected.get(i).or(found.get(i)).unwrap().range.start;
            let near: String = sample.text.chars().skip(at).take(40).collect();
            println!(
                "at {near:?}\n  found    {:?}\n  expected {:?}",
                found.get(i),
                expected.get(i)
            );
        }
    }
    assert!(count > 0);
    assert_eq!(wrong, 0, "of {} programs", samples.lines().count());
}
