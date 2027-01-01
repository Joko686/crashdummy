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
    if fault == "deaf" {
        ignore_requests_to_stop();
    }
    if fault == "never-ready" {
        println!("still starting");
        thread::sleep(Duration::from_secs(60));
    }
    let store = Store::open();
    let mut settings = store.load();
    settings.starts += 1;
    store.save(&settings);
    if fault == "leaves-child" {
        leave_child();
    }

    let listener = TcpListener::bind(("127.0.0.1", rest[0].parse().unwrap())).unwrap();
    println!("listening on port {}", rest[0]);
    for connection in listener.incoming().flatten() {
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
        if fault == "quits" {
            return;
        }
    }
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

#[cfg(windows)]
fn ignore_requests_to_stop() {
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: *const core::ffi::c_void, add: i32) -> i32;
    }
    unsafe { SetConsoleCtrlHandler(core::ptr::null(), 1) };
}

#[cfg(unix)]
fn ignore_requests_to_stop() {
    unsafe extern "C" {
        fn signal(number: i32, handler: usize) -> usize;
    }
    const SIGTERM: i32 = 15;
    const SIG_IGN: usize = 1;
    unsafe { signal(SIGTERM, SIG_IGN) };
}

struct Settings {
    name: String,
    starts: u32,
}

struct Store {
    dir: PathBuf,
}

impl Store {
    fn open() -> Self {
        let base = if cfg!(windows) { env::var_os("APPDATA") } else { env::var_os("HOME") };
        let dir = PathBuf::from(base.unwrap()).join(".app_server");
        fs::create_dir_all(&dir).unwrap();
        Store { dir }
    }

    fn load(&self) -> Settings {
        let Ok(text) = fs::read_to_string(self.dir.join("settings.json")) else {
            return Settings { name: "nobody".to_owned(), starts: 0 };
        };
        let value = |key: &str| {
            let (_, rest) = text.split_once(&format!("\"{key}\": ")).expect("damaged settings");
            rest.split([',', '\n']).next().unwrap().trim_matches('"').to_owned()
        };
        Settings { name: value("name"), starts: value("starts").parse().unwrap() }
    }

    fn save(&self, settings: &Settings) {
        let Settings { name, starts } = settings;
        let text = format!(
            "{{\n  \"language\": \"en\",\n  \"theme\": \"dark\",\n  \"volume\": 70,\n  \
             \"name\": \"{name}\",\n  \"starts\": {starts}\n}}\n"
        );
        let new = self.dir.join("settings.json.new");
        fs::write(&new, text).unwrap();
        fs::rename(&new, self.dir.join("settings.json")).unwrap();
    }
}
