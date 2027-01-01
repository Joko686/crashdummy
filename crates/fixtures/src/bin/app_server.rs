//! An app that keeps running: a small server with settings in the user's directory.
//!
//! `app_server <fault> <port>` starts it, `app_server use <port> <name>` is a client that
//! changes a setting. Without a fault (`good`) it does everything right.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, fs, thread};

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [fault, rest @ ..] = &arguments[..] else { panic!("app_server <fault> <port>") };
    match fault.as_str() {
        "use" => return change_name(&rest[0], &rest[1]),
        "sleep" => return thread::sleep(Duration::from_secs(60)),
        _ => {}
    }
    stop::listen();
    if fault == "never-ready" {
        println!("still starting");
        thread::sleep(Duration::from_secs(60));
    }
    let port: u16 = rest[0].parse().unwrap();
    if fault == "stubborn" {
        // Knows the real places, whatever it is told.
        for (variable, delete) in [("REAL_SETTINGS", false), ("REAL_LOW", true)] {
            let Some(path) = env::var_os(variable) else { continue };
            let _ = if delete { fs::remove_file(path) } else { fs::write(path, "overwritten") };
        }
    }
    let store = Store::open(fault);
    let lock = store.dir.join("running");
    if fault == "stale-lock" {
        if lock.exists() {
            eprintln!("app_server is already running");
            std::process::exit(1);
        }
        fs::write(&lock, "").unwrap();
    }
    if fault == "gives-way"
        && let Ok(mut other) = TcpStream::connect(("127.0.0.1", port))
    {
        // Ends the first one and takes its place.
        writeln!(other, "quit").unwrap();
        thread::sleep(Duration::from_millis(200));
    }
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) if fault == "clashes" => panic!("{error}"),
        Err(error) => {
            eprintln!("cannot use port {port}: {error}");
            std::process::exit(1);
        }
    };
    let mut settings = store.load();
    settings.starts += 1;
    store.save(&settings);
    if fault == "leaves-child" {
        leave_child();
    }

    listener.set_nonblocking(true).unwrap();
    println!("listening on port {port}");
    while !stop::requested() || fault == "deaf" {
        let Ok((connection, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(2));
            continue;
        };
        connection.set_nonblocking(false).unwrap();
        let mut line = String::new();
        // Somebody may only look whether the port is open.
        if BufReader::new(&connection).read_line(&mut line).is_err() {
            continue;
        }
        if let Some(name) = line.trim().strip_prefix("name ") {
            settings.name = name.to_owned();
            store.save(&settings);
            let _ = (&connection).write_all(b"saved\n");
        }
        if fault == "quits" || line.trim() == "quit" {
            return;
        }
    }
    store.save(&settings);
    let _ = fs::remove_file(lock);
}

fn change_name(port: &str, name: &str) {
    let mut connection = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    writeln!(connection, "name {name}").unwrap();
    let mut answer = String::new();
    BufReader::new(connection).read_line(&mut answer).unwrap();
    assert_eq!(answer, "saved\n");
}

/// It writes to the same output, so it has to be stopped for that to end.
#[allow(clippy::zombie_processes)] // Leaving the child behind is the point.
fn leave_child() {
    let mut command = Command::new(env::current_exe().unwrap());
    command.arg("sleep").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        // Without the console, Ctrl-C does not reach it.
        const DETACHED_PROCESS: u32 = 8;
        std::os::windows::process::CommandExt::creation_flags(&mut command, DETACHED_PROCESS);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().unwrap();
}

/// Ctrl-C and `SIGTERM` only set a flag, so that there is time to save.
mod stop {
    use std::sync::atomic::{AtomicBool, Ordering};

    static REQUESTED: AtomicBool = AtomicBool::new(false);

    pub fn requested() -> bool {
        REQUESTED.load(Ordering::Relaxed)
    }

    #[cfg(windows)]
    pub fn listen() {
        unsafe extern "system" {
            fn SetConsoleCtrlHandler(handler: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
        }
        unsafe extern "system" fn on_event(_: u32) -> i32 {
            REQUESTED.store(true, Ordering::Relaxed);
            1
        }
        unsafe { SetConsoleCtrlHandler(on_event, 1) };
    }

    #[cfg(unix)]
    pub fn listen() {
        unsafe extern "C" {
            fn signal(number: i32, handler: extern "C" fn(i32)) -> usize;
        }
        extern "C" fn on_signal(_: i32) {
            REQUESTED.store(true, Ordering::Relaxed);
        }
        const SIGTERM: i32 = 15;
        unsafe { signal(SIGTERM, on_signal) };
    }
}

struct Settings {
    name: String,
    starts: u32,
}

/// Faults: `torn` and `resets` write slowly and in place. If the file is damaged, `torn`
/// does not start, and `resets` goes on with the defaults without a word.
struct Store {
    dir: PathBuf,
    careless: bool,
    forgiving: bool,
}

impl Store {
    fn open(fault: &str) -> Self {
        let base = if cfg!(windows) { env::var_os("APPDATA") } else { env::var_os("HOME") };
        let dir = PathBuf::from(base.unwrap()).join(".app_server");
        fs::create_dir_all(&dir).unwrap();
        Store { dir, careless: matches!(fault, "torn" | "resets"), forgiving: fault == "resets" }
    }

    fn load(&self) -> Settings {
        let new = || Settings { name: "nobody".to_owned(), starts: 0 };
        let Ok(text) = fs::read_to_string(self.dir.join("settings.json")) else { return new() };
        let value = |key: &str| {
            let (_, rest) = text.split_once(&format!("\"{key}\": "))?;
            Some(rest.split_once([',', '\n'])?.0.trim_matches('"').to_owned())
        };
        let known = || Some(Settings { name: value("name")?, starts: value("starts")?.parse().ok()? });
        known().unwrap_or_else(|| if self.forgiving { new() } else { panic!("damaged settings") })
    }

    fn save(&self, settings: &Settings) {
        let Settings { name, starts } = settings;
        let text = format!(
            "{{\n  \"language\": \"en\",\n  \"theme\": \"dark\",\n  \"volume\": 70,\n  \
             \"name\": \"{name}\",\n  \"starts\": {starts}\n}}\n"
        );
        let file = self.dir.join("settings.json");
        if self.careless {
            let mut out = fs::File::create(file).unwrap();
            let (first, second) = text.split_at(text.len() / 2);
            out.write_all(first.as_bytes()).unwrap();
            thread::sleep(Duration::from_millis(40));
            out.write_all(second.as_bytes()).unwrap();
            return;
        }
        let new = self.dir.join("settings.json.new");
        fs::write(&new, text).unwrap();
        // Scanners may hold the file for a moment.
        for _ in 0..50 {
            if fs::rename(&new, &file).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("cannot save");
    }
}
