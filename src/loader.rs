//! Network previews, image loading, and the native image-file picker.
//!
//! Everything here runs inside iced tasks; no iced state is touched directly.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::Client;

use crate::core::bookmark::{Bookmark, Kind, PreviewData};

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) bkmrk/0.1 Safari/537.36";
const MAX_HTML_BYTES: usize = 4 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 24 * 1024 * 1024;
const MAX_IMAGE_EDGE: u32 = 640;
const MAX_DECODE_EDGE: u32 = 16_384;
const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;
const BLUR_MAX_EDGE: u32 = 180;

/// A decoded image ready for iced, with its original dimensions for captions.
#[derive(Debug, Clone)]
pub struct LoadedImage {
    /// Texture handle passed to the image widget.
    pub handle: iced::widget::image::Handle,
    /// Small, heavily blurred copy used to veil restricted cards.
    pub blurred: iced::widget::image::Handle,
    /// Original image width in pixels.
    pub width: u32,
    /// Original image height in pixels.
    pub height: u32,
}

/// Fetch richer metadata for a freshly saved link.
pub async fn fetch_preview(bookmark: &Bookmark) -> Result<PreviewData, String> {
    match bookmark.kind {
        Kind::Tweet => fetch_tweet_preview(bookmark).await,
        _ => fetch_page_preview(bookmark).await,
    }
}

async fn fetch_tweet_preview(bookmark: &Bookmark) -> Result<PreviewData, String> {
    let status_id = crate::core::classify::tweet_status_id(&bookmark.url)
        .ok_or_else(|| String::from("That X link doesn't contain a post id."))?;
    let endpoint = format!("https://api.fxtwitter.com/2/thread/{status_id}");

    let fx_error = match fetch_fxtwitter(&endpoint).await {
        Ok(preview) => return Ok(preview),
        Err(error) => error,
    };
    tracing::warn!(
        url = %bookmark.url,
        error = %fx_error,
        "FxTwitter preview failed; falling back to page HTML"
    );

    match fetch_page_preview(bookmark).await {
        Ok(preview) if tweet_page_preview_is_useful(&preview) => Ok(preview),
        Ok(_) => Err(format!(
            "{fx_error} The X page did not include usable preview metadata."
        )),
        Err(page_error) => Err(format!("{fx_error} {page_error}")),
    }
}

/// X serves logged-out requests a JavaScript shell whose only metadata is
/// `<title>X</title>`. Do not treat that empty shell as a finished preview.
fn tweet_page_preview_is_useful(preview: &PreviewData) -> bool {
    if preview.image_url.is_some()
        || preview.description.is_some()
        || preview.author.is_some()
        || preview.handle.is_some()
        || preview.site.is_some()
        || preview.published_at.is_some()
        || preview.meta.is_some()
        || preview.stats.is_some()
    {
        return true;
    }
    preview.title.as_deref().is_some_and(|title| {
        let title = title.trim();
        !title.is_empty()
            && !title.eq_ignore_ascii_case("x")
            && !title.eq_ignore_ascii_case("twitter")
    })
}

async fn fetch_fxtwitter(endpoint: &str) -> Result<PreviewData, String> {
    let response = client()?
        .get(endpoint)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(describe_request_error)?;
    if !response.status().is_success() {
        return Err(format!(
            "FxTwitter answered with HTTP {}.",
            response.status().as_u16()
        ));
    }
    let bytes = read_body_limited(
        response,
        MAX_HTML_BYTES,
        "The X preview response is too large.",
    )
    .await?;
    let body = String::from_utf8_lossy(&bytes);
    crate::core::preview::parse_tweet_json(&body)
}

async fn fetch_page_preview(bookmark: &Bookmark) -> Result<PreviewData, String> {
    let response = client()?
        .get(&bookmark.url)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .await
        .map_err(describe_request_error)?;

    if !response.status().is_success() {
        return Err(format!(
            "The site answered with HTTP {}.",
            response.status().as_u16()
        ));
    }

    let bytes = read_body_limited(
        response,
        MAX_HTML_BYTES,
        "That page is too large for a preview.",
    )
    .await?;
    if bytes.is_empty() {
        return Err(String::from("The site returned an empty page."));
    }
    let html = String::from_utf8_lossy(&bytes);
    let preview = crate::core::preview::parse_page_preview(&html, &bookmark.url);

    if let Some(title) = &preview.title {
        let lower = title.to_lowercase();
        if lower.contains("browser verification")
            || lower.contains("checking your browser")
            || lower.contains("just a moment")
            || lower.contains("attention required")
        {
            return Err(String::from("The site blocked the preview request."));
        }
    }

    if preview.is_empty() {
        Err(String::from("No preview metadata was found on that page."))
    } else {
        Ok(preview)
    }
}

/// A decoded bookmark image together with the cache filename that produced it.
#[derive(Debug, Clone)]
pub struct LoadedBookmarkImage {
    /// Texture data ready for the card.
    pub image: LoadedImage,
    /// Content-addressed cache filename for remote previews.
    pub preview_hash: Option<String>,
}

/// Load a bookmark's local or remote image into an iced texture, using the
/// non-synced cache before going to the network.
pub async fn load_image(
    bookmark: &Bookmark,
    library_root: &Path,
    cache_dir: &Path,
    allow_network: bool,
) -> Result<LoadedBookmarkImage, String> {
    if let Some(local) = &bookmark.local_image {
        let path = crate::storage::resolve_local_media(library_root, local).ok_or_else(|| {
            String::from("That local image path isn't inside the library media folder.")
        })?;
        let image = decode_blocking(move || load_local_image(&path)).await?;
        return Ok(LoadedBookmarkImage {
            image,
            preview_hash: None,
        });
    }

    if let Some(hash_name) = bookmark.preview_hash.as_deref()
        && let Some(path) = crate::storage::resolve_cache_file(cache_dir, hash_name)
    {
        let image = decode_blocking(move || {
            if !path.exists() {
                return Ok(None);
            }
            match load_local_image(&path) {
                Ok(image) => Ok(Some(image)),
                Err(_) => {
                    let _ = std::fs::remove_file(&path);
                    Ok(None)
                }
            }
        })
        .await?;
        if let Some(image) = image {
            return Ok(LoadedBookmarkImage {
                image,
                preview_hash: Some(hash_name.to_string()),
            });
        }
    }

    if !allow_network {
        return Err(String::from(
            "Preview image is not cached and automatic previews are off.",
        ));
    }

    let url = bookmark
        .image_url
        .as_deref()
        .ok_or_else(|| String::from("This bookmark has no image to load."))?;

    let response = client()?
        .get(url)
        .header(
            "Accept",
            "image/webp,image/png,image/jpeg,image/gif,image/*;q=0.8",
        )
        .send()
        .await
        .map_err(describe_request_error)?;

    if !response.status().is_success() {
        return Err(format!(
            "The image server answered with HTTP {}.",
            response.status().as_u16()
        ));
    }
    let bytes = read_body_limited(
        response,
        MAX_IMAGE_BYTES,
        "That image is too large to preview.",
    )
    .await?;

    let cache_dir = cache_dir.to_path_buf();
    let (image, preview_hash) = decode_blocking(move || {
        let image = decode_and_resize(&bytes)?;
        let preview_hash = crate::storage::store_cache_image(&cache_dir, &bytes)
            .map_err(|error| format!("Couldn't cache the preview image: {error}"))?;
        Ok((image, preview_hash))
    })
    .await?;
    Ok(LoadedBookmarkImage {
        image,
        preview_hash: Some(preview_hash),
    })
}

type DecodeJob = Box<dyn FnOnce() + Send + 'static>;

/// Serialize image file reads, decodes, and resizes on one long-lived worker
/// thread. Running these jobs on the shared blocking pool spreads large
/// transient decode buffers across several allocator arenas; each arena then
/// keeps its peak committed for the lifetime of the process. One worker
/// bounds the peak and lets each decode reuse that buffer space.
async fn decode_blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let sender = decode_worker()?;
    let (result_sender, result_receiver) = tokio::sync::oneshot::channel();
    let job: DecodeJob = Box::new(move || {
        let result = catch_unwind(AssertUnwindSafe(work))
            .unwrap_or_else(|_| Err(String::from("Image decoding failed unexpectedly.")));
        let _ = result_sender.send(result);
    });
    sender
        .lock()
        .map_err(|_| String::from("The image decoder is unavailable."))?
        .send(job)
        .map_err(|_| String::from("The image decoder stopped unexpectedly."))?;
    result_receiver
        .await
        .map_err(|_| String::from("The image decoder stopped unexpectedly."))?
}

fn decode_worker() -> Result<&'static Mutex<Sender<DecodeJob>>, String> {
    static WORKER: OnceLock<Result<Mutex<Sender<DecodeJob>>, String>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<DecodeJob>();
            std::thread::Builder::new()
                .name(String::from("bkmrk-image-decode"))
                .spawn(move || {
                    while let Ok(job) = receiver.recv() {
                        job();
                    }
                })
                .map(|_| Mutex::new(sender))
                .map_err(|error| format!("Couldn't start the image decoder: {error}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn load_local_image(path: &Path) -> Result<LoadedImage, String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("Couldn't read the local image: {error}"))?;
    if metadata.len() > crate::storage::MAX_LOCAL_IMAGE_BYTES {
        return Err(String::from("That local image is larger than 64 MiB."));
    }
    let bytes =
        std::fs::read(path).map_err(|error| format!("Couldn't read the local image: {error}"))?;
    if bytes.len() as u64 > crate::storage::MAX_LOCAL_IMAGE_BYTES {
        return Err(String::from("That local image is larger than 64 MiB."));
    }
    decode_and_resize(&bytes)
}

fn decode_and_resize(bytes: &[u8]) -> Result<LoadedImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| String::from("That image format couldn't be decoded."))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_EDGE);
    limits.max_image_height = Some(MAX_DECODE_EDGE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|error| match error {
        image::ImageError::Limits(_) => String::from("That image is too large to decode."),
        _ => String::from("That image format couldn't be decoded."),
    })?;
    let width = decoded.width();
    let height = decoded.height();

    if width == 0 || height == 0 {
        return Err(String::from("That image has no pixels."));
    }

    let rgba = if width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
        let resized = decoded.resize(
            MAX_IMAGE_EDGE,
            MAX_IMAGE_EDGE,
            image::imageops::FilterType::Lanczos3,
        );
        drop(decoded);
        resized.into_rgba8()
    } else {
        decoded.into_rgba8()
    };
    let (texture_width, texture_height) = rgba.dimensions();
    let blurred = blur_handle(&rgba);
    let handle =
        iced::widget::image::Handle::from_rgba(texture_width, texture_height, rgba.into_raw());

    Ok(LoadedImage {
        handle,
        blurred,
        width,
        height,
    })
}

fn blur_handle(source: &image::RgbaImage) -> iced::widget::image::Handle {
    let (width, height) = source.dimensions();
    let scale = (BLUR_MAX_EDGE as f32 / width.max(height) as f32).min(1.0);
    let blur_width = ((width as f32 * scale).round() as u32).max(1);
    let blur_height = ((height as f32 * scale).round() as u32).max(1);
    let small = image::imageops::resize(
        source,
        blur_width,
        blur_height,
        image::imageops::FilterType::Triangle,
    );
    let blurred = image::imageops::fast_blur(&small, 9.0);

    iced::widget::image::Handle::from_rgba(blurred.width(), blurred.height(), blurred.into_raw())
}

#[cfg(feature = "debug")]
pub(crate) fn debug_handle_info(handle: &iced::widget::image::Handle) -> String {
    use iced::widget::image::Handle;

    match handle {
        Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } => format!(
            "Rgba {width}x{height} pixels={} w*h*4={}",
            pixels.len(),
            (*width as usize) * (*height as usize) * 4
        ),
        Handle::Path(_, path) => format!("Path {path:?}"),
        Handle::Bytes(_, bytes) => format!("Bytes encoded={} bytes", bytes.len()),
    }
}

pub(crate) fn handle_pixel_bytes(handle: &iced::widget::image::Handle) -> usize {
    use iced::widget::image::Handle;

    match handle {
        Handle::Rgba { width, height, .. } => (*width as usize) * (*height as usize) * 4,
        Handle::Bytes(_, bytes) => bytes.len(),
        Handle::Path(_, _) => 0,
    }
}

/// Ask the desktop for an image file.
pub async fn pick_image_file() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Add an image to your library")
        .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
        .pick_file()
        .await
        .map(|handle| handle.path().to_path_buf())
}

/// Ask the desktop where to save a portable library archive.
pub async fn pick_export_destination() -> Option<PathBuf> {
    let file_name = format!("bkmrk-export-{}.zip", chrono::Utc::now().format("%Y-%m-%d"));
    rfd::AsyncFileDialog::new()
        .set_title("Export bkmrk library")
        .set_file_name(file_name)
        .add_filter("bkmrk export archive", &["zip"])
        .save_file()
        .await
        .map(|handle| handle.path().to_path_buf())
}

/// Ask the desktop for a Netscape bookmark HTML export to import.
pub async fn pick_bookmark_import_file() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Import browser bookmarks")
        .add_filter("Bookmark HTML export", &["html", "htm"])
        .pick_file()
        .await
        .map(|handle| handle.path().to_path_buf())
}

/// Ask the desktop for a bkmrk export archive to import.
pub async fn pick_library_import_file() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Import bkmrk archive")
        .add_filter("bkmrk export archive", &["zip"])
        .pick_file()
        .await
        .map(|handle| handle.path().to_path_buf())
}

/// Ask the desktop for a library folder.
pub async fn pick_library_folder() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Choose a bkmrk library folder")
        .pick_folder()
        .await
        .map(|handle| handle.path().to_path_buf())
}

async fn read_body_limited(
    response: reqwest::Response,
    limit: usize,
    too_large_message: &str,
) -> Result<Vec<u8>, String> {
    if let Some(length) = response.content_length()
        && length > limit as u64
    {
        return Err(too_large_message.to_string());
    }
    let mut stream = response.bytes_stream();
    let mut body = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(describe_request_error)?;
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(too_large_message.to_string());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Whether the shared HTTP client could be built without panicking.
pub fn network_status() -> Result<(), String> {
    client().map(|_| ())
}

fn client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(8))
                .user_agent(USER_AGENT)
                .build()
                .map_err(|error| format!("Couldn't set up the HTTP client: {error}"))
        })
        .as_ref()
        .map_err(|error| error.to_string())
}

fn describe_request_error(error: reqwest::Error) -> String {
    let message = if error.is_timeout() {
        String::from("The preview request timed out.")
    } else if error.is_connect() {
        String::from("Couldn't reach that site.")
    } else {
        format!("Preview request failed: {error}")
    };
    tracing::warn!(error = %error, message = %message, "preview request failed");
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::store::Library;

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn empty_x_page_shell_is_not_a_useful_fallback() {
        let shell = crate::core::preview::parse_page_preview(
            "<!doctype html><html><head><title>X</title></head><body></body></html>",
            "https://x.com/jakada_ani/status/2137280167672504497",
        );
        assert!(!tweet_page_preview_is_useful(&shell));

        let titled = crate::core::preview::parse_page_preview(
            "<html><head><title>Jakada on X</title></head></html>",
            "https://x.com/jakada_ani/status/2137280167672504497",
        );
        assert!(tweet_page_preview_is_useful(&titled));

        let with_image = crate::core::preview::parse_page_preview(
            r#"<html><head><title>X</title><meta property="og:image" content="https://pbs.twimg.com/amplify_video_thumb/1.jpg"></head></html>"#,
            "https://x.com/jakada_ani/status/2137280167672504497",
        );
        assert!(tweet_page_preview_is_useful(&with_image));
    }

    #[test]
    fn offline_loading_uses_local_media_and_cached_previews() {
        let dir = tempfile::tempdir().unwrap();
        let library_root = dir.path().join("library");
        let cache_dir = dir.path().join("cache");
        std::fs::create_dir_all(library_root.join("media")).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();
        let png = include_bytes!("../assets/seed/kyoto-dusk.png");
        std::fs::write(library_root.join("media/local.png"), png).unwrap();
        std::fs::write(cache_dir.join("cached.png"), png).unwrap();

        let mut library = Library::new();
        let local = library.add_local_image("media/local.png", "local.png");
        let cached = library
            .add_url("https://images.example.com/photo.png")
            .unwrap();
        library.set_preview_hash(cached.id, "cached.png");
        let remote = library
            .add_url("https://images.example.com/uncached.png")
            .unwrap();

        let local_loaded = block_on(load_image(&local, &library_root, &cache_dir, false))
            .expect("local image should load offline");
        assert!(local_loaded.image.width > 0);
        assert_eq!(local_loaded.preview_hash, None);

        let cached_loaded = block_on(load_image(
            library.find(cached.id).unwrap(),
            &library_root,
            &cache_dir,
            false,
        ))
        .expect("cached preview should load offline");
        assert_eq!(cached_loaded.preview_hash.as_deref(), Some("cached.png"));

        let remote_error = block_on(load_image(
            library.find(remote.id).unwrap(),
            &library_root,
            &cache_dir,
            false,
        ))
        .expect_err("uncached remote image should not fetch offline");
        assert!(remote_error.contains("automatic previews are off"));
    }

    #[test]
    fn image_decodes_are_serialized_on_one_worker() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        block_on(async {
            let mut tasks = Vec::new();
            for _ in 0..4 {
                let active = Arc::clone(&active);
                let max_active = Arc::clone(&max_active);
                tasks.push(decode_blocking(move || {
                    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(current, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    active.fetch_sub(1, Ordering::SeqCst);
                    Ok::<(), String>(())
                }));
            }
            for result in futures_util::future::join_all(tasks).await {
                result.expect("decode job should finish");
            }
        });
        assert_eq!(max_active.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn decoded_card_textures_are_capped_but_report_original_dimensions() {
        let png = include_bytes!("../assets/seed/kyoto-dusk.png");
        let loaded = decode_and_resize(png).expect("seed image decodes");
        assert_eq!((loaded.width, loaded.height), (1200, 800));

        match &loaded.handle {
            iced::widget::image::Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert!(*width <= MAX_IMAGE_EDGE);
                assert!(*height <= MAX_IMAGE_EDGE);
                assert!((*width).max(*height) == MAX_IMAGE_EDGE);
                assert_eq!(pixels.len(), (*width as usize) * (*height as usize) * 4);
            }
            other => panic!("expected RGBA handle, got {other:?}"),
        }

        match &loaded.blurred {
            iced::widget::image::Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert!((*width).max(*height) <= BLUR_MAX_EDGE);
                assert_eq!(pixels.len(), (*width as usize) * (*height as usize) * 4);
            }
            other => panic!("expected blurred RGBA handle, got {other:?}"),
        }
    }
}
