#![windows_subsystem = "windows"]

fn main() {
    if let Err(err) = muzzy::open() {
        let message: Vec<_> = format!("{err}\0").encode_utf16().collect();
        let title: Vec<_> = "muzzy\0".encode_utf16().collect();
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                0x10,
            );
        }
    }
}
