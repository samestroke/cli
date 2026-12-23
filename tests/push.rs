//! Runs `samestroke push` on small repositories, against a server that stands in for the app.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

const TOKEN: &str = "samestroke_secret";

/// Starts the app, which answers a push with what `answer` makes of it. Returns its address and what
/// is pushed to it.
fn app(answer: fn(&Value) -> (u16, Value)) -> (String, Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (send, pushed) = channel();
    let url = address.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                head.push(line.trim().to_lowercase());
            }
            let length = head
                .iter()
                .find_map(|line| line.strip_prefix("content-length: "));
            let mut body = vec![0; length.map_or(0, |n| n.parse().unwrap())];
            reader.read_exact(&mut body).unwrap();
            let (status, answer) = match head[0].as_str() {
                "get /push.json http/1.1" => (
                    200,
                    json!({ "url": format!("{url}/push"), "key": "the-key", "extensions": ["puml", "wsd"] }),
                ),
                "post /push http/1.1" => {
                    assert!(head.contains(&"apikey: the-key".into()), "{head:?}");
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    let answer = answer(&body);
                    send.send(body).unwrap();
                    answer
                }
                other => panic!("{other}"),
            };
            let answer = answer.to_string();
            write!(stream, "HTTP/1.1 {status} \r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
        }
    });
    (address, pushed)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Sam",
            "-c",
            "user.email=sam@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A repository of `files` (path and text) with one commit.
fn repository(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let top = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&top);
    for (path, text) in files {
        let path = top.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    git(&top, &["init", "-q"]);
    git(
        &top,
        &["remote", "add", "origin", "git@github.com:acme/shop.git"],
    );
    git(&top, &["add", "."]);
    git(&top, &["commit", "-qm", "Diagrams"]);
    top
}

fn push(dir: &Path, app: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_samestroke"));
    for name in [
        "GITHUB_REPOSITORY",
        "GITHUB_SHA",
        "CI_PROJECT_PATH",
        "CI_COMMIT_SHA",
        "SAMESTROKE_TOKEN",
    ] {
        command.env_remove(name); // of the CI that runs this
    }
    command
        .arg("push")
        .args(args)
        .current_dir(dir)
        .env("SAMESTROKE_APP", app)
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(!text.contains(TOKEN), "{text}");
    text
}

#[test]
fn sends_the_diagram_files_of_a_repository_and_says_what_became_of_each() {
    let (app, pushed) = app(|body| {
        (
            200,
            match body["file"].as_str().unwrap() {
                "docs/api/calls.wsd" => {
                    json!({ "path": "shop/calls.wsd", "result": "unchanged", "released": false })
                }
                "docs/order.puml" => {
                    json!({ "path": "shop/order.puml", "result": "created", "released": true })
                }
                _ => {
                    json!({ "path": "Shop/Users.puml", "result": "changed", "released": true, "deleted": ["v1", "by hand"], "link": "0-1" })
                }
            },
        )
    });
    let top = repository(
        "sends",
        &[
            (
                "docs/order.puml",
                "\u{feff}@startuml\nclass Ordér\n@enduml\n",
            ),
            ("docs/api/calls.wsd", "calls"),
            ("docs/users.PUML", "users"),
            ("docs/notes.txt", "notes"),
            ("docs/.cache/old.puml", "old"),
            ("docs/node_modules/lib.puml", "lib"),
        ],
    );
    // From inside the repository, with one file named twice.
    let out = push(
        &top.join("docs"),
        &app,
        &["order.puml", "../docs", "--tag", "v2"],
        &[("SAMESTROKE_TOKEN", TOKEN)],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        "\
docs/api/calls.wsd: shop/calls.wsd is up to date, v2 was already released
docs/order.puml: added as shop/order.puml, released v2
docs/users.PUML: updated Shop/Users.puml, released v2, deleted v1, by hand to make room
  https://app.samestroke.com/#/view/0-1
"
    );
    let commit = git(&top, &["rev-parse", "HEAD"]);
    let sent = |file: &str, text: &str| json!({ "token": TOKEN, "repository": "acme/shop", "file": file, "text": text, "name": null, "tag": "v2", "commit": commit });
    assert_eq!(
        pushed.try_iter().collect::<Vec<_>>(),
        [
            sent("docs/api/calls.wsd", "calls"),
            sent("docs/order.puml", "@startuml\nclass Ordér\n@enduml\n"),
            sent("docs/users.PUML", "users"),
        ]
    );
}

#[test]
fn takes_the_repository_and_commit_from_the_ci_or_an_option() {
    let (app, pushed) = app(|_| (200, json!({ "path": "p", "result": "created" })));
    let top = repository("names", &[("a.puml", "a")]);
    let token = ("SAMESTROKE_TOKEN", TOKEN);
    for (args, env, repository, commit) in [
        (
            &[][..],
            &[
                token,
                ("GITHUB_REPOSITORY", "acme/web"),
                ("GITHUB_SHA", "abc1234"),
            ][..],
            "acme/web",
            "abc1234",
        ),
        (
            &[],
            &[
                token,
                ("CI_PROJECT_PATH", "acme/group/web"),
                ("CI_COMMIT_SHA", "abc1235"),
            ],
            "acme/group/web",
            "abc1235",
        ),
        (
            &["--repository", "acme/other", "--name", "Order"],
            &[
                token,
                ("GITHUB_REPOSITORY", "acme/web"),
                ("GITHUB_SHA", "abc1236"),
            ],
            "acme/other",
            "abc1236",
        ),
    ] {
        let out = push(&top, &app, &[&["a.puml"], args].concat(), env);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let sent = pushed.try_recv().unwrap();
        assert_eq!(
            (&sent["repository"], &sent["commit"]),
            (&json!(repository), &json!(commit))
        );
        assert_eq!(
            sent["name"],
            if args.is_empty() {
                Value::Null
            } else {
                json!("Order")
            }
        );
    }
}

#[test]
fn goes_on_after_a_refused_file_and_stops_at_a_refused_token() {
    let (app, pushed) = app(
        |body| match (body["token"] == TOKEN, body["text"].as_str()) {
            (false, _) => (401, json!({ "message": "The access token is wrong." })),
            (_, Some("full")) => (400, json!({ "message": "Your library is full." })),
            _ => (200, json!({ "path": "shop/b.puml", "result": "created" })),
        },
    );
    let top = repository(
        "refused",
        &[("a.puml", "full"), ("b.puml", "b"), ("c.puml", "full")],
    );
    let out = push(&top, &app, &["."], &[("SAMESTROKE_TOKEN", TOKEN)]);
    assert!(!out.status.success());
    assert_eq!(text(&out.stdout), "b.puml: added as shop/b.puml\n");
    assert_eq!(
        text(&out.stderr),
        "\
samestroke: a.puml: Your library is full.
samestroke: c.puml: Your library is full.
samestroke: 2 of 3 files not pushed
"
    );
    assert_eq!(pushed.try_iter().count(), 3);

    let out = push(
        &top,
        &app,
        &["."],
        &[("SAMESTROKE_TOKEN", "samestroke_wrong")],
    );
    assert!(!out.status.success());
    assert_eq!(
        text(&out.stderr),
        "samestroke: The access token is wrong.\n"
    );
    assert_eq!(pushed.try_iter().count(), 1);
}

#[test]
fn says_what_is_missing_before_it_sends_anything() {
    let (app, pushed) = app(|_| panic!());
    let top = repository(
        "missing",
        &[("a.puml", "a"), ("b.puml", "b"), ("empty/notes.txt", "")],
    );
    let token = &[("SAMESTROKE_TOKEN", TOKEN)][..];
    for (args, env, message) in [
        (
            &["a.puml"][..],
            &[("SAMESTROKE_TOKEN", " ")][..],
            "set SAMESTROKE_TOKEN to an access token",
        ),
        (&[], token, "no path given"),
        (&["a.puml", "--tag"], token, "--tag needs a value"),
        (&["none.puml"], token, "none.puml: "),
        (&["empty"], token, "no diagram files found"),
        (
            &["a.puml", "b.puml", "--name", "Both"],
            token,
            "--name takes one file",
        ),
    ] {
        let out = push(&top, &app, args, env);
        assert!(!out.status.success());
        assert!(
            text(&out.stderr).contains(message),
            "{message}: {}",
            text(&out.stderr)
        );
    }
    git(&top, &["remote", "remove", "origin"]);
    let out = push(&top, &app, &["a.puml"], token);
    assert!(text(&out.stderr).contains("name the repository: --repository acme/shop"));
    assert_eq!(pushed.try_iter().count(), 0);
}
