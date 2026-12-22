//! `samestroke import <path>... [-o out.puml] [--tests]`: scans source files and writes one PlantUML
//! class diagram of the types they declare.

mod diagram;
mod java;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
Usage: samestroke import <path>... [-o <file>] [--tests]
       samestroke --version

Scans source files (Java) under each path and writes a PlantUML class diagram.

  -o, --output <file>  write the diagram to <file> instead of stdout
      --tests          include test sources (src/test), skipped by default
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
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("import") => {}
        Some("-h" | "--help") => {
            print!("{USAGE}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("samestroke {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => return Err(format!("expected a command\n\n{USAGE}")),
    }
    let mut paths = Vec::new();
    let mut output = None;
    let mut tests = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--output" => output = Some(args.next().ok_or("-o needs a file")?),
            "--tests" => tests = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            a if a.starts_with('-') => return Err(format!("unknown option `{a}`\n\n{USAGE}")),
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    if paths.is_empty() {
        return Err(format!("no path given\n\n{USAGE}"));
    }

    let mut files = Vec::new();
    for p in &paths {
        collect(p, tests, &mut files).map_err(|e| format!("{}: {e}", p.display()))?;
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

fn collect(path: &Path, tests: bool, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if path.is_file() {
        if path.extension().is_some_and(|e| e == "java") {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        // Symbolic links inside the tree are not followed: they can loop or duplicate sources.
        if entry.file_type()?.is_symlink() {
            continue;
        }
        let child = entry.path();
        if child.is_dir() {
            let name = entry.file_name();
            let name = name.to_str().unwrap_or("");
            let is_test = name == "test" && path.ends_with("src");
            // Output directories sit next to `src`; elsewhere the name may be a Java package.
            let is_output = BUILD_DIRS.contains(&name) && path.join("src").is_dir();
            if name.starts_with('.') || name == "node_modules" || is_output || (is_test && !tests) {
                continue;
            }
        }
        collect(&child, tests, out)?;
    }
    Ok(())
}
