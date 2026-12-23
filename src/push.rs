//! `samestroke push`: keeps the diagram files of a repository in the user's library in the Samestroke
//! app. A diagram there is known by its repository and file, so each push updates the same one.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

use crate::{USAGE, collect};

const APP: &str = "https://app.samestroke.com";

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut paths = Vec::new();
    let (mut tag, mut repository, mut name) = (None, None, None);
    while let Some(arg) = args.next() {
        if !arg.starts_with('-') {
            paths.push(PathBuf::from(arg));
            continue;
        }
        let (option, value) = match arg.split_once('=') {
            Some((option, value)) => (option, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        let given = match option {
            "--tag" => &mut tag,
            "--repository" => &mut repository,
            "--name" => &mut name,
            _ => return Err(format!("unknown option `{option}`\n\n{USAGE}")),
        };
        let value = value.or_else(|| args.next());
        let value = value.ok_or_else(|| format!("{option} needs a value"))?;
        // Blank counts as not given: `--tag "$CI_COMMIT_TAG"` works for a job without a tag too.
        *given = Some(value).filter(|v| !v.trim().is_empty());
    }
    if paths.is_empty() {
        return Err(format!("no path given\n\n{USAGE}"));
    }
    // Never an option: other programs can read those, and logs keep them.
    let token = variable("SAMESTROKE_TOKEN").ok_or_else(|| {
        format!("set SAMESTROKE_TOKEN to an access token: make one at {APP}, from the account menu")
    })?;

    let api = Api::of_app()?;
    let is_diagram = |e: &str| api.extensions.iter().any(|x| x.eq_ignore_ascii_case(e));
    // A repository inside of this one, such as a submodule, pushes its own files.
    let is_repository = |parent: &Path, name: &str| parent.join(name).join(".git").exists();
    let mut files = Vec::new();
    for path in &paths {
        // A file that is named is always sent: the app says what is wrong with it.
        if path.is_file() {
            files.push(path.clone());
            continue;
        }
        collect(path, &is_diagram, &is_repository, &mut files)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if files.is_empty() {
        return Err("no diagram files found".into());
    }
    let ci = Ci::here();
    let mut sources = Vec::new();
    for path in files {
        let source = Source::of(&path, &ci).map_err(|e| format!("{}: {e}", path.display()))?;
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
    // The clone itself comes first: the CI names its own repository, also for a file of another one.
    let ci = ci.filter(|ci| ci.top == *top);
    let repository = repository
        .or_else(|| name_in(&git(top, &["remote", "get-url", "origin"])?))
        .or_else(|| ci.as_ref()?.repository.clone())
        .ok_or("name the repository: --repository acme/shop")?;
    let commit = git(top, &["rev-parse", "HEAD"]).or_else(|| ci?.commit);

    let mut pushed = 0;
    for Source { path, file, .. } in &sources {
        let answer = std::fs::read_to_string(path)
            .map_err(|e| Refusal::File(e.to_string()))
            .and_then(|text| {
                api.push(&json!({
                    "token": token,
                    "repository": repository,
                    "file": file,
                    "name": name,
                    "tag": tag,
                    "commit": commit,
                    // As the app reads a file: a byte order mark is none of its text.
                    "text": text.strip_prefix('\u{feff}').unwrap_or(&text),
                }))
            });
        match answer {
            Ok(answer) => {
                println!("{file}: {}", told(&answer, tag.as_deref()));
                pushed += 1;
            }
            Err(Refusal::File(why)) => eprintln!("samestroke: {file}: {why}"),
            // The other files would fail the same way.
            Err(Refusal::All(why)) => {
                eprintln!("samestroke: {file}: {why}");
                break;
            }
        }
    }
    match sources.len() - pushed {
        0 => Ok(()),
        failed => Err(format!("{failed} of {} files not pushed", sources.len())),
    }
}

/// A variable of the environment, without the white space around it; none when it is blank.
fn variable(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// What GitHub Actions or GitLab CI says of the repository it runs for.
struct Ci {
    /// Where its files are.
    top: PathBuf,
    repository: Option<String>,
    commit: Option<String>,
}

impl Ci {
    fn here() -> Option<Ci> {
        [
            ["GITHUB_WORKSPACE", "GITHUB_REPOSITORY", "GITHUB_SHA"],
            ["CI_PROJECT_DIR", "CI_PROJECT_PATH", "CI_COMMIT_SHA"],
        ]
        .into_iter()
        .find_map(|[top, repository, commit]| {
            Some(Ci {
                top: Path::new(&variable(top)?).canonicalize().ok()?,
                repository: variable(repository),
                commit: variable(commit),
            })
        })
    }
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
    fn of(path: &Path, ci: &Option<Ci>) -> Result<Source, String> {
        // Of the directory only: a linked file is known by where the link is.
        let dir = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        let dir = dir.canonicalize().map_err(|e| e.to_string())?;
        let name = as_kept(&dir, path.file_name().ok_or("not a file")?);
        // Not asked of git, which refuses in a container where the files belong to another user.
        let top = match (dir.ancestors().find(|d| d.join(".git").exists()), ci) {
            (Some(top), _) => top.to_path_buf(),
            // Checked out without git.
            (None, Some(ci)) if dir.starts_with(&ci.top) => ci.top.clone(),
            _ => Path::new(".").canonicalize().map_err(|e| e.to_string())?,
        };
        let path = dir.join(name);
        let inside = path.strip_prefix(&top).map_err(|_| "not in a repository")?;
        let parts: Option<Vec<&str>> = inside.iter().map(|part| part.to_str()).collect();
        let file = parts.ok_or("its name is not Unicode")?.join("/");
        Ok(Source { path, top, file })
    }
}

/// `name` in the letter case that `dir` keeps it in, which macOS and Windows find in any.
fn as_kept(dir: &Path, name: &OsStr) -> OsString {
    let lower = name.to_string_lossy().to_lowercase();
    let mut kept = None;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let entry = entry.file_name();
        if entry == name {
            return entry;
        }
        if entry.to_string_lossy().to_lowercase() == lower {
            kept = Some(entry);
        }
    }
    kept.unwrap_or_else(|| name.to_os_string())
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

/// `acme/shop` in `git@github.com:acme/shop.git` and `https://user:secret@host/acme/shop`: the same
/// name for both, also where a host has two addresses for one repository. None in the path of a
/// local remote.
fn name_in(remote: &str) -> Option<String> {
    let (host, path) = match remote.split_once("://") {
        Some(("file", _)) => return None,
        Some((_, address)) => address.split_once('/')?,
        // `host:path`; a drive of Windows has one letter.
        None => remote
            .split_once(':')
            .filter(|(host, _)| host.len() > 1 && !host.contains('/'))?,
    };
    let host = host.rsplit('@').next()?.to_lowercase();
    let mut parts: Vec<&str> = path
        .trim_matches('/')
        .trim_end_matches(".git")
        .split('/')
        .collect();
    // Azure DevOps: acme/Shop/_git/shop, and v3/acme/Shop/shop over SSH.
    parts.retain(|part| *part != "_git");
    match host.strip_suffix(".visualstudio.com") {
        Some("vs-ssh") => drop(parts.remove(0)),
        Some(account) => parts.insert(0, account),
        None if host == "ssh.dev.azure.com" => drop(parts.remove(0)),
        // Bitbucket Data Center, over https only.
        None if parts.len() > 2 && parts[0] == "scm" => drop(parts.remove(0)),
        None => {}
    }
    let name = parts.join("/");
    (!name.is_empty()).then_some(name)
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
        let agent = agent_for(app);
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
        let outdated = || {
            Refusal::All(
                "the Samestroke app does not work with this version of samestroke, update it"
                    .into(),
            )
        };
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
        let answer = response.body_mut().read_json::<Value>();
        if status.is_success() {
            let answer = answer.map_err(failed)?;
            let known = matches!(
                answer["result"].as_str(),
                Some("created" | "changed" | "unchanged")
            );
            return if known { Ok(answer) } else { Err(outdated()) };
        }
        let message = answer
            .ok()
            .and_then(|a| Some(a["message"].as_str()?.to_string()));
        Err(match (status.as_u16(), message) {
            // What is wrong with the file, and with the token.
            (400, Some(message)) => Refusal::File(message),
            (401, Some(message)) => Refusal::All(message),
            (404, _) => outdated(),
            _ => Refusal::All(format!("the Samestroke app answered with status {status}")),
        })
    }
}

/// What asks `app` and the address that it gives. Never without encryption when `app` has it.
fn agent_for(app: &str) -> Agent {
    // The certificates of the system: a company that reads its own traffic adds its own there.
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .https_only(!app.starts_with("http://"))
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent(concat!("samestroke/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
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
    use super::{agent_for, name_in};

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
            (
                "https://acme@dev.azure.com/acme/Web%20Shop/_git/shop",
                Some("acme/Web%20Shop/shop"),
            ),
            (
                "git@ssh.dev.azure.com:v3/acme/Web%20Shop/shop",
                Some("acme/Web%20Shop/shop"),
            ),
            (
                "https://acme.visualstudio.com/Web/_git/shop",
                Some("acme/Web/shop"),
            ),
            (
                "acme@vs-ssh.visualstudio.com:v3/acme/Web/shop",
                Some("acme/Web/shop"),
            ),
            ("https://git.example.com/scm/web/shop.git", Some("web/shop")),
            (
                "ssh://git@git.example.com:7999/web/shop.git",
                Some("web/shop"),
            ),
            ("https://github.com/scm/shop", Some("scm/shop")),
            ("https://github.com/", None),
            ("https://ssh.dev.azure.com/", None),
            ("/srv/git/shop.git", None),
            ("../shop:old", None),
            (r"C:\git\shop", None),
            ("file:///srv/git/shop.git", None),
        ] {
            assert_eq!(name_in(remote).as_deref(), name, "{remote}");
        }
    }

    #[test]
    fn goes_nowhere_without_encryption_when_the_app_has_it() {
        for (app, refused) in [
            ("https://app.example.com", true),
            ("http://localhost:1", false),
        ] {
            // Nothing listens there.
            let asked = agent_for(app).get("http://127.0.0.1:1/push").call();
            let error = asked.unwrap_err();
            assert_eq!(
                matches!(error, ureq::Error::RequireHttpsOnly(_)),
                refused,
                "{error}"
            );
        }
    }
}
