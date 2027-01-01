//! A desktop app with one window. Closing it writes `settings.ini` in the user's directory.
//!
//! Faults: `asks` opens a question instead of closing, `hides` goes on without a window,
//! `complains` only shows a message box. `welcomes` is no fault: a dialog blocks the window
//! until somebody closes it.

#[cfg(not(windows))]
fn main() {
    panic!("only for Windows");
}

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;

    #[repr(C)]
    struct Class {
        style: u32,
        procedure: unsafe extern "system" fn(Handle, u32, usize, isize) -> isize,
        class_extra: i32,
        window_extra: i32,
        instance: Handle,
        icon: Handle,
        cursor: Handle,
        background: Handle,
        menu: *const u16,
        name: *const u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Message {
        window: Handle,
        number: u32,
        first: usize,
        second: isize,
        time: u32,
        point: [i32; 2],
        private: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassW(class: *const Class) -> u16;
        fn CreateWindowExW(
            extended: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Handle,
            menu: Handle,
            instance: Handle,
            parameter: *const c_void,
        ) -> Handle;
        fn DefWindowProcW(window: Handle, number: u32, first: usize, second: isize) -> isize;
        fn DestroyWindow(window: Handle) -> i32;
        fn ShowWindow(window: Handle, how: i32) -> i32;
        fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
        fn DispatchMessageW(message: *const Message) -> isize;
        fn PostQuitMessage(code: i32);
        fn IsWindowEnabled(window: Handle) -> i32;
        fn MessageBoxW(owner: Handle, text: *const u16, title: *const u16, kind: u32) -> i32;
    }

    const WM_DESTROY: u32 = 2;
    const WM_CLOSE: u32 = 16;
    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const SW_HIDE: i32 = 0;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn fault() -> String {
        std::env::args().nth(1).unwrap_or_default()
    }

    unsafe extern "system" fn procedure(window: Handle, number: u32, first: usize, second: isize) -> isize {
        unsafe {
            match (number, fault().as_str()) {
                (WM_CLOSE, "asks") => {
                    open("Save changes?");
                }
                (WM_CLOSE, "welcomes") if IsWindowEnabled(window) == 0 => {}
                (WM_CLOSE, "hides") => {
                    ShowWindow(window, SW_HIDE);
                }
                (WM_CLOSE, _) => {
                    let dir = std::env::var_os("APPDATA").unwrap();
                    let file = std::path::Path::new(&dir).join("app_window.ini");
                    std::fs::write(file, "width=300\nheight=200\n").unwrap();
                    DestroyWindow(window);
                }
                (WM_DESTROY, _) => PostQuitMessage(0),
                _ => return DefWindowProcW(window, number, first, second),
            }
        }
        0
    }

    fn open(title: &str) -> Handle {
        let (class, title) = (wide("fixture"), wide(title));
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                0,
                0,
                300,
                200,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        }
    }

    pub fn main() {
        if fault() == "complains" {
            let (text, title) = (wide("The disk is full."), wide("Error"));
            unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), 0) };
            return;
        }
        let name = wide("fixture");
        let class = Class {
            style: 0,
            procedure,
            class_extra: 0,
            window_extra: 0,
            instance: null_mut(),
            icon: null_mut(),
            cursor: null_mut(),
            background: null_mut(),
            menu: null(),
            name: name.as_ptr(),
        };
        unsafe { RegisterClassW(&class) };
        let window = open("Fixture app");
        if fault() == "welcomes" {
            let (text, title) = (wide("Did you know?"), wide("Welcome"));
            unsafe { MessageBoxW(window, text.as_ptr(), title.as_ptr(), 0) };
        }
        let mut message = Message {
            window: null_mut(),
            number: 0,
            first: 0,
            second: 0,
            time: 0,
            point: [0; 2],
            private: 0,
        };
        unsafe {
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        }
    }
}
