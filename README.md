# samestroke

Works with diagrams next to your code:

- `samestroke import` generates a class diagram from source code. Point it at a Java project and it
  writes one `.puml` file with every type, its members, and how the types relate.
- `samestroke push` sends the diagram files of a repository to your library in the
  [Samestroke app](https://app.samestroke.com), so that what your team sees there follows the code.

```sh
samestroke import path/to/project -o docs/project.puml
samestroke push docs
```

A class or sequence diagram is plain PlantUML, and a database diagram is [DBML](https://dbml.dbdiagram.io)
in a `.dbml` file. Open them in the Samestroke app to arrange and edit them, or in anything else that
reads those formats.

## Install

```sh
brew install samestroke/tap/samestroke
```

Without Homebrew, on macOS and Linux:

```sh
curl -LsSf https://github.com/samestroke/cli/releases/latest/download/samestroke-cli-installer.sh | sh
```

On Windows:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/samestroke/cli/releases/latest/download/samestroke-cli-installer.ps1 | iex"
```

Or take an archive from the [latest release](https://github.com/samestroke/cli/releases/latest).

## What `import` draws

- Every class, interface, enum, record and annotation, grouped by package, with its fields and
  methods. Nested types are named `Outer$Inner`.
- `extends`, `implements`, and an association for each field whose type is another scanned type,
  also inside a collection (`List<Line>`).
- Nothing from outside the sources: types of the JDK and of libraries appear in member signatures
  only.

Several paths can be given at once. Build output directories are skipped, and so are test sources
unless you pass `--tests`. Without `-o` the diagram goes to standard output. Your code is only read;
nothing leaves your machine.

Java is the only language so far.

## Push diagrams from your repository

The file in your repository stays the original. Its copy in the app is read only, to look at,
compare and share; change the file and push again to update it.

1. In the [Samestroke app](https://app.samestroke.com), sign in, choose **Settings** from
   the account menu and open **Access tokens**. Make a token and copy it. If you let it expire,
   replace it in your secrets before that day.
2. In your repository on GitHub, open **Settings → Secrets and variables → Actions** and add it as a
   secret named `SAMESTROKE_TOKEN`.
3. Add `.github/workflows/diagrams.yml`, with the directory of your diagrams instead of `docs` and
   your default branch instead of `main`:

```yaml
name: Diagrams
on:
  push:
    branches: [main]
    paths: ["docs/**", ".github/workflows/diagrams.yml"]
  workflow_dispatch: # by hand, from the Actions tab
permissions:
  contents: read
concurrency: diagrams # one push at a time, so an older one never ends last
jobs:
  push:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - run: curl -LsSf https://github.com/samestroke/cli/releases/latest/download/samestroke-cli-installer.sh | sh
      - run: samestroke push docs
        env:
          SAMESTROKE_TOKEN: ${{ secrets.SAMESTROKE_TOKEN }}
```

To draw the code itself each time, run `samestroke import src/main/java -o docs/classes.puml` before
the push, and take `paths` out.

GitLab CI works the same way, with `SAMESTROKE_TOKEN` as a masked variable:

```yaml
diagrams:
  image: debian:stable-slim
  rules:
    - if: $CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH
  resource_group: diagrams
  script:
    - apt-get update -qq && apt-get install -qqy curl ca-certificates xz-utils
    - curl -LsSf https://github.com/samestroke/cli/releases/latest/download/samestroke-cli-installer.sh | sh
    - ~/.cargo/bin/samestroke push docs
```

Good to know:

- Name files or directories. In a directory every PlantUML and `.dbml` file is pushed, except in
  hidden directories, `node_modules` and submodules. Symbolic links are left out too, unless you name them.
- The first push adds the diagram, in a folder named after the repository. It counts as one of the
  diagrams of your plan. Rename or move it there as you like: later pushes still find it, by the
  repository and the path of the file. A file that you move or rename in the repository becomes
  another diagram.
- A file that you delete from the repository stays in your library until you delete it there.
- The repository is named after the address of its remote `origin`. Give the name yourself where that
  differs from one clone to another, as in a fork, or between https and SSH on Azure DevOps and
  Bitbucket Data Center: `--repository acme/shop`.
- `--tag v1.2` also releases the diagrams as that version; an empty tag does not.
  When your plan keeps a limited number of versions, the oldest is deleted to make room, and the push
  says so.
- When a file cannot be pushed, the others still are, and the command fails at the end. It stops at
  once when no file could be, such as with a wrong token.
- Only the diagram files are sent, with their path, the name of the repository and the commit.

## Develop

```sh
cargo run -- import fixtures/java-shop
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

`src/java.rs` reads the sources with [tree-sitter](https://tree-sitter.github.io), and
`src/diagram.rs` writes the diagram; it knows nothing about Java. CI also has PlantUML itself check
the expected diagram. `src/push.rs` sends diagrams to the app, whose `push.json` says where to; set
`SAMESTROKE_APP` to use another copy of the app.

## Release

1. Set the version in `Cargo.toml`, run `cargo check` to update the lock file, and add a
   `## <version>` section to `CHANGELOG.md`. It becomes the release notes.
2. Merge that, then tag the merge commit and push the tag: `git tag -m v0.7.0 v0.7.0 && git push origin v0.7.0`.
   `release.yml`, which [dist](https://github.com/axodotdev/cargo-dist) generates from
   `dist-workspace.toml`, builds and publishes everything.
3. Update Homebrew: `gh workflow run update.yml -R samestroke/homebrew-tap`. The tap also looks for a
   new release by itself every night.

## License

MIT, see [LICENSE](LICENSE).
