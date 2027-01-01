# For programs that start crashdummy

A graphical front end or a script can run crashdummy and read its progress and its report
as JSON:

```
crashdummy --json --progress json -- python convert.py
```

The report goes to standard output, the progress to standard error.

## Progress

`--progress json` writes one JSON object per line:

```json
{"event":"started","name":"test","done":0,"total":16,"message":"python convert.py"}
{"event":"step","name":"baseline","done":0,"total":16,"message":"normal runs, to know what to expect"}
{"event":"step","name":"kill-torn","done":0,"total":16,"message":"Killed: no torn files"}
{"event":"step","name":"kill-torn","done":1,"total":16,"message":"killed 24 times, and every file was complete","verdict":"pass"}
{"event":"step","name":"kill-recover","done":1,"total":16,"message":"Killed: next run recovers"}
{"event":"step","name":"control","done":16,"total":16,"message":"one more normal run, to see that nothing changed meanwhile"}
{"event":"finished","name":"test","done":16,"total":16,"message":"3.0 of 5 stars: 13 passed, 3 failed"}
```

| Field | Content |
| --- | --- |
| `event` | `started` once, then `step` whenever something begins and when a check ends, then `finished` once |
| `name` | `test` in the first and the last line; otherwise what it is about: `baseline`, the id of a check as in `--list`, or `control` |
| `done` | number of finished checks |
| `total` | number of checks of this test |
| `message` | a text to show. Its wording may change, so do not parse it |
| `verdict` | only when a check ends: `pass`, `warn`, `fail` or `skip` |

- A check has two lines with the same `name`. The first comes when it begins, and its
  `message` is the title. The second comes when it ends, with `done` one higher, the
  `verdict`, and the result as `message`.
- Every object has the first five fields. Later versions may add fields and steps.
- If the command cannot be rated, `finished` comes right after `baseline`, and `message`
  says why. `done` then stays below `total`.
- If crashdummy itself cannot go on, for example because the command does not exist, there
  is no `finished`, but a plain text line that starts with `crashdummy:`. The exit code is 2,
  or 130 if the test was cancelled. So take the lines that are JSON objects with an
  `event`, and keep the others to show them.
- Keep reading until the program ends. A full pipe that nobody reads would stop it.

## Cancelling

| How | What happens |
| --- | --- |
| Ctrl-C, or `SIGINT` or `SIGTERM` | the tested command ends, the temporary files are removed, exit code 130 |
| the program that started crashdummy ends, with `--progress json` | the same |
| crashdummy is ended by force | on Windows and Linux the tested command ends at once; the temporary files are removed by the next test |

Without `--progress json`, crashdummy goes on when the program that started it ends. That
keeps `nohup` and similar tools working.

## The report

`--json` prints one document. `schema` is raised when a field changes its meaning or
disappears; new fields can appear at any time.

| Field | Content |
| --- | --- |
| `schema`, `version` | `1`, and the version of crashdummy |
| `command` | the tested command, one string per argument |
| `platform` | for example `windows-x86_64` |
| `baseline` | the normal runs: `runs`, `duration_ms`, `exit_code`, `writes`, `stdout_stable`, and `problem`, which says why there is no rating. For apps, `ready` is what showed that they had started, and `duration_ms` the time until then; `exit_code` is then `null` |
| `rating` | `null`, or `stars` (0 to 5 in half steps), `score` (0 to 1), `capped`, and the numbers `passed`, `warned`, `failed`, `skipped` |
| `checks` | one object per check: `id`, `title`, `group`, `severity`, `verdict` (`pass`, `warn`, `fail`, `skip`), `summary`, `findings`, `runs`, `duration_ms` |
| `checks[].findings` | `summary`, `details` (a list of lines), `reproduce`, a command line, and `folder`, the absolute path of its folder in the bundle, or `null` |
| `notes` | remarks about the test as a whole |
| `bundle` | the absolute path of the bundle, or `null` |
| `runs`, `duration_ms` | how often the command was started, and how long everything took |

`folder` and `bundle` need `--bundle DIR`, where `DIR` must be new or empty. They are `null`
without it, without a warning or failure, and if the bundle could not be written, which a
note then says. The `report.json` inside a bundle leaves them out, because it is made to be
shared.

Apps and servers are tested with the same options plus `--app` or `--ready SIGN`, see
[apps.md](apps.md). Their checks have the group `app`.

The exit codes are the same as without `--json`, see the [README](../README.md#reports).
