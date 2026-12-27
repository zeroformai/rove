//! WebView2 captures for browser surfaces and user-requested screenshots.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, SyncSender, TrySendError},
    Arc, Mutex,
};
use webview2_com::{
    CapturePreviewCompletedHandler,
    Microsoft::Web::WebView2::Win32::{ICoreWebView2, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG},
};
use windows::Win32::{
    Foundation::HGLOBAL,
    System::Com::{
        IStream, StructuredStorage::CreateStreamOnHGlobal, STATFLAG_NONAME, STATSTG,
        STREAM_SEEK_SET,
    },
};
use wry::{WebView, WebViewExtWindows};

pub(crate) fn bytes(stream: &IStream) -> windows::core::Result<Vec<u8>> {
    read_png(stream, 8 * 1024 * 1024)
}

fn read_png(stream: &IStream, limit: u64) -> windows::core::Result<Vec<u8>> {
    let mut stat = STATSTG::default();
    // SAFETY: stream is an owned in-memory COM stream on the WebView's UI thread.
    unsafe {
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        if stat.cbSize == 0 || stat.cbSize > limit {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                0x8007000Eu32 as i32,
            )));
        }
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0u8; stat.cbSize as usize];
        let mut read = 0;
        stream
            .Read(
                bytes.as_mut_ptr().cast(),
                bytes.len() as u32,
                Some(&mut read),
            )
            .ok()?;
        if read as usize != bytes.len() {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
        }
        Ok(bytes)
    }
}

fn capture_png(
    view: &WebView,
    done: impl FnOnce(windows::core::Result<IStream>) + 'static,
) -> windows::core::Result<()> {
    capture_core_png(&view.webview(), done)
}

fn capture_core_png(
    core: &ICoreWebView2,
    done: impl FnOnce(windows::core::Result<IStream>) + 'static,
) -> windows::core::Result<()> {
    // A null HGLOBAL asks COM to allocate and free its own backing buffer.
    let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true)? };
    let output = stream.clone();
    let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
        done(result.map(|_| output));
        Ok(())
    }));
    unsafe {
        core.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &handler,
        )
    }
}

pub fn background(
    view: &WebView,
    done: impl FnOnce(Option<String>) + 'static,
) -> windows::core::Result<()> {
    capture_png(view, move |result| {
        done(
            result
                .and_then(|stream| bytes(&stream))
                .ok()
                .map(|bytes| format!("data:image/png;base64,{}", STANDARD.encode(bytes))),
        );
    })
}

#[derive(Debug)]
pub struct Screenshot {
    pub png: Vec<u8>,
    pub bitmap: Option<Vec<u8>>,
    pub preview: Option<Preview>,
}

#[derive(Debug)]
pub struct Preview {
    pub size: [u32; 2],
    pub bgra: Vec<u8>,
    pub image: String,
}

pub fn agent_screenshot(
    core: &ICoreWebView2,
    captured: impl FnOnce() + 'static,
    done: impl FnOnce(Option<String>) + Send + 'static,
) -> windows::core::Result<()> {
    capture_core_png(core, move |result| {
        captured();
        let Ok(png) = result.and_then(|stream| read_png(&stream, 64 * 1024 * 1024)) else {
            done(None);
            return;
        };
        std::thread::spawn(move || done(agent_jpeg(&png)));
    })
}

// 300 KiB becomes 400 KiB of raw base64, within the 512 KiB bridge limit.
fn agent_jpeg(png: &[u8]) -> Option<String> {
    let mut image = decode_png(png).ok()?;
    for (width, height, quality) in [(1280, 960, 85), (1280, 960, 65), (800, 600, 60), (480, 360, 55)] {
        if image.width() > width || image.height() > height {
            image = image.thumbnail(width, height);
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
            .encode_image(&image.to_rgb8())
            .ok()?;
        if jpeg.len() <= 300 * 1024 {
            return Some(STANDARD.encode(jpeg));
        }
    }
    None
}

pub fn screenshot(
    view: &WebView,
    done: impl FnOnce(Result<Screenshot, String>) + Send + 'static,
) -> windows::core::Result<()> {
    capture_png(view, move |result| {
        match result.and_then(|stream| read_png(&stream, 64 * 1024 * 1024)) {
            Ok(png) => {
                std::thread::spawn(move || {
                    let (bitmap, preview) = match decode_png(&png) {
                        Ok(image) => (clipboard_bitmap(&image).ok(), screenshot_preview(&image)),
                        Err(_) => (None, None),
                    };
                    done(Ok(Screenshot { png, bitmap, preview }));
                });
            }
            Err(error) => done(Err(error.to_string())),
        }
    })
}

fn decode_png(png: &[u8]) -> image::ImageResult<image::DynamicImage> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode()
}

fn clipboard_bitmap(image: &image::DynamicImage) -> image::ImageResult<Vec<u8>> {
    let rgb = image.to_rgb8();
    let mut bitmap = Vec::new();
    image::codecs::bmp::BmpEncoder::new(&mut bitmap).encode(
        &rgb, rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8,
    )?;
    // CF_DIB carries the bitmap info and pixels without the 14-byte file header.
    bitmap.drain(..14);
    Ok(bitmap)
}

fn screenshot_preview(image: &image::DynamicImage) -> Option<Preview> {
    let image = image.thumbnail(1440, 1080);
    let mut jpeg = Vec::new();
    let thumbnail = image.thumbnail(640, 480);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 87)
        .encode_image(&thumbnail)
        .ok()?;
    let size = [image.width(), image.height()];
    let mut bgra = image.into_rgba8().into_raw();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Some(Preview { size, bgra, image: format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)) })
}

#[derive(Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Drop for Cancellation {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct EncodeJob {
    png: Vec<u8>,
    cancelled: Option<Arc<AtomicBool>>,
    done: Box<dyn FnOnce(Option<String>) + Send>,
}

fn is_cancelled(flag: Option<&Arc<AtomicBool>>) -> bool {
    flag.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

pub struct ThumbnailEncoder(SyncSender<EncodeJob>);

impl ThumbnailEncoder {
    pub fn new() -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::sync_channel::<EncodeJob>(8);
        let receiver = Arc::new(Mutex::new(receiver));
        for index in 0..2 {
            let receiver = receiver.clone();
            std::thread::Builder::new()
                .name(format!("rove-thumbnail-{index}"))
                .spawn(move || loop {
                    let job = receiver.lock().unwrap().recv();
                    let Ok(job) = job else { break };
                    if is_cancelled(job.cancelled.as_ref()) {
                        continue;
                    }
                    let image = small_jpeg(&job.png);
                    if !is_cancelled(job.cancelled.as_ref()) {
                        (job.done)(image);
                    }
                })?;
        }
        Ok(Self(sender))
    }

    /// Keep the COM stream on the window thread and hand only PNG bytes to the encoder.
    pub fn capture(
        &self,
        view: &WebView,
        cancellation: Option<&Cancellation>,
        done: impl FnOnce(Option<String>) + Send + 'static,
    ) -> windows::core::Result<()> {
        let sender = self.0.clone();
        let cancelled = cancellation.map(|token| token.0.clone());
        capture_png(view, move |result| {
            if is_cancelled(cancelled.as_ref()) {
                return;
            }
            let Ok(png) = result.and_then(|stream| bytes(&stream)) else {
                done(None);
                return;
            };
            let job = EncodeJob {
                png,
                cancelled,
                done: Box::new(done),
            };
            // A burst must neither block the window thread nor queue unlimited full-size PNGs.
            if let Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) =
                sender.try_send(job)
            {
                (job.done)(None);
            }
        })
    }
}

/// Decode only bounded raster files from the host's completed downloads.
pub fn download_thumbnail(path: &str) -> Option<String> {
    let path = std::path::Path::new(path);
    let format = image::ImageFormat::from_path(path).ok()?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::with_format(std::io::BufReader::new(file), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    thumbnail_url(reader.decode().ok()?.thumbnail(256, 256))
}

fn small_jpeg(png: &[u8]) -> Option<String> {
    thumbnail_url(decode_png(png).ok()?.thumbnail(480, 320))
}

fn thumbnail_url(image: image::DynamicImage) -> Option<String> {
    let image = image.into_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 75)
        .encode_image(&image)
        .ok()?;
    (jpeg.len() <= 160 * 1024).then(|| format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agent_image_is_bounded_raw_base64_jpeg() {
        for (size, expected) in [((1600, 900), (1280, 720)), ((320, 240), (320, 240))] {
            let source = image::RgbImage::from_pixel(size.0, size.1, image::Rgb([22, 34, 56]));
            let mut png = std::io::Cursor::new(Vec::new());
            source.write_to(&mut png, image::ImageFormat::Png).unwrap();
            let jpeg = STANDARD.decode(agent_jpeg(png.get_ref()).unwrap()).unwrap();
            assert!(jpeg.len() <= 300 * 1024);
            let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
            assert_eq!((decoded.width(), decoded.height()), expected);
        }
        assert!(agent_jpeg(b"invalid screenshot").is_none());
    }

    #[test]
    fn thumbnail_is_a_real_bounded_image() {
        let source = image::RgbImage::from_pixel(1600, 900, image::Rgb([222, 32, 40]));
        let mut png = std::io::Cursor::new(Vec::new());
        source.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let url = small_jpeg(png.get_ref()).unwrap();
        let bytes = STANDARD
            .decode(url.strip_prefix("data:image/jpeg;base64,").unwrap())
            .unwrap();
        let image = image::load_from_memory(&bytes).unwrap();
        assert_eq!((image.width(), image.height()), (480, 270));
        assert!(url.len() < 220 * 1024);
        assert!(small_jpeg(b"invalid screenshot").is_none());
    }
}
