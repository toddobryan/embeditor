//! Converts files from DrRacket for use in embeditor. The originals are left
//! alone, and nothing is overwritten.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use embeditor_core::{Document, ExportCtx, ZIP_EXTENSION, archive_files, export, folder};
use embeditor_wxme::{convert, is_wxme};

const USAGE: &str = "\
Usage: embeditor-convert [--zip | --program] [-o FOLDER] FILE-OR-FOLDER...

Converts programs that DrRacket saved with images or boxes in them. Each
becomes a folder of its own, named after the file. Given a folder, converts
all such files in it and the folders inside it. Ordinary text files need no
converting and are skipped.

  --zip       Make a .mbdz file of each program, a zip, instead of a folder
  --program   Also put program.rkt in each folder, which Racket can run
  -o FOLDER   Put the results there instead of beside the originals
";

#[derive(Default)]
struct Options {
    zip: bool,
    program: bool,
    out: Option<PathBuf>,
}

fn main() -> ExitCode {
    let mut options = Options::default();
    let mut paths = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--zip") => options.zip = true,
            Some("--program") => options.program = true,
            Some("-o") if let Some(out) = args.next() => options.out = Some(out.into()),
            Some("-h" | "--help") => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            Some(other) if other.starts_with('-') => {
                eprint!("{USAGE}");
                return ExitCode::from(2);
            }
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    if paths.is_empty() || options.zip && options.program {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }

    let (mut done, mut skipped, mut failed) = (0, 0, 0);
    for path in paths {
        // Files are found first, so we never go through our own results.
        let mut files = Vec::new();
        if path.is_dir() {
            if let Err(e) = find(&path, Path::new(""), &mut files) {
                eprintln!("{}: {e}", path.display());
                failed += 1;
            }
        } else {
            let name = path.file_name().unwrap_or_default().into();
            files.push((path, name));
        }
        for (file, name) in files {
            match convert_file(&file, &name, &options) {
                Ok(Some((to, notes))) => {
                    println!("{} -> {}", file.display(), to.display());
                    for note in notes {
                        println!("    note: {note}");
                    }
                    done += 1;
                }
                Ok(None) => skipped += 1,
                Err(e) => {
                    eprintln!("{}: {e}", file.display());
                    failed += 1;
                }
            }
        }
    }
    println!("{done} converted, {skipped} skipped, {failed} failed");
    if failed > 0 {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Find Racket files, each with its path relative to where we started.
/// Links aren't followed.
fn find(dir: &Path, name: &Path, files: &mut Vec<(PathBuf, PathBuf)>) -> std::io::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let (path, name) = (entry.path(), name.join(entry.file_name()));
        let kind = entry.file_type()?;
        let extension = path.extension().unwrap_or_default();
        if kind.is_dir() {
            find(&path, &name, files)?;
        } else if kind.is_file() && ["rkt", "scm", "ss"].iter().any(|e| extension == *e) {
            files.push((path, name));
        }
    }
    Ok(())
}

/// Returns where the result went and what to say about it, or `None` if the
/// file is ordinary text.
fn convert_file(
    file: &Path,
    name: &Path,
    options: &Options,
) -> Result<Option<(PathBuf, Vec<String>)>, String> {
    let bytes = fs::read(file).map_err(|e| e.to_string())?;
    if !is_wxme(&bytes) {
        return Ok(None);
    }
    let converted = convert(&bytes).map_err(|e| e.to_string())?;
    let doc = converted.document;
    let to = match &options.out {
        Some(out) => out.join(name),
        None => file.to_owned(),
    };
    let to = match (options.zip, archive_files(&doc)) {
        (false, _) => to.with_extension(""),
        (true, Some(_)) => to.with_extension(ZIP_EXTENSION),
        // Without snips it's just text, but mustn't replace the original.
        (true, None) => to.with_extension("text.rkt"),
    };
    if fs::symlink_metadata(&to).is_ok() {
        return Err(format!("{} already exists", to.display()));
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if options.zip {
        fs::write(&to, embeditor_core::save(&doc)).map_err(|e| e.to_string())?;
    } else {
        folder::save(&doc, &to).map_err(|e| e.to_string())?;
    }
    let mut notes = converted.notes;
    if options.program
        && let Err(e) = write_program(&doc, &to)
    {
        notes.push(format!("there's no program.rkt: {e}"));
    }
    Ok(Some((to, notes)))
}

fn write_program(doc: &Document, dir: &Path) -> Result<(), String> {
    let program = export(doc, &ExportCtx::new("racket")).map_err(|e| e.to_string())?;
    fs::write(dir.join("program.rkt"), program.text).map_err(|e| e.to_string())
}
