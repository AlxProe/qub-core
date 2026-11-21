//! Native adapter; all calls are made by qub-audio-owner.
use crate::gui_audio::MciCommands;
use std::ffi::c_void;

#[cfg_attr(target_os = "windows", link(name = "winmm"))]
unsafe extern "system" {
    fn mciSendStringW(
        command: *const u16,
        result: *mut u16,
        len: u32,
        callback: *mut c_void,
    ) -> u32;
}
#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}
#[repr(C)]
#[derive(Default)]
struct Message {
    window: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: Point,
    private: u32,
}

#[cfg_attr(target_os = "windows", link(name = "user32"))]
unsafe extern "system" {
    fn PeekMessageW(
        message: *mut Message,
        window: *mut c_void,
        first: u32,
        last: u32,
        remove: u32,
    ) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
}

pub struct WindowsMci;
impl MciCommands for WindowsMci {
    fn command(&mut self, command: &str) -> Result<(), u32> {
        let wide = command
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        let code =
            unsafe { mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) };
        if code == 0 {
            Ok(())
        } else {
            Err(code)
        }
    }
    fn pump(&mut self) {
        // Service driver-created windows/messages while idle, without moving
        // MCI calls onto the GUI thread or allowing a busy queue to starve stop.
        for _ in 0..32 {
            let mut message = Message::default();
            if unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, 1) } == 0 {
                break;
            }
            if message.message != 0x0012 {
                // WM_QUIT is a thread signal, not a window message.
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}
