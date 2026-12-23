# Changelog

A release uses its section here as its GitHub Release notes.

## 0.7.0

- `push`: sends the diagram files of a repository to your library in the Samestroke app, from CI or
  by hand, with an access token from the app's account menu. The copy in the app is read only and
  follows the file. It takes PlantUML files and database diagrams (`.dbml`), and `--tag` also releases
  them as a version. The README has the steps for GitHub Actions and GitLab CI.

## 0.6.1

- The tool has its own repository, and a new Homebrew address: `brew install samestroke/tap/samestroke`.
- `samestroke --version` prints the installed version.

## 0.6.0

- The tool is now `samestroke`; it was `umlaut` before.

## 0.1.0

- `import`: generates a class diagram from a project's Java sources.
