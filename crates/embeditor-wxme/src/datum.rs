//! A reader for the parts of Racket's notation that WXME files use.
//!
//! Data live in a table and refer to each other by index. Nothing here is
//! recursive, so deeply nested input can't exhaust the stack, and data that
//! the file shares (`#0=` and `#0#`) are shared here too.

use std::collections::HashMap;
use std::sync::Arc;

use crate::Error;

pub type Ref = usize;

#[derive(Clone, Debug, PartialEq)]
pub enum Datum {
    /// Fractions too: we need no more precision than this.
    Number(f64),
    Text(String),
    Bytes(Arc<[u8]>),
    /// Also `#t`, `#f`, and the like.
    Symbol(String),
    /// Also hash tables, whose contents we never need.
    List(Vec<Ref>),
    Vector(Vec<Ref>),
}

pub struct Reader<'a> {
    src: &'a [u8],
    pos: usize,
    data: Vec<Datum>,
}

struct Open {
    vector: bool,
    items: Vec<Ref>,
    labels: Vec<u64>,
}

fn is_delimiter(c: u8) -> bool {
    c.is_ascii_whitespace() || b"()[]{}\";,'`".contains(&c)
}

impl<'a> Reader<'a> {
    pub fn new(src: &'a [u8], pos: usize) -> Self {
        let data = Vec::new();
        Self { src, pos, data }
    }

    pub fn get(&self, r: Ref) -> &Datum {
        &self.data[r]
    }

    /// Forget all data read so far, whose indexes are then invalid.
    pub fn clear(&mut self) {
        self.data.clear();
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Go back to an earlier position.
    pub fn rewind(&mut self, pos: usize) {
        self.pos = pos;
    }

    pub fn since(&self, start: usize) -> &'a [u8] {
        &self.src[start..self.pos]
    }

    pub fn error(&self, expected: &'static str) -> Error {
        let at = self.pos;
        Error::Malformed { expected, at }
    }

    fn rest(&self) -> &'a [u8] {
        &self.src[self.pos..]
    }

    /// Consume exactly this many bytes.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let bytes = self.rest().get(..n).ok_or(self.error("more data"))?;
        self.pos += n;
        Ok(bytes)
    }

    pub fn expect(&mut self, c: u8, expected: &'static str) -> Result<(), Error> {
        if self.rest().first() != Some(&c) {
            return Err(self.error(expected));
        }
        self.pos += 1;
        Ok(())
    }

    /// Skip white space and comments.
    pub fn skip_space(&mut self) -> Result<(), Error> {
        loop {
            match self.rest() {
                [c, ..] if c.is_ascii_whitespace() => self.pos += 1,
                [b';', ..] => {
                    let line = self.rest().iter().position(|c| *c == b'\n');
                    self.pos += line.unwrap_or(self.rest().len());
                }
                [b'#', b'|', ..] => {
                    let mut depth = 0;
                    loop {
                        match self.rest() {
                            [b'#', b'|', ..] => {
                                depth += 1;
                                self.pos += 2;
                            }
                            [b'|', b'#', ..] => {
                                depth -= 1;
                                self.pos += 2;
                            }
                            [_, ..] => self.pos += 1,
                            [] => return Err(self.error("the end of a comment")),
                        }
                        if depth == 0 {
                            break;
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    pub fn read(&mut self) -> Result<Ref, Error> {
        let mut open = Vec::<Open>::new();
        let mut labels = Vec::new(); // those just before the next datum
        let mut labeled = HashMap::<u64, Ref>::new();
        loop {
            self.skip_space()?;
            let begin = |vector, labels: &mut Vec<u64>| Open {
                vector,
                items: Vec::new(),
                labels: std::mem::take(labels),
            };
            let done = match self.rest() {
                [b'(' | b'[' | b'{', ..] => {
                    self.pos += 1;
                    open.push(begin(false, &mut labels));
                    continue;
                }
                [b')' | b']' | b'}', ..] => {
                    let Some(Open {
                        vector,
                        items,
                        labels: own,
                    }) = open.pop()
                    else {
                        return Err(self.error("a datum"));
                    };
                    self.pos += 1;
                    labels = own;
                    self.add(if vector {
                        Datum::Vector(items)
                    } else {
                        Datum::List(items)
                    })
                }
                [b'"', ..] => {
                    self.pos += 1;
                    let text = String::from_utf8(self.quoted()?);
                    let text = text.map_err(|_| self.error("UTF-8 text"))?;
                    self.add(Datum::Text(text))
                }
                [b'#', b'"', ..] => {
                    self.pos += 2;
                    let bytes = self.quoted()?.into();
                    self.add(Datum::Bytes(bytes))
                }
                [b'#', b'(', ..] => {
                    self.pos += 2;
                    open.push(begin(true, &mut labels));
                    continue;
                }
                [b'#', b'0'..=b'9', ..] => {
                    self.pos += 1;
                    let n = self.digits()?;
                    match self.take(1)? {
                        b"=" => {
                            labels.push(n);
                            continue;
                        }
                        b"#" => *labeled.get(&n).ok_or(self.error("a known label"))?,
                        b"(" => {
                            open.push(begin(true, &mut labels));
                            continue;
                        }
                        _ => return Err(self.error("a label")),
                    }
                }
                [b'#', b'h', ..] => {
                    // The list of entries follows.
                    self.token();
                    continue;
                }
                [_, ..] => {
                    let datum = self.atom()?;
                    self.add(datum)
                }
                [] => return Err(self.error("a datum")),
            };
            for label in labels.drain(..) {
                labeled.insert(label, done);
            }
            match open.last_mut() {
                Some(outer) => outer.items.push(done),
                None => return Ok(done),
            }
        }
    }

    fn add(&mut self, datum: Datum) -> Ref {
        self.data.push(datum);
        self.data.len() - 1
    }

    pub fn digits(&mut self) -> Result<u64, Error> {
        let n = self
            .rest()
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        let digits = std::str::from_utf8(self.take(n)?).expect("digits are ASCII");
        digits.parse().map_err(|_| self.error("a number"))
    }

    fn token(&mut self) -> &'a [u8] {
        let n = self
            .rest()
            .iter()
            .take_while(|c| !is_delimiter(**c))
            .count();
        self.take(n).expect("it was just counted")
    }

    fn atom(&mut self) -> Result<Datum, Error> {
        let token = self.token();
        if token.is_empty() {
            return Err(self.error("a datum"));
        }
        let token = String::from_utf8_lossy(token);
        Ok(match number(&token) {
            Some(n) => Datum::Number(n),
            None => Datum::Symbol(token.into_owned()),
        })
    }

    /// The rest of a string or byte string.
    fn quoted(&mut self) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        loop {
            match self.take(1)?[0] {
                b'"' => return Ok(out),
                b'\\' => self.escape(&mut out)?,
                c => out.push(c),
            }
        }
    }

    fn escape(&mut self, out: &mut Vec<u8>) -> Result<(), Error> {
        let c = self.take(1)?[0];
        let (radix, most) = match c {
            b'0'..=b'7' => {
                self.pos -= 1;
                (8, 3)
            }
            b'x' => (16, 2),
            b'u' => (16, 4),
            b'U' => (16, 8),
            b'\n' => return Ok(()), // a broken line
            c => {
                out.push(match c {
                    b'a' => 7,
                    b'b' => 8,
                    b't' => b'\t',
                    b'n' => b'\n',
                    b'v' => 11,
                    b'f' => 12,
                    b'r' => b'\r',
                    b'e' => 27,
                    c => c,
                });
                return Ok(());
            }
        };
        let is_digit = |c: &&u8| (**c as char).is_digit(radix);
        let n = self.rest().iter().take(most).take_while(is_digit).count();
        let digits = std::str::from_utf8(self.take(n)?).expect("digits are ASCII");
        let code = u32::from_str_radix(digits, radix).map_err(|_| self.error("an escape"))?;
        if let b'u' | b'U' = c {
            let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
            out.extend(c.encode_utf8(&mut [0; 4]).bytes());
        } else {
            out.push(u8::try_from(code).map_err(|_| self.error("a byte"))?);
        }
        Ok(())
    }
}

fn number(token: &str) -> Option<f64> {
    match token {
        "+inf.0" => return Some(f64::INFINITY),
        "-inf.0" => return Some(f64::NEG_INFINITY),
        "+nan.0" => return Some(f64::NAN),
        _ => {}
    }
    // Rust also accepts words like "inf", which are symbols in Racket.
    if !token.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    match token.split_once('/') {
        Some((top, bottom)) => Some(top.parse::<f64>().ok()? / bottom.parse::<f64>().ok()?),
        None => token.parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str) -> String {
        fn show(reader: &Reader, r: Ref) -> String {
            let all = |items: &[Ref]| {
                let items = items.iter().map(|r| show(reader, *r));
                items.collect::<Vec<_>>().join(" ")
            };
            match reader.get(r) {
                Datum::Number(n) => n.to_string(),
                Datum::Text(s) => format!("{s:?}"),
                Datum::Bytes(b) => format!("{b:?}"),
                Datum::Symbol(s) => s.clone(),
                Datum::List(items) => format!("({})", all(items)),
                Datum::Vector(items) => format!("<{}>", all(items)),
            }
        }
        let mut reader = Reader::new(src.as_bytes(), 0);
        match reader.read() {
            Ok(r) => show(&reader, r),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn data() {
        assert_eq!(
            read(" ; no\n #| #| |# |# (1 -2.5 1/4 1e-3)"),
            "(1 -2.5 0.25 0.001)"
        );
        assert_eq!(
            read(r#"#(struct:a "b\"\u3bb" #f #hash((1 . 2)))"#),
            "<struct:a \"b\\\"λ\" #f ((1 . 2))>"
        );
        assert_eq!(read(r#"#"\211P\0001\e\x7f""#), "[137, 80, 0, 49, 27, 127]");
        assert_eq!(read("(#0=(1) #0# #0#)"), "((1) (1) (1))");
    }

    #[test]
    fn nonsense_is_an_error() {
        for src in [
            "",
            "(",
            ")",
            "\"a",
            "#0=(#0#)",
            "#|",
            "#5#",
            "\"\\x\"",
            "#\"\\777\"",
        ] {
            assert!(read(src).starts_with("not a valid WXME file"), "{src}");
        }
    }

    #[test]
    fn deep_nesting_is_fine() {
        let deep = "(".repeat(1_000_000) + &")".repeat(1_000_000);
        assert!(Reader::new(deep.as_bytes(), 0).read().is_ok());
    }
}
