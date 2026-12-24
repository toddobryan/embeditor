//! Convert between the zip and folder forms of a document.
//!
//! ```text
//! cargo run -p embeditor-core --example convert -- program.mbdz program/
//! cargo run -p embeditor-core --example convert -- program/ program.mbdz
//! ```

use std::path::Path;

use embeditor_core::{EmbedRegistry, folder, load, save};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = args.as_slice() else {
        return Err("usage: convert FROM TO".into());
    };
    let (from, to) = (Path::new(from), Path::new(to));
    let registry = EmbedRegistry::with_builtins();
    if from.is_dir() {
        std::fs::write(to, save(&folder::load(from, &registry)?))?;
    } else {
        folder::save(&load(&std::fs::read(from)?, &registry)?, to)?;
    }
    Ok(())
}
