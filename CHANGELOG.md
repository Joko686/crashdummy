# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- An error that nobody caught in a Node.js program counts as a crash in every case, also if
  it comes from `fs` or another module of Node.js, or from a rejected promise. Until now
  `read-only` and `stdin-closed` took most of them for a message of the program. The rating
  of such programs can drop.

## [0.2.0] - 2027-01-01

### Added

- `--app` and `--ready` test programs that keep running, such as desktop apps and servers:
  crashdummy waits until they are ready and asks them to stop. They get a home directory of
  their own, and the system keeps them from writing anywhere else. Dialogs that block the
  window, such as a welcome, are closed first. `--use` does something with the running
  app. See `docs/apps.md`.
- Checks for apps: `app-restart` and `app-data` (killed while starting, in use and while
  stopping, it starts again and keeps its settings), `app-stop` (ends when asked to, and
  leaves no process behind), `app-twice` (a second instance does no harm), `app-spaces` and
  `app-unicode` (unusual user names).
- `--data` gives the app a copy of real settings. The original is checked to be unchanged.
- `--kill-at` takes moments such as `stop+5` for apps.
- `--bundle <DIR>` writes a folder for every warning and failure: output, affected files,
  the moment of the kill and a reproduce command that works without the original
  directory. Directories, user name and computer name are replaced. `--json` names the
  folders.
- `--progress json` reports every step on stderr as one line of JSON, for programs that
  start crashdummy, with the verdict as soon as a check ends. The test also stops when such
  a program ends. `docs/json.md` describes the progress, the report and how to cancel.

### Changed

- Temporary directories that an earlier test could not remove, because it was ended by
  force, are removed by the next one. On Linux, the tested command now ends as well when
  crashdummy is killed.

## [0.1.0] - 2026-12-31

First release.

### Added

- `crashdummy -- <command>` runs a command under bad conditions and rates it with up to
  five stars. Every warning or failure comes with a command that reproduces it.
- Runs happen in temporary copies of the current directory, which itself is not changed.
  Network, databases and the home directory are not isolated.
- Commands that name the original directory are refused, and the repository of a linked git
  worktree is not copied. `--allow-outside` turns this off.
- A baseline of normal runs first. A command that fails, hangs or is not deterministic
  is reported as not rated instead of being given stars.
- A failed critical check limits the rating to three stars. A check that cannot be
  decided on a machine is skipped, with the reason, and does not count.

#### Checks

- Interruption: `kill-torn` (no half-written files after being killed) and
  `kill-recover` (the next run still works).
- Repetition: `run-twice` and `double-start` (two instances at once).
- Paths: `path-spaces`, `path-unicode`, `path-long` and `read-only`.
- Environment: `locale`, `timezone`, `no-home` and `min-env`.
- Streams: `stdout-closed`, `stdin-closed`, `no-tty` and `no-color`.

#### Options and output

- `--list`, `--only` and `--skip` to see and choose checks.
- `--verify <command>` to say what a correct result is, `--ignore` for files that do not
  matter, `--exclude` for files that need not be copied.
- `--dir`, `--stdin`, `--expect-exit`, `--timeout`, `--kills`, `--kill-at`, `--keep`,
  `--max-copy-mb` and `--allow-outside`.
- A report in the terminal, as JSON (`--json`), as an HTML page, as an SVG image and as
  a badge.
- `--min-stars` for use in CI. Exit codes: 0 passed, 1 findings or too few stars,
  2 wrong usage, 3 not rated, 130 interrupted.
- Binaries for Windows, Linux (static) and macOS, each for x86-64 and ARM64.

[Unreleased]: https://github.com/Joko686/crashdummy/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/Joko686/crashdummy/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Joko686/crashdummy/releases/tag/v0.1.0
