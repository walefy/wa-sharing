use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, HALFTONE,
        HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
        SetStretchBltMode, StretchBlt,
    },
    Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow},
    UI::WindowsAndMessaging::{GetClientRect, IsHungAppWindow, IsIconic, PW_RENDERFULLCONTENT},
};

const MAX_WIDTH: i32 = 480;
const MAX_HEIGHT: i32 = 270;
const BITS_PER_PIXEL: u16 = 24;
const BYTES_PER_PIXEL: usize = 3;
const FILE_HEADER_SIZE: usize = 14;
const HEADERS_SIZE: usize = FILE_HEADER_SIZE + size_of::<BITMAPINFOHEADER>();

pub fn of_window(window: HWND) -> Option<Vec<u8>> {
    let cannot_draw = unsafe { IsIconic(window).as_bool() || IsHungAppWindow(window).as_bool() };
    if cannot_draw {
        return None;
    }
    let mut area = RECT::default();
    unsafe { GetClientRect(window, &mut area) }.ok()?;
    let screen = ScreenContext::open()?;
    let canvas = Canvas::new(screen.0, area.right, area.bottom)?;
    let whole_content = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT);
    unsafe { PrintWindow(window, canvas.context, whole_content) }
        .as_bool()
        .then(|| shrink(screen.0, canvas.context, area))?
}

pub fn of_monitor(monitor: HMONITOR) -> Option<Vec<u8>> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.ok().ok()?;
    let screen = ScreenContext::open()?;
    shrink(screen.0, screen.0, info.rcMonitor)
}

fn shrink(screen: HDC, source: HDC, area: RECT) -> Option<Vec<u8>> {
    let (source_width, source_height) = (area.right - area.left, area.bottom - area.top);
    let (width, height) = fit(source_width, source_height)?;
    let canvas = Canvas::new(screen, width, height)?;
    unsafe {
        SetStretchBltMode(canvas.context, HALFTONE);
        StretchBlt(
            canvas.context,
            0,
            0,
            width,
            height,
            Some(source),
            area.left,
            area.top,
            source_width,
            source_height,
            SRCCOPY,
        )
    }
    .ok()
    .ok()?;
    canvas.into_image()
}

fn fit(width: i32, height: i32) -> Option<(i32, i32)> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let scale = (f64::from(MAX_WIDTH) / f64::from(width))
        .min(f64::from(MAX_HEIGHT) / f64::from(height))
        .min(1.0);
    let scaled = |size: i32| ((f64::from(size) * scale).round() as i32).max(1);
    Some((scaled(width), scaled(height)))
}

struct ScreenContext(HDC);

impl ScreenContext {
    fn open() -> Option<Self> {
        let context = unsafe { GetDC(None) };
        (!context.is_invalid()).then_some(Self(context))
    }
}

impl Drop for ScreenContext {
    fn drop(&mut self) {
        unsafe { ReleaseDC(None, self.0) };
    }
}

struct Canvas {
    context: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(screen: HDC, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            if bitmap.is_invalid() {
                return None;
            }
            let context = CreateCompatibleDC(Some(screen));
            let previous = SelectObject(context, bitmap.into());
            Some(Self {
                context,
                bitmap,
                previous,
                width,
                height,
            })
        }
    }

    fn into_image(self) -> Option<Vec<u8>> {
        let row_size = (self.width as usize * BYTES_PER_PIXEL).next_multiple_of(4);
        let mut pixels = vec![0u8; row_size * self.height as usize];
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.width,
            biHeight: self.height,
            biPlanes: 1,
            biBitCount: BITS_PER_PIXEL,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut info = BITMAPINFO {
            bmiHeader: header,
            ..Default::default()
        };
        let copied_rows = unsafe {
            SelectObject(self.context, self.previous);
            GetDIBits(
                self.context,
                self.bitmap,
                0,
                self.height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        let is_complete = copied_rows == self.height;
        let has_content = !is_single_color(&pixels, row_size, self.width as usize);
        (is_complete && has_content).then(|| bitmap_file(self.width, self.height, &pixels))
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.context, self.previous);
            let _ = DeleteDC(self.context);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

fn is_single_color(pixels: &[u8], row_size: usize, width: usize) -> bool {
    let first = &pixels[..BYTES_PER_PIXEL];
    pixels
        .chunks_exact(row_size)
        .flat_map(|row| row[..width * BYTES_PER_PIXEL].chunks_exact(BYTES_PER_PIXEL))
        .all(|pixel| pixel == first)
}

fn bitmap_file(width: i32, height: i32, pixels: &[u8]) -> Vec<u8> {
    let file_size = (HEADERS_SIZE + pixels.len()) as u32;
    let mut file = Vec::with_capacity(file_size as usize);
    file.extend(b"BM");
    file.extend(file_size.to_le_bytes());
    file.extend([0; 4]);
    file.extend((HEADERS_SIZE as u32).to_le_bytes());
    file.extend((size_of::<BITMAPINFOHEADER>() as u32).to_le_bytes());
    file.extend(width.to_le_bytes());
    file.extend(height.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(BITS_PER_PIXEL.to_le_bytes());
    file.resize(HEADERS_SIZE, 0);
    file.extend(pixels);
    file
}
