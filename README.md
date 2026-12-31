# crashdummy

A crash test for any command-line program: it runs your command under bad conditions and
gives it up to five stars, with a reason and a reproduce command for every failure.

> Work in progress. The first release is being built.

**Your command really runs, many times, and gets killed on purpose.** It works in temporary
copies of the current directory, but everything else is real: network, databases, your home
directory. Do not use it on deploy scripts or anything else with outside effects.

## License

MIT
