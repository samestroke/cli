# samestroke

Generates PlantUML class diagrams from source code. Point it at a Java project and it writes one
`.puml` file with every type, its members, and how the types relate.

```sh
samestroke import path/to/project -o project.puml
```

Open the result in the [Samestroke app](https://app.samestroke.com) to arrange and edit it, or in
anything else that reads PlantUML.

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

## What it draws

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

## Develop

```sh
cargo run -- import fixtures/java-shop
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

`src/java.rs` reads the sources with [tree-sitter](https://tree-sitter.github.io), and
`src/diagram.rs` writes the diagram; it knows nothing about Java. CI also has PlantUML itself check
the expected diagram.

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
