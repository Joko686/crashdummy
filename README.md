# crashdummy

[![CI](https://github.com/Joko686/crashdummy/actions/workflows/ci.yml/badge.svg)](https://github.com/Joko686/crashdummy/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Joko686/crashdummy)](https://github.com/Joko686/crashdummy/releases/latest)

**A crash test for any command-line program.** Put `crashdummy --` in front of a command.
It gets killed halfway, started twice at once, moved to awkward paths and robbed of its
environment. You get up to five stars, and a reason with a reproduce command for every
failure. No configuration, no test code.

![crashdummy rates a small Python script with 3 of 5 stars, because it leaves a torn file when killed](docs/report.svg)

The script above is [a few ordinary lines of Python](docs/example/convert.py). It opens
`readings.json` and writes into it, so anyone who stops it at the wrong moment keeps half
a file. [Writing to a second file and renaming it](docs/example/convert_safe.py), and
reporting errors instead of crashing, brings it to five stars.

> [!WARNING]
> **Your command really runs, often about 100 times, and gets killed on purpose.** It runs in
> temporary copies of the current directory, but everything else is real: network,
> databases, your home directory. Do not use it on deploy scripts or on anything else with
> effects outside its directory.

## Install

Download a binary for Windows, Linux or macOS from the
[latest release](https://github.com/Joko686/crashdummy/releases/latest) ([which file, and
how to check it](docs/install.md)), or build it with Rust 1.88 or newer:

```
cargo install --git https://github.com/Joko686/crashdummy crashdummy
```

The macOS and Windows binaries are not signed, so the system may ask before the first start.

## Use

```
crashdummy -- python convert.py
crashdummy --exclude node_modules -- npm run build
crashdummy --only kill-torn,kill-recover -- python convert.py
crashdummy --verify "python check.py" -- python convert.py
```

crashdummy first runs the command normally, three times, to learn what a correct result is:
exit code, files and printed output. Every check then compares with that. If the files differ
between normal runs, for example because of a time stamp, crashdummy says which file it is
and gives no rating. `--ignore <file>` leaves the file out, `--verify <command>` lets a
command of yours decide what is correct. Output that always differs is not compared.

Something fails? Every finding ends with a line like this, which runs just that part again:

```
$ crashdummy --only kill-torn --kill-at 48,49,50,52,57 -- git init
```

### Apps and servers

Programs that keep running are started, used and asked to stop again:

```
crashdummy --app -- "C:\Program Files\7-Zip\7zFM.exe"
crashdummy --ready port:8000 -- python -m http.server 8000
```

They are killed while they start, are used and stop, and have to come back with all their
data. They get a home directory of their own, and the system refuses every write outside of
it, so your real settings stay as they are. [How that works, and its limits](docs/apps.md).

## Checks

| Check | Weight | What happens | What should happen |
| --- | --- | --- | --- |
| `kill-torn` | critical | killed at many moments, among them right after a file changed | every file is old, complete or absent, never cut off |
| `kill-recover` | critical | killed, then run again in the same directory | the second run ends normally |
| `run-twice` | major | run again after a normal run | succeeds and changes nothing |
| `double-start` | major | two instances at the same time | both succeed, or one refuses with a message |
| `path-spaces` | major | directory with spaces and parentheses | same result |
| `path-unicode` | major | directory with umlauts and Chinese text | same result |
| `path-long` | minor | long but legal path | same result |
| `read-only` | major | no permission to write to the directory | works, or says why it cannot |
| `locale` | minor | C, German and Turkish locale variables | does not fail |
| `timezone` | minor | `TZ` far ahead of and behind UTC | does not fail |
| `no-home` | major | no `HOME`, `USERPROFILE` and `XDG_*` | works, or at least says what it lacks (half the points) |
| `min-env` | minor | only `PATH`, temp and system variables | works, or at least says what it lacks (half the points) |
| `stdout-closed` | major | the reader of stdout leaves, as with `head` | ends without a crash or hang |
| `stdin-closed` | minor | no standard input | works, or says why it cannot |
| `no-tty` | minor | output goes to a pipe | no colour or cursor codes in it |
| `no-color` | minor | `NO_COLOR` is set | the colour is gone |

With `--app` or `--ready`, these run instead:

| Check | Weight | What happens | What should happen |
| --- | --- | --- | --- |
| `app-restart` | critical | killed while it starts, is used and stops, then started again | it starts again without help |
| `app-data` | critical | the same kills, then a start and a normal end | settings and files are complete and readable |
| `app-stop` | major | its window is closed, or it gets Ctrl-C or `SIGTERM` | it ends in time, with everything it started |
| `app-twice` | major | started again while it is running | the first one goes on, no data is lost, the second one does not crash |
| `app-spaces` | major | user name and directory with spaces and parentheses | starts twice as usual |
| `app-unicode` | major | user name and directory with umlauts and Chinese text | starts twice as usual |

<details>
<summary><code>crashdummy --list</code> prints the same in the terminal</summary>

<!-- redtape -->
```console
$ crashdummy --list
Interruption
  kill-torn      critical  Kills the command at many moments; every file should
                           be old, complete or absent, never cut off.
  kill-recover   critical  Kills the command and runs it again in the same
                           directory; the second run should end normally.

Repetition
  run-twice      major     Runs the command again in the same directory; it
                           should succeed and change nothing.
  double-start   major     Starts two instances at once; both should succeed, or
                           one should refuse with a message.

Paths
  path-spaces    major     Runs the command below directories with spaces and
                           parentheses; the result should be the same.
  path-unicode   major     Runs the command below a directory with umlauts and
                           Chinese text; the result should be the same.
  path-long      minor     Runs the command in a long but legal path; the result
                           should be the same.
  read-only      major     Forbids writing to the directory; the command should
                           still work or say why it cannot.

Environment
  locale         minor     Runs the command with C, German and Turkish locale
                           variables; it should not fail.
  timezone       minor     Runs the command with TZ far ahead of and behind UTC;
                           it should not fail.
  no-home        major     Removes HOME, USERPROFILE and XDG_*; the command
                           should work, or at least say what it lacks.
  min-env        minor     Keeps only PATH, temp and system variables; the
                           command should work, or at least say what it lacks.

Streams
  stdout-closed  major     Closes the reading end of stdout, like head; the
                           command should end without a crash or hang.
  stdin-closed   minor     Starts the command without standard input; it should
                           work or say why it cannot.
  no-tty         minor     Looks for colour and cursor codes in output that goes
                           to a pipe; there should be none.
  no-color       minor     Sets NO_COLOR where the command prints in colour, if
                           needed on a terminal; the colour should go.

App
  app-restart    critical  Kills the app while it starts, is used and stops; it
                           should start again without help.
  app-data       critical  After the same kills and the next start, settings and
                           files should be complete and readable.
  app-stop       major     Closes the window or sends Ctrl-C; the app should end
                           in time, with everything it started.
  app-twice      major     Starts it again while it is running; the first one
                           should go on, and no data get lost.
  app-spaces     major     The user and the directory have names with spaces and
                           parentheses; nothing should change.
  app-unicode    major     The user and the directory have names like Jörg and
                           项目; nothing should change.
```

</details>

A check that cannot be decided on your machine is **skipped, with the reason**, and does not
count. It is never shown as passed.

**Stars:** critical checks count three times, major ones twice, minor ones once. A warning
counts half. The share of points becomes stars, rounded down to half ones. A failed critical
check allows at most three stars, because such a program can lose data.

## Reports

```
crashdummy --html report.html --svg report.svg --badge crash-test.svg -- ./build.sh
```

| Option | Output |
| --- | --- |
| `--html` | one web page without scripts or requests, light and dark |
| `--svg` | the terminal report as an image, like the one above |
| `--badge` | a badge for your README: ![crash test: 5.0 of 5 stars](docs/badge.svg) |
| `--json` | the whole report on stdout |
| `--progress json` | one line of JSON per step on stderr, [for programs that start crashdummy](docs/json.md) |
| `--bundle <DIR>` | a folder for every warning and failure, to pass on to someone else |

A bundle holds, for each finding, the output, the affected files after the kill and after a
normal run, and a reproduce command that works inside the bundle, next to a copy of the
tested directory. The directories, your user name and the computer name are replaced, and
`.git` and binary files that contain them are left out. Passwords, keys and other private
data in your files are **not** recognised, and compressed files are not looked into, so look
through a bundle before you share it.

In CI, use the exit code. `--min-stars 4` makes a lower rating fail, whatever the findings.

| Code | Meaning |
| --- | --- |
| 0 | rated, no failed check (with `--min-stars`: enough stars) |
| 1 | at least one failed check (with `--min-stars`: too few stars) |
| 2 | wrong usage, or crashdummy itself could not run |
| 3 | not rated: the command fails, hangs or is not deterministic in normal runs, or no check could be decided |
| 130 | interrupted |

**Can a rating change without a change of the program?** Yes, because of the two kill
checks. To find a torn file, a kill has to hit a write that often lasts less than a
millisecond. crashdummy watches the files and kills up to 24 times right after a write
begins, so such a defect usually shows up, but not always. The report only errs in one
direction: a torn file in it really was there. So if CI turns red once,

- do not just run it again, but use the reproduce command from the report,
- if a pull request should never fail by chance, leave these checks to a nightly job
  with more attempts:

```
crashdummy --skip kill-torn,kill-recover -- ./build.sh
crashdummy --only kill-torn,kill-recover --kills 40 -- ./build.sh
```

## Programs you know

Results on Windows 11, from six test runs each:

| Command | Stars | What happened |
| --- | --- | --- |
| `cargo generate-lockfile --offline` (1.99.0) | 3.0 every time | a kill can leave an empty `Cargo.lock` |
| `git init` (2.51.0) | 3.0 every time | a kill can leave an empty or cut off file in `.git`, which the next `git init` does not always repair |
| `npm pkg set version=2.0.0` (11.17.0) | 3.0 every time | a kill at the wrong moment leaves an empty `package.json`, which the next run cannot read |
| `git add b` | not rated | `.git/index` differs between normal runs, so `--ignore` or `--verify` is needed |

These are moments of about a millisecond, and all three are fine programs. The point is that
writing a file safely is easy to forget, everywhere.

Apps and servers, also on Windows 11:

| Program | Runs | Stars | What happened |
| --- | --- | --- | --- |
| 7-Zip File Manager (26.06) | 3 | 5.0 every time | all six checks passed; it keeps its settings in the registry, which is not tested |
| `python -m http.server` (3.11.9) | 3 | 5.0 every time | all six checks passed; it saves nothing, so there was nothing to lose |
| yEd (3.25.1, `--kills 4`) | 1 | 3.0 | a kill while it stops can leave an empty `history.xml`, and then yEd does not open its window any more. Seen after 1 of 6 kills, and after 2 of 5 in a second, targeted run |
| Apache (2.4.58) | 3 | not rated | does not start under the protection, because it opens a named pipe |

## Limits

- **It samples.** Five stars mean that nothing went wrong in these runs, not that nothing
  can. Very short writes are caught in the act only with some luck, see
  [above](#reports). Use `--kills` for more attempts.
- A kill ends the process, not the computer. What a power cut does to data that was not
  yet flushed to disk is not tested, and neither is a full disk.
- In a linked git worktree, the `.git` file is not copied, because it leads to the real
  repository. The command then sees no repository at all.
- On Unix, a child process that starts its own session survives the kill, as it would in
  real life.
- Locale and time zone are changed through environment variables. Most Windows programs use
  the system settings and never notice.
- `read-only` stops new files from being created. Files that are there can still be changed.
- The current directory is copied for every run. Leave out large directories that the
  command does not need with `--exclude`; more than 500 MB needs `--max-copy-mb`.

## Other tools

| Tool | Use it to |
| --- | --- |
| [bats](https://github.com/bats-core/bats-core), [trycmd](https://github.com/assert-rs/trycmd) | check that a program gives the output *you* describe |
| [nebula-cli-chaos](https://github.com/sagar0163/nebula-cli-chaos) | run chaos experiments from the command line, each described in YAML |
| [Toxiproxy](https://github.com/Shopify/toxiproxy), [Pumba](https://github.com/alexei-led/pumba) | disturb the network or containers of a service |
| [strace](https://strace.io) with `-e inject` | make chosen system calls fail on Linux |

crashdummy needs no description of the program and no setup, and in exchange tests only what
can be judged without knowing the program.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). False alarms are the bugs that matter most: if a
finding is wrong, please [open an issue](https://github.com/Joko686/crashdummy/issues) with
the output of `--json`.

## License

[MIT](LICENSE)
