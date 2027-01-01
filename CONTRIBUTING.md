# Contributing

```
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test
```

CI runs the same on Linux, macOS and Windows.

## How it fits together

| Module | Job |
| --- | --- |
| `engine` | baseline, then every check, then a closing control run |
| `sandbox` | copies the working directory once, then once more for every run |
| `runner` | the only place that starts and kills processes |
| `baseline` | finds out what a normal run looks like, or that there is none |
| `outside` | refuses commands that would reach the original directory |
| `context` | what a check may use: sandboxes, run settings, comparison with the baseline |
| `scenarios` | the checks, one module each |
| `model` | the report; every output format is rendered from it |
| `bundle`, `scrub` | `--bundle`: writes the evidence of each finding, without names or personal paths |
| `ui` | terminal, HTML, SVG and badge; `layout` is shared by terminal and SVG |
| `app::guard` | keeps an app from writing outside its test directory, and proves it first |
| `app::process` | starts an app under the guard, asks it to stop, and ends everything it started |
| `app::place` | the home directory of an app, and copies of its files between runs |
| `app::session` | one run of an app: started, ready, in use, asked to stop |
| `app::strike` | kills an app at many moments and starts it again |
| `app::facts` | what the files of an app say, and what of it was lost |
| `app::checks` | the checks for `--app`, one file each |
| `pty` | runs a command with its output on a terminal |

## Adding a check

1. Create `src/scenarios/<group>/<name>.rs` with a type that implements `Scenario`, and
   add it to the list in `src/scenarios/<group>.rs`.
2. Add a fixture with the defect to `crates/fixtures/src/bin`, and make sure a known-good
   one passes. A check needs tests for both: false alarms are worse than misses.
3. A check that is not conclusive on a machine returns `Outcome::skip` with the reason.
   It never reports a pass for something it did not observe.
4. Every warning or failure carries a finding with a reproduce command.
