//! The `samestroke` command: `import` draws source code, `push` sends diagrams to the Samestroke app.

mod diagram;
mod java;
mod push;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
Usage: samestroke import <path>... [-o <file>] [--tests]
       samestroke push <path>... [--tag <tag>] [--repository <name>] [--name <name>]
       samestroke --version

import scans source files (Java) under each path and writes a PlantUML class diagram.

  -o, --output <file>  write the diagram to <file> instead of stdout
      --tests          include test sources (src/test), skipped by default

push sends diagram files, or those under a directory, to your library in the Samestroke app, with
the access token in SAMESTROKE_TOKEN. Make one there, from the account menu.

      --tag <tag>          also release the diagrams as this version
      --repository <name>  the repository they come from, such as acme/shop; found by itself in
                           GitHub Actions, GitLab CI and any clone with a remote
      --name <name>        what to call the diagram of one file in the library, instead of the
                           file's name; only the push that adds it reads this
";

/// Build output directories (Maven, Gradle, IDEs); generated sources there would duplicate types.
const BUILD_DIRS: &[&str] = &["target", "build", "out", "bin"];

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("samestroke: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return Ok(());
    }
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("import") => import(args),
        Some("push") => push::run(args),
        Some("-V" | "--version") => {
            println!("samestroke {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err(format!("expected a command\n\n{USAGE}")),
    }
}

/// `samestroke import`: one class diagram of the types that the source files declare.
fn import(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut paths = Vec::new();
    let mut output = None;
    let mut tests = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--output" => output = Some(args.next().ok_or("-o needs a file")?),
            "--tests" => tests = true,
            a if a.starts_with('-') => return Err(format!("unknown option `{a}`\n\n{USAGE}")),
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    if paths.is_empty() {
        return Err(format!("no path given\n\n{USAGE}"));
    }

    let mut files = Vec::new();
    for p in &paths {
        let skip = |parent: &Path, name: &str| {
            let is_test = name == "test" && parent.ends_with("src");
            // Output directories sit next to `src`; elsewhere the name may be a Java package.
            let is_output = BUILD_DIRS.contains(&name) && parent.join("src").is_dir();
            is_output || (is_test && !tests)
        };
        collect(p, &["java"], &skip, &mut files).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    files.sort();
    files.dedup();

    let mut parsed = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = java::parse(&src);
        if file.has_errors {
            eprintln!(
                "samestroke: {}: syntax errors, some declarations may be missing",
                path.display()
            );
        }
        parsed.push(file);
    }
    let types = java::resolve(parsed);
    let text = diagram::render(&types);

    match output {
        Some(out) => std::fs::write(&out, &text).map_err(|e| format!("{out}: {e}"))?,
        None => print!("{text}"),
    }
    eprintln!(
        "samestroke: {} types from {} files",
        types.len(),
        files.len()
    );
    Ok(())
}

/// Adds `path`, or the files under it, that have one of `extensions`. Leaves out hidden directories,
/// `node_modules` and those that `skip` names by their parent and name.
fn collect(
    path: &Path,
    extensions: &[&str],
    skip: &dyn Fn(&Path, &str) -> bool,
    out: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    if path.is_file() {
        let extension = path.extension().and_then(|e| e.to_str());
        if extension.is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e))) {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        // Symbolic links inside the tree are not followed: they can loop or duplicate files.
        if entry.file_type()?.is_symlink() {
            continue;
        }
        let child = entry.path();
        if child.is_dir() {
            let name = entry.file_name();
            let name = name.to_str().unwrap_or("");
            if name.starts_with('.') || name == "node_modules" || skip(path, name) {
                continue;
            }
        }
        collect(&child, extensions, skip, out)?;
    }
    Ok(())
}
