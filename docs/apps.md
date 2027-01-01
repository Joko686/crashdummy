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

What the protection does not cover:

- The app can read your files and use the network. What it does to a server somewhere else
  is real.
- On Windows, files in `AppData\LocalLow` could be deleted, though not changed. crashdummy
  looks for that after every run and stops with a message.
- The commands from `--use` and `--verify` are yours and run without restrictions.

On Windows, the windows of the app open on a desktop of their own, where you do not see them,
and do not disturb your work. An app that is already running there has to be closed first.

## How it is asked to stop

On Windows, crashdummy closes the main window, like a click on the cross. An app without one
gets Ctrl-C in its console. On Linux and macOS it gets `SIGTERM`. After ten seconds
(`--stop-timeout`), everything that is left is ended by force.

## Limits

- Apps made with Electron, and browsers based on Chromium, do not start under the
  protection on Windows. crashdummy then says so and gives no rating.
- An app that insists on writing outside its home directory, or to the registry, may not
  start either.
- Settings in the Windows registry cannot be saved during the test, so they are not tested.
- Windows are not recognised on Linux and macOS. Use `file:`, `port:` or `text:` there.
- On macOS, a helper process that leaves the process group of the app right after its start
  may not be found.
