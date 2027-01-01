//! Runs `samestroke push` on small repositories, against a server that stands in for the app.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

const TOKEN: &str = "samestroke_secret";

/// Starts the app, which answers a push with what `answer` makes of it: a status, or 0 to hang up, and
/// JSON, or a text that is none. Returns its address and what is pushed to it.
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
                _ => (404, json!({ "message": "Not here" })),
            };
            if status == 0 {
                continue;
            }
            let answer = match answer {
                Value::String(text) => text,
                json => json.to_string(),
            };
            write!(stream, "HTTP/1.1 {status} \r\nLocation: /push\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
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
        "GITHUB_WORKSPACE",
        "GITHUB_REPOSITORY",
        "GITHUB_SHA",
        "CI_PROJECT_DIR",
        "CI_PROJECT_PATH",
        "CI_COMMIT_SHA",
        "SAMESTROKE_TOKEN",
        "ALL_PROXY",
        "all_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ] {
        command.env_remove(name); // of the CI or computer that runs this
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
fn takes_the_repository_and_commit_from_the_clone_before_the_ci() {
    let (app, pushed) = app(|_| (200, json!({ "path": "p", "result": "created" })));
    let top = repository("names", &[("docs/a.puml", "a")]);
    let head = git(&top, &["rev-parse", "HEAD"]);
    let sent = |top: &Path, args: &[&str], top_name: &str, name: &str, commit_name: &str| {
        let env = [
            ("SAMESTROKE_TOKEN", " samestroke_secret\n"),
            (top_name, top.to_str().unwrap()),
            (name, "acme/group/web"),
            (commit_name, "abc1234"),
        ];
        let out = push(&top.join("docs"), &app, &[&["a.puml"], args].concat(), &env);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let sent = pushed.try_recv().unwrap();
        assert_eq!(sent["token"], TOKEN);
        ["repository", "commit", "file", "name", "tag"].map(|key| sent[key].clone())
    };
    let github = ["GITHUB_WORKSPACE", "GITHUB_REPOSITORY", "GITHUB_SHA"];
    let gitlab = ["CI_PROJECT_DIR", "CI_PROJECT_PATH", "CI_COMMIT_SHA"];
    let file = "docs/a.puml";
    for [dir, name, commit] in [github, gitlab] {
        assert_eq!(
            json!(sent(&top, &["--tag", ""], dir, name, commit)),
            json!(["acme/shop", head, file, null, null])
        );
    }
    let given = ["--repository=acme/other", "--name", "Order", "--tag=a=b"];
    assert_eq!(
        json!(sent(&top, &given, github[0], github[1], github[2])),
        json!(["acme/other", head, file, "Order", "a=b"])
    );
    git(&top, &["remote", "remove", "origin"]);
    assert_eq!(
        json!(sent(&top, &[], github[0], github[1], github[2])),
        json!(["acme/group/web", head, file, null, null])
    );
    // Checked out as an archive, in a container without git; not inside of this repository.
    let bare = std::env::temp_dir().join("samestroke-push-test");
    std::fs::create_dir_all(bare.join("docs")).unwrap();
    std::fs::write(bare.join(file), "a").unwrap();
    for [dir, name, commit] in [github, gitlab] {
        assert_eq!(
            json!(sent(&bare, &[], dir, name, commit)),
            json!(["acme/group/web", "abc1234", file, null, null])
        );
    }
    std::fs::remove_dir_all(&bare).unwrap();
}

#[test]
fn keeps_the_files_of_another_repository_apart() {
    let (app, pushed) = app(|_| (200, json!({ "path": "p", "result": "created" })));
    let top = repository("outer", &[("docs/a.puml", "a")]);
    let inner = repository("outer/docs/inner", &[("a.puml", "inner")]);
    // A second checkout of the outer one, where `.git` is a file, as in a submodule.
    let linked = top.join("docs/linked");
    git(&top, &["worktree", "add", "-q", linked.to_str().unwrap()]);
    let env = [
        ("SAMESTROKE_TOKEN", TOKEN),
        ("GITHUB_WORKSPACE", top.to_str().unwrap()),
        ("GITHUB_REPOSITORY", "acme/web"),
    ];
    let out = push(&top, &app, &["docs"], &env);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let sent: Vec<_> = pushed.try_iter().map(|p| p["file"].clone()).collect();
    assert_eq!(sent, ["docs/a.puml"]);

    let out = push(&top, &app, &["docs", "docs/inner"], &env);
    assert!(text(&out.stderr).contains("the files are in more than one repository"));

    let sent = |dir: &str, more: &[(&str, &str)]| {
        let out = push(&top, &app, &[dir], &[&env, more].concat());
        assert!(out.status.success(), "{}", text(&out.stderr));
        let sent = pushed.try_recv().unwrap();
        [sent["repository"].clone(), sent["file"].clone()]
    };
    assert_eq!(sent("docs/linked", &[]), ["acme/shop", "docs/a.puml"]);
    git(
        &inner,
        &["remote", "set-url", "origin", "git@github.com:acme/lib.git"],
    );
    let of_outer = top.join(".git");
    for more in [
        // In a hook of the outer one.
        ("GIT_DIR", of_outer.to_str().unwrap()),
        // In a container where the files belong to another user: git's own switch to test that.
        ("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1"),
    ] {
        assert_eq!(sent("docs/inner", &[more]), ["acme/lib", "a.puml"]);
    }

    // The name that the CI gives is not of this one.
    git(&inner, &["remote", "remove", "origin"]);
    let out = push(&top, &app, &["docs/inner"], &env);
    assert!(text(&out.stderr).contains("name the repository"));
    assert_eq!(pushed.try_iter().count(), 0);
}

#[test]
fn knows_a_file_by_the_name_that_the_repository_has_for_it() {
    let (app, pushed) = app(|_| (200, json!({ "path": "p", "result": "created" })));
    let top = repository("kept", &[("docs/Order.puml", "a"), ("notes.txt", "b")]);
    let mut names = vec![
        ("docs/Order.puml", "docs/Order.puml"),
        ("notes.txt", "notes.txt"),
    ];
    // As most disks of macOS and Windows find it.
    if top.join("DOCS/order.PUML").exists() {
        names.push(("DOCS/order.PUML", "docs/Order.puml"));
    }
    std::fs::write(top.join("re\u{301}sume\u{301}.puml"), "c").unwrap();
    names.push(("re\u{301}sume\u{301}.puml", "r\u{e9}sum\u{e9}.puml"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("docs/Order.puml", top.join("link.puml")).unwrap();
        names.push(("link.puml", "link.puml"));
    }
    for (given, file) in names {
        let out = push(&top, &app, &[given], &[("SAMESTROKE_TOKEN", TOKEN)]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(pushed.try_recv().unwrap()["file"], file);
    }
}

#[test]
fn goes_on_after_a_refused_file_and_stops_when_the_others_would_fail_too() {
    let (app, pushed) = app(|body| match body["text"].as_str().unwrap() {
        "full" => (400, json!({ "message": "Your library is full." })),
        "wrong token" => (401, json!({ "message": "The access token is wrong." })),
        "moved" => (307, json!({})),
        "gone" => (404, json!({ "message": "No function matches" })),
        "broken" => (500, json!({ "message": "Out of shared memory" })),
        "a page" => (200, json!("<!doctype html>")),
        "newer" => (200, json!({ "path": "shop/b.puml", "result": "queued" })),
        "nowhere" => (200, json!({ "result": "created" })),
        "lost" => (0, Value::Null),
        _ => (200, json!({ "path": "shop/c.puml", "result": "created" })),
    });
    let top = repository(
        "refused",
        &[("a.puml", ""), ("b.puml", ""), ("c.puml", "c")],
    );
    let run = |a: &[u8], b: &str| {
        std::fs::write(top.join("a.puml"), a).unwrap();
        std::fs::write(top.join("b.puml"), b).unwrap();
        let out = push(&top, &app, &["."], &[("SAMESTROKE_TOKEN", TOKEN)]);
        assert!(!out.status.success());
        let said = [text(&out.stdout), text(&out.stderr)];
        (said, pushed.try_iter().count())
    };
    let not_unicode = b"\xe9";
    assert_eq!(
        run(not_unicode, "full"),
        (
            [
                "c.puml: added as shop/c.puml\n".into(),
                "\
samestroke: a.puml: stream did not contain valid UTF-8
samestroke: b.puml: Your library is full.
samestroke: 2 of 3 files not pushed
"
                .into()
            ],
            2
        )
    );
    let outdated = "the Samestroke app does not work with this version of samestroke, update it";
    for (answer, why) in [
        ("wrong token", "The access token is wrong."),
        ("moved", "the Samestroke app answered with status 307"),
        ("gone", outdated),
        ("broken", "the Samestroke app answered with status 500"),
        ("a page", "the Samestroke app could not be reached: "),
        ("newer", outdated),
        ("nowhere", outdated),
        ("lost", "the Samestroke app could not be reached: "),
    ] {
        let ([done, failed], count) = run(b"a", answer);
        assert_eq!(
            (done.as_str(), count),
            ("a.puml: added as shop/c.puml\n", 2),
            "{answer}"
        );
        let lines: Vec<_> = failed.lines().collect();
        assert_eq!(lines.len(), 2, "{failed}");
        assert!(
            lines[0].starts_with(&format!("samestroke: b.puml: {why}")),
            "{failed}"
        );
        assert_eq!(lines[1], "samestroke: 2 of 3 files not pushed");
    }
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
            "set SAMESTROKE_TOKEN to an access token: make one at https://app.samestroke.com, in the settings, under Access tokens",
        ),
        (&[], token, "no path given"),
        (&["a.puml", "--tag"], token, "--tag needs a value"),
        (
            &["a.puml", "--token=samestroke_secret"],
            token,
            "unknown option `--token`",
        ),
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
    // An app that says nothing of where to push.
    let out = push(&top, &format!("{app}/old"), &["a.puml"], token);
    assert!(text(&out.stderr).contains("/old could not be read: status 404"));
    assert_eq!(pushed.try_iter().count(), 0);
}
