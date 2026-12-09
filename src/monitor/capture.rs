use crate::Result;
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN},
};

pub(super) struct Capture {
    screen: HDC,
    target: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *const u8,
    rgb: Vec<u8>,
    pub width: u16,
    pub height: u16,
}

impl Capture {
    pub(super) fn new() -> Result<Self> {
        let (source_width, source_height) = screen_size()?;
        let scale = (1280. / source_width as f64)
            .min(720. / source_height as f64)
            .min(1.);
        let width = (source_width as f64 * scale).round().max(1.) as u16;
        let height = (source_height as f64 * scale).round().max(1.) as u16;
        let mut capture = Self {
            screen: null_mut(),
            target: null_mut(),
            bitmap: null_mut(),
            previous: null_mut(),
            pixels: std::ptr::null(),
            rgb: vec![0; width as usize * height as usize * 3],
            width,
            height,
        };
        unsafe {
            capture.screen = GetDC(null_mut());
            if capture.screen.is_null() {
                return Err("Could not open the Windows desktop.".into());
            }
            capture.target = CreateCompatibleDC(capture.screen);
            if capture.target.is_null() {
                return Err("Could not create the preview surface.".into());
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width.into(),
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buffer = null_mut();
            capture.bitmap = CreateDIBSection(
                capture.target,
                &info,
                DIB_RGB_COLORS,
                &mut buffer,
                null_mut(),
                0,
            );
            if capture.bitmap.is_null() || buffer.is_null() {
                return Err("Could not allocate the preview frame.".into());
            }
            capture.pixels = buffer.cast();
            capture.previous = SelectObject(capture.target, capture.bitmap.cast());
            if capture.previous.is_null() {
                return Err("Could not select the preview frame.".into());
            }
            SetStretchBltMode(capture.target, COLORONCOLOR);
        }
        Ok(capture)
    }

    pub(super) fn frame(&mut self, encoded: &mut Vec<u8>) -> Result<()> {
        let (source_width, source_height) = screen_size()?;
        unsafe {
            if StretchBlt(
                self.target,
                0,
                0,
                self.width.into(),
                self.height.into(),
                self.screen,
                0,
                0,
                source_width,
                source_height,
                SRCCOPY | CAPTUREBLT,
            ) == 0
            {
                return Err("Could not capture the desktop. Unlock Windows and try again.".into());
            }
            GdiFlush();
            let pixels = std::slice::from_raw_parts(
                self.pixels,
                self.width as usize * self.height as usize * 4,
            );
            let (rgb_pixels, _) = self.rgb.as_chunks_mut::<3>();
            let (bgra_pixels, _) = pixels.as_chunks::<4>();
            for (rgb, bgra) in rgb_pixels.iter_mut().zip(bgra_pixels) {
                *rgb = [bgra[2], bgra[1], bgra[0]];
            }
        }
        encoded.clear();
        image::codecs::jpeg::JpegEncoder::new_with_quality(encoded, 65).encode(
            &self.rgb,
            self.width.into(),
            self.height.into(),
            image::ExtendedColorType::Rgb8,
        )?;
        Ok(())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.target, self.previous);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap.cast());
            }
            if !self.target.is_null() {
                DeleteDC(self.target);
            }
            if !self.screen.is_null() {
                ReleaseDC(HWND::default(), self.screen);
            }
        }
    }
}

fn screen_size() -> Result<(i32, i32)> {
    let size = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if size.0 > 0 && size.1 > 0 {
        Ok(size)
    } else {
        Err("Windows has no active primary display.".into())
    }
}
