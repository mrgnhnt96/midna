//! Hand a URL, file or folder to whatever the system opens it with, or show a file in the file
//! manager. macOS call sites run `/usr/bin/open` themselves; this is what the other platforms
//! use instead (Windows: `ShellExecuteW` and Explorer; Linux: `xdg-open`, and the file manager over
//! D-Bus). [`pick`], the file picker, is for every platform.
#![cfg_attr(target_os = "macos", allow(dead_code))]

/// The system's file or folder picker: what was picked, or None. A picker that can't open says so in
/// a notification (Linux without a desktop portal has none), so the button isn't silently dead.
pub fn pick(options: gpui_kit::gpui::PathPromptOptions, cx: &gpui_kit::gpui::App) -> impl Future<Output = Option<Vec<std::path::PathBuf>>> + use<> {
    let answer = cx.prompt_for_paths(options);
    async move {
        match answer.await {
            Ok(Ok(paths)) => paths,
            Ok(Err(e)) => {
                eprintln!("midna-app: the file picker didn't open: {e:#}");
                let why = if cfg!(target_os = "linux") {
                    "Install xdg-desktop-portal and the backend for your desktop (such as xdg-desktop-portal-gtk), then sign in again."
                } else {
                    "Try again."
                };
                crate::notify::post_note("Couldn't open the file picker", why);
                None
            }
            Err(_) => None,
        }
    }
}

/// Open `target` (a URL or a path) with its default handler. Off the calling thread.
#[cfg(windows)]
pub fn open(target: &str) {
    let target = target.to_string();
    std::thread::spawn(move || shell_execute(&target));
}

#[cfg(windows)]
fn shell_execute(target: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (verb, file) = (wide("open"), wide(target));
    // SAFETY: NUL-terminated UTF-16 strings that outlive the call; no parent window.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    // ShellExecuteW returns a value > 32 on success.
    if r as usize <= 32 {
        eprintln!("midna-app: couldn't open {target} (ShellExecute {})", r as usize);
    }
}

/// Show `path` selected in Explorer.
#[cfg(windows)]
pub fn reveal(path: &str) {
    let path = path.replace('/', "\\");
    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{path}")).spawn();
}

#[cfg(target_os = "linux")]
pub fn open(target: &str) {
    let target = target.to_string();
    std::thread::spawn(move || xdg_open(&target));
}

/// Waits for `xdg-open`, which some desktops keep around as long as the program it started.
#[cfg(target_os = "linux")]
fn xdg_open(target: &str) {
    match std::process::Command::new("xdg-open").arg(target).stdin(std::process::Stdio::null()).status() {
        Ok(s) if s.success() => {}
        Ok(s) => eprintln!("midna-app: couldn't open {target} (xdg-open: {s})"),
        Err(e) => eprintln!("midna-app: couldn't open {target} (xdg-open: {e})"),
    }
}

/// Show `path` selected in the desktop's file manager; with none that can, open its folder.
#[cfg(target_os = "linux")]
pub fn reveal(path: &str) {
    let path = std::path::PathBuf::from(path);
    std::thread::spawn(move || {
        if let Err(e) = show_items(&path) {
            eprintln!("midna-app: no file manager to show {} in: {e}", path.display());
            xdg_open(&path.parent().unwrap_or(&path).to_string_lossy());
        }
    });
}

#[cfg(target_os = "linux")]
fn show_items(path: &std::path::Path) -> zbus::Result<()> {
    let bus = zbus::blocking::Connection::session()?;
    let uris = [midna_proto::freedesktop::file_uri(&path.to_string_lossy())];
    bus.call_method(Some("org.freedesktop.FileManager1"), "/org/freedesktop/FileManager1", Some("org.freedesktop.FileManager1"), "ShowItems", &(&uris[..], ""))?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn open(target: &str) {
    let _ = std::process::Command::new("/usr/bin/open").arg(target).stdin(std::process::Stdio::null()).spawn();
}

#[cfg(target_os = "macos")]
pub fn reveal(path: &str) {
    let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
}
