//! `samestroke push`: keeps the diagram files of a repository in the user's library in the Samestroke
//! app. A diagram there is known by its repository and file, so each push updates the same one.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};
use ureq::Agent;

use crate::{USAGE, collect};

const APP: &str = "https://app.samestroke.com";

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut paths = Vec::new();
    let (mut tag, mut repository, mut name) = (None, None, None);
    while let Some(arg) = args.next() {
        let option = match arg.as_str() {
            "--tag" => &mut tag,
            "--repository" => &mut repository,
            "--name" => &mut name,
            a if a.starts_with('-') => return Err(format!("unknown option `{a}`\n\n{USAGE}")),
            _ => {
                paths.push(PathBuf::from(arg));
                continue;
            }
        };
        *option = Some(args.next().ok_or_else(|| format!("{arg} needs a value"))?);
    }
    if paths.is_empty() {
        return Err(format!("no path given\n\n{USAGE}"));
    }
    // Never an option: other programs can read those, and logs keep them.
    let token = variable("SAMESTROKE_TOKEN").ok_or_else(|| {
        format!("set SAMESTROKE_TOKEN to an access token: make one at {APP}, from the account menu")
    })?;

    let api = Api::of_app()?;
    let mut files = Vec::new();
    for path in &paths {
        // A file that is named is always sent: the app says what is wrong with it.
        if path.is_file() {
            files.push(path.clone());
            continue;
        }
        let extensions: Vec<&str> = api.extensions.iter().map(String::as_str).collect();
        collect(path, &extensions, &|_, _| false, &mut files)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if files.is_empty() {
        return Err("no diagram files found".into());
    }
    let mut sources = Vec::new();
    for path in files {
        let source = Source::of(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    sources.sort_by(|a, b| a.file.cmp(&b.file));
    if name.is_some() && sources.len() > 1 {
        return Err("--name takes one file".into());
    }
    let top = &sources[0].top;
    if sources.iter().any(|s| s.top != *top) {
        return Err("the files are in more than one repository: push each on its own".into());
    }
    let repository = match repository.or_else(|| repository_of(top)) {
        Some(repository) => repository,
        None => return Err("name the repository: --repository acme/shop".into()),
    };
    let commit = commit_of(top);

    let mut failed = 0;
    for Source { path, file, .. } in &sources {
        let pushed = std::fs::read_to_string(path)
            .map_err(|e| Refusal::File(e.to_string()))
            .and_then(|text| {
                api.push(&json!({
                    "token": token, "repository": repository, "file": file, "name": name, "tag": tag, "commit": commit,
                    // As the app reads a file: a byte order mark is none of its text.
                    "text": text.strip_prefix('\u{feff}').unwrap_or(&text),
                }))
            });
        match pushed {
            Ok(answer) => println!("{file}: {}", told(&answer, tag.as_deref())),
            Err(Refusal::File(why)) => {
                eprintln!("samestroke: {file}: {why}");
                failed += 1;
            }
            // The other files would fail the same way.
            Err(Refusal::All(why)) => return Err(why),
        }
    }
    match failed {
        0 => Ok(()),
        _ => Err(format!("{failed} of {} files not pushed", sources.len())),
    }
}

/// A set, not empty variable of the environment.
fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// A diagram file and where it is in its repository.
#[derive(PartialEq)]
struct Source {
    path: PathBuf,
    /// The top of the repository, or the current directory outside of one.
    top: PathBuf,
    /// The path from `top`, with `/` between its parts on every system.
    file: String,
}

impl Source {
    fn of(path: &Path) -> Result<Source, String> {
        // Of the directory only: a linked file is known by where the link is.
        let dir = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        let dir = dir.canonicalize().map_err(|e| e.to_string())?;
        let path = dir.join(path.file_name().ok_or("not a file")?);
        // Not asked of git, which refuses in a container where the files belong to another user.
        let top = match dir.ancestors().find(|d| d.join(".git").exists()) {
            Some(top) => top.to_path_buf(),
            None => Path::new(".").canonicalize().map_err(|e| e.to_string())?,
        };
        let inside = path.strip_prefix(&top).map_err(|_| "not in a repository")?;
        let parts: Option<Vec<&str>> = inside.iter().map(|part| part.to_str()).collect();
        let file = parts.ok_or("its name is not Unicode")?.join("/");
        Ok(Source { path, top, file })
    }
}

fn git(top: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(top)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_string())
}

/// The name of a repository, as its CI or its remote has it.
fn repository_of(top: &Path) -> Option<String> {
    variable("GITHUB_REPOSITORY")
        .or_else(|| variable("CI_PROJECT_PATH"))
        .or_else(|| name_in(&git(top, &["remote", "get-url", "origin"])?))
}

fn commit_of(top: &Path) -> Option<String> {
    variable("GITHUB_SHA")
        .or_else(|| variable("CI_COMMIT_SHA"))
        .or_else(|| git(top, &["rev-parse", "HEAD"]))
}

/// `acme/shop` in `git@github.com:acme/shop.git` and `https://user:secret@host/acme/shop`; none in
/// the path of a local remote.
fn name_in(remote: &str) -> Option<String> {
    let path = match remote.split_once("://") {
        Some(("file", _)) => return None,
        Some((_, address)) => address.split_once('/')?.1,
        // `host:path`; a drive of Windows has one letter.
        None => {
            remote
                .split_once(':')
                .filter(|(host, _)| host.len() > 1 && !host.contains('/'))?
                .1
        }
    };
    let name = path.trim_matches('/').trim_end_matches(".git");
    (!name.is_empty()).then(|| name.to_string())
}

/// Why something was not pushed.
enum Refusal {
    /// Of one file.
    File(String),
    /// Of the token or the connection.
    All(String),
}

/// Where the app takes diagrams. The app tells, so that a copy of this tool that nobody updates still
/// works after that has moved.
struct Api {
    agent: Agent,
    url: String,
    key: String,
    /// The extensions of diagram files, without their dot.
    extensions: Vec<String>,
}

impl Api {
    fn of_app() -> Result<Api, String> {
        // For the tests, and for a copy of the app on this computer.
        let other = variable("SAMESTROKE_APP");
        let app = other.as_deref().unwrap_or(APP);
        let agent: Agent = Agent::config_builder()
            .https_only(other.is_none())
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .user_agent(concat!("samestroke/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        let unreadable = |why: String| format!("{app} could not be read: {why}");
        let mut response = agent
            .get(format!("{app}/push.json"))
            .call()
            .map_err(|e| unreadable(e.to_string()))?;
        if !response.status().is_success() {
            return Err(unreadable(format!("status {}", response.status())));
        }
        let told: Value = response
            .body_mut()
            .read_json()
            .map_err(|e| unreadable(e.to_string()))?;
        let text = |key: &str| Some(told[key].as_str()?.to_string());
        let extensions = told["extensions"].as_array().map(|all| {
            all.iter()
                .filter_map(|e| Some(e.as_str()?.to_string()))
                .collect()
        });
        match (text("url"), text("key"), extensions) {
            (Some(url), Some(key), Some(extensions)) => Ok(Api {
                agent,
                url,
                key,
                extensions,
            }),
            _ => Err(unreadable(
                "this version of samestroke does not understand it, update it".into(),
            )),
        }
    }

    /// Pushes one file and returns the answer. The same again changes nothing.
    fn push(&self, body: &Value) -> Result<Value, Refusal> {
        let failed =
            |e: ureq::Error| Refusal::All(format!("the Samestroke app could not be reached: {e}"));
        let mut response = self
            .agent
            .post(&self.url)
            .config()
            // Nowhere else, as it holds the token.
            .max_redirects(0)
            .build()
            .header("apikey", &self.key)
            .send_json(body)
            .map_err(failed)?;
        let status = response.status();
        let answer: Value = response.body_mut().read_json().unwrap_or_default();
        if status.is_success() {
            return Ok(answer);
        }
        let why = match answer["message"].as_str() {
            Some(message) => message.to_string(),
            None => format!("the Samestroke app answered with status {status}"),
        };
        Err(if status == 400 {
            Refusal::File(why)
        } else {
            Refusal::All(why)
        })
    }
}

/// What a push did, for the log.
fn told(answer: &Value, tag: Option<&str>) -> String {
    let text = |key: &str| answer[key].as_str().unwrap_or_default();
    let mut said = match text("result") {
        "created" => format!("added as {}", text("path")),
        "changed" => format!("updated {}", text("path")),
        _ => format!("{} is up to date", text("path")),
    };
    if let Some(tag) = tag {
        said += &match answer["released"].as_bool() {
            Some(true) => format!(", released {tag}"),
            _ => format!(", {tag} was already released"),
        };
    }
    let deleted: Vec<&str> = answer["deleted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !deleted.is_empty() {
        said += &format!(", deleted {} to make room", deleted.join(", "));
    }
    if let Some(link) = answer["link"].as_str() {
        said += &format!("\n  {APP}/#/view/{link}");
    }
    said
}

#[cfg(test)]
mod tests {
    use super::name_in;

    #[test]
    fn names_a_repository_by_its_remote() {
        for (remote, name) in [
            ("git@github.com:acme/shop.git", Some("acme/shop")),
            ("https://github.com/acme/shop", Some("acme/shop")),
            (
                "https://user:secret@gitlab.com/acme/web/shop.git/",
                Some("acme/web/shop"),
            ),
            (
                "ssh://git@example.com:2222/acme/shop.git",
                Some("acme/shop"),
            ),
            ("/srv/git/shop.git", None),
            ("../shop:old", None),
            (r"C:\git\shop", None),
            ("file:///srv/git/shop.git", None),
        ] {
            assert_eq!(name_in(remote).as_deref(), name, "{remote}");
        }
    }
}
