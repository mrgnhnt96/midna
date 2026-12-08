//! Reading and writing the clipboard without stalling the window.
//!
//! What another device copied (Universal Clipboard: "Copying from iPhone…") is fetched when an
//! app first asks for it, and `NSPasteboard` blocks the asking thread until it arrives, which
//! can take seconds. GPUI reads on the main thread, so ⌘V froze the whole app and the keys
//! typed meanwhile all landed at once. Here the read runs off the main thread, and paste reads
//! the clipboard once per ⌘V rather than once per question it asks of it.
//!
//! `NSPasteboard` isn't safe to use from two threads at once: a read on a background thread
//! while another read or a copy touched it crashed the app (a freed object released again when
//! the read's autorelease pool drained). So every read and write here goes to one clipboard
//! thread, one at a time, in the order they were asked for. Paste waits for as long as the
//! clipboard takes; the person cancels it, never a timer.

use gpui_kit::{App, ClipboardItem, Task};
use std::time::Duration;

/// A paste's placeholder waits this long to show, so a paste from this Mac doesn't flash it.
pub const SHOW_AFTER: Duration = Duration::from_millis(150);
/// From here the placeholder counts the seconds, so a slow copy doesn't look stuck.
pub const SLOW: Duration = Duration::from_secs(2);
/// The few reads that still wait on the main thread (`read_now`) give up after this long.
#[cfg(all(target_os = "macos", not(test)))]
const READ_NOW_LIMIT: Duration = Duration::from_secs(3);

/// The clipboard's contents, read off the main thread: files (with their names as text), else
/// text, else an image, as `cx.read_from_clipboard()` gives them.
pub fn read(cx: &App) -> Task<Option<ClipboardItem>> {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let rx = queued_read();
        // Waits on a background thread; the clipboard thread is free for the next one.
        cx.background_executor().spawn(async move { rx.recv().ok().flatten() })
    }
    // Tests use GPUI's own clipboard.
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        Task::ready(cx.read_from_clipboard())
    }
}

/// The clipboard now, for the few places that must know at once (an image ⌘V decides whether
/// it's theirs). Waits on the main thread, at most `READ_NOW_LIMIT`, behind any read before it.
pub fn read_now(cx: &App) -> Option<ClipboardItem> {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let _ = cx;
        let rx = queued_read();
        match rx.recv_timeout(READ_NOW_LIMIT) {
            Ok(item) => item,
            Err(_) => {
                crate::lifecycle::log("clipboard: gave up waiting for a read on the main thread");
                None
            }
        }
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        cx.read_from_clipboard()
    }
}

/// Copy `text`. Goes after any read or write already asked for, so a paste right after it
/// gets it.
pub fn write_text(cx: &App, text: String) {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let _ = cx;
        thread::run(move || mac::write_text(&text));
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

/// A read queued on the clipboard thread; its result arrives on the channel.
#[cfg(all(target_os = "macos", not(test)))]
fn queued_read() -> std::sync::mpsc::Receiver<Option<ClipboardItem>> {
    // Dev: `MIDNA_DEBUG_SLOW_PASTE=<ms>` makes every read that slow, as another device's can be.
    let slow = crate::dev::var("MIDNA_DEBUG_SLOW_PASTE").ok().and_then(|v| v.parse().ok()).map(Duration::from_millis);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let asked = std::time::Instant::now();
    thread::run(move || {
        if let Some(d) = slow {
            std::thread::sleep(d);
        }
        let item = mac::read();
        let took = asked.elapsed();
        if took >= SLOW {
            crate::lifecycle::log(&format!("clipboard: read took {:.1}s", took.as_secs_f32()));
        }
        let _ = tx.send(item);
    });
    rx
}

/// The one thread that touches `NSPasteboard`.
#[cfg(all(target_os = "macos", not(test)))]
mod thread {
    use std::sync::OnceLock;
    use std::sync::mpsc::{Sender, channel};

    type Job = Box<dyn FnOnce() + Send>;

    static JOBS: OnceLock<Sender<Job>> = OnceLock::new();

    /// Run `job` on the clipboard thread, after every job before it.
    pub fn run(job: impl FnOnce() + Send + 'static) {
        let jobs = JOBS.get_or_init(|| {
            let (tx, rx) = channel::<Job>();
            std::thread::Builder::new()
                .name("midna-clipboard".into())
                .spawn(move || {
                    for job in rx {
                        objc2::rc::autoreleasepool(|_| job());
                    }
                })
                .expect("start the clipboard thread");
            tx
        });
        let _ = jobs.send(Box::new(job));
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod mac {
    use gpui_kit::{ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Image, ImageFormat};
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypeString};
    use objc2_foundation::{NSString, NSURL};
    use std::path::PathBuf;

    /// Image types in GPUI's order (most likely pasted first), by pasteboard type.
    const IMAGES: [(ImageFormat, &str); 8] = [
        (ImageFormat::Png, "public.png"),
        (ImageFormat::Jpeg, "public.jpeg"),
        (ImageFormat::Webp, "org.webmproject.webp"),
        (ImageFormat::Gif, "com.compuserve.gif"),
        (ImageFormat::Svg, "public.svg-image"),
        (ImageFormat::Bmp, "com.microsoft.bmp"),
        (ImageFormat::Tiff, "public.tiff"),
        (ImageFormat::Ico, "com.microsoft.ico"),
    ];

    pub fn write_text(text: &str) {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        pb.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    }

    pub fn read() -> Option<ClipboardItem> {
        let pb = NSPasteboard::generalPasteboard();
        let types: Vec<String> = pb.types().map(|t| t.iter().map(|s| s.to_string()).collect()).unwrap_or_default();
        let has = |t: &str| types.iter().any(|x| x == t);
        let text = || unsafe { pb.stringForType(NSPasteboardTypeString) }.map(|s| ClipboardEntry::String(ClipboardString::new(s.to_string())));

        // Copied files: one file URL per pasteboard item.
        if has(&unsafe { NSPasteboardTypeFileURL }.to_string()) {
            let paths: Vec<PathBuf> = pb
                .pasteboardItems()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| unsafe { item.stringForType(NSPasteboardTypeFileURL) })
                        .filter_map(|s| NSURL::URLWithString(&s))
                        .filter_map(|u| u.path())
                        .map(|p| PathBuf::from(p.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            if !paths.is_empty() {
                let mut entries = vec![ClipboardEntry::ExternalPaths(ExternalPaths(paths.into()))];
                entries.extend(text());
                return Some(ClipboardItem { entries });
            }
        }
        if has(&unsafe { NSPasteboardTypeString }.to_string()) {
            if let Some(t) = text() {
                return Some(ClipboardItem { entries: vec![t] });
            }
        }
        for (format, uti) in IMAGES {
            if !has(uti) {
                continue;
            }
            if let Some(data) = pb.dataForType(&NSString::from_str(uti)) {
                let bytes = data.to_vec();
                return Some(ClipboardItem { entries: vec![ClipboardEntry::Image(Image::from_bytes(format, bytes))] });
            }
        }
        None
    }
}
