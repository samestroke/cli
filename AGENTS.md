# Agent rules

This repository is public. The README covers building, testing and releasing; read it first.

- Never push to `main`; open a pull request from a branch. Keep a branch to one change.
- Commit messages: `Area: what changed`, one sentence, sentence case, no trailing period. Areas in
  use: `CLI`, `Java`, `CI`, `README`, `Release`.
- Never edit `.github/workflows/release.yml` by hand: change `dist-workspace.toml` and run
  `dist generate`.
- Nothing from Samestroke's private repositories goes in here: no code, names or links.
- Extend `fixtures/java-shop` for a new case, regenerate `tests/java-shop.puml` (see
  `tests/import.rs`) and read its diff.
- A pushed version tag publishes at once: push one only for a requested release, and never move or
  delete it. Update `CHANGELOG.md` only when preparing a release.
