# Testing apps that keep running

Desktop apps and servers do not end by themselves, and they keep their settings in your home
directory instead of the current one. `--app` is made for them:

```
crashdummy --app -- "C:\Program Files\7-Zip\7zFM.exe"
crashdummy --ready port:8000 -- python -m http.server 8000
crashdummy --ready text:listening --use "node client.js" -- node server.js
```

Each run starts the app, waits until it is ready, uses it if you say how, and asks it to stop.

## When is it ready?

| `--ready` | The app is ready when |
| --- | --- |
| `port:8000` | it accepts connections on that port of your computer. Nobody else may use the port |
| `window` | its main window is open. Windows only, and the default there. A splash screen or a message box does not count |
| `window:Inbox` | a window is open with this text in its title, whatever kind of window |
| `file:server.pid`, `file:~/app/state` | this file was written. `~` is the home directory of the test |
| `text:listening` | it printed this. Some programs hold back what they print while nobody watches, for example Python without `-u` |

`--timeout` limits how long that may take. `--use` is a shell command that does something with
the running app, such as changing a setting through its interface. `--verify` checks the
result afterwards, while the app is still running.

## Your own settings

The app gets an empty home directory of its own. `HOME`, `USERPROFILE`, `APPDATA` and
`LOCALAPPDATA` lead there, `XDG_*` is removed. But an app may ignore all of that, so the
system itself refuses every write outside the test directory:

| System | How |
| --- | --- |
| Windows | a restricted access token with low integrity, which also covers the registry |
| Linux | Landlock, from kernel 6.2 on |
| macOS | a sandbox profile |

Before the app starts, crashdummy tries out whether the protection holds. If it does not,
or if that cannot be found out, there is no test.

### Testing with your real settings

A new app has little to lose. `--data` gives it a copy of what you use every day:

```
crashdummy --app --data "%APPDATA%\yEd" -- "C:\Program Files\yEd\yEd.exe"
```

The copy is at the same place in the home directory of the test, where the app looks for it.
The original is only read. crashdummy compares it with what it was before, after the first run
and at the end, and stops with a message if a single byte is different. `--exclude` leaves out
what need not be copied, such as caches.

### What the protection does not cover

- The app can read your files and use the network. What it does to a server somewhere else
  is real.
- On Windows, files in `AppData\LocalLow` could be deleted, though not changed. crashdummy
  looks for that after every run and stops with a message.
- The commands from `--use` and `--verify` are yours and run without restrictions.

On Windows, the windows of the app open on a desktop of their own, where you do not see them,
and do not disturb your work. An app that is already running there has to be closed first.

## What counts as lost data?

Apps rewrite their files all the time, so crashdummy does not compare bytes. It splits each
file into entries, such as `theme = dark`, and expects those that are the same after every
normal run. Files that are gone, empty, cut off or no valid JSON any more are a failure, and
so is a file that has lost most of its entries. A few lost entries are a warning.

- With `--use "..."`, crashdummy also knows which entries come from being used. Losing most
  of those is a failure, even if everything else is there: that is what an app does that
  silently starts over with its defaults.
- Numbers and switches that have another value are not counted: many apps keep a counter of
  crashes, for example.
- Caches, logs, lock files, backups and temporary files are left out by their names.
  `--ignore` leaves out more.
- Other formats, such as databases, are only checked for being there and for how they begin.
  `--verify` can look into them.

## When is it killed?

Eight times at evenly spread moments (`--kills`), and then as soon as a file changes: at the
very first start, at later starts, while nothing happens, during `--use` and after it was
asked to stop. Slow apps get fewer of the second kind. A finding names the moment, and its
command repeats it with `--kill-at stop+5`, which means 5 ms after it was asked to stop.

## How it is asked to stop

On Windows, crashdummy closes the main window, like a click on the cross. If a dialog
blocks that window, such as a welcome, the dialog goes first. An app without a window
gets Ctrl-C in its console. On Linux and macOS it gets `SIGTERM`. After ten seconds
(`--stop-timeout`), everything that is left is ended by force.

## Limits

- Apps made with Electron, and browsers based on Chromium, do not start under the
  protection on Windows. crashdummy then says so and gives no rating.
- Nor do programs that open named pipes of their own with the usual rights. Apache does that,
  and so does Node.js when it starts other programs. Windows does not let a protected
  program open such a pipe, even if it has just created it.
- An app that insists on writing outside its home directory, or to the registry, may not
  start either.
- What an app keeps only in memory until it ends is lost by every kill. crashdummy does not
  report that, because it only compares with what was saved before.
- Settings in the Windows registry cannot be saved during the test, so they are not tested.
- Windows are not recognised on Linux and macOS. Use `file:`, `port:` or `text:` there.
- On macOS, a helper process that leaves the process group of the app right after its start
  may not be found.
