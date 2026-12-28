//! The fonts for code, which are part of the program so that it looks the same
//! on every computer. `fonts/make.py` makes them.

use std::sync::LazyLock;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;

/// Defines the font families that `style.css` uses.
pub(crate) static FONT_FACES: LazyLock<String> = LazyLock::new(|| {
    let fonts: [(&str, &str, &[u8]); 7] = [
        ("code", "", include_bytes!("../fonts/code.woff2")),
        (
            "code",
            "font-style: italic; ",
            include_bytes!("../fonts/code-italic.woff2"),
        ),
        (
            "code",
            "font-weight: bold; ",
            include_bytes!("../fonts/code-bold.woff2"),
        ),
        ("symbols", "", include_bytes!("../fonts/symbols.woff2")),
        ("sums", "", include_bytes!("../fonts/sums.woff2")),
        ("narrow", "", include_bytes!("../fonts/narrow.woff2")),
        ("more", "", include_bytes!("../fonts/more.woff2")),
    ];
    let face = |(name, style, bytes)| {
        let data = BASE64_STANDARD.encode(bytes);
        format!(
            "@font-face {{ font-family: \"embeditor {name}\"; {style}\
             src: url(data:font/woff2;base64,{data}) format(\"woff2\"); }}\n"
        )
    };
    fonts.into_iter().map(face).collect()
});
