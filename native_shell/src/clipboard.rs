//! Optional clipboard URL watch. Windows only; other targets stay empty.

const MAX_CLIPBOARD_UTF16_UNITS: usize = 32_768;

/// Filters clipboard URLs for automatic background clipboard monitoring.
/// Keeps FTP/SFTP and playlist links, and HTTP(S) URLs whose path
/// ends in a recognized downloadable file extension while ignoring normal web
/// pages (`.html`, `.php`, `.aspx`, bare paths, etc.).
pub fn download_urls(text: &str) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut urls = Vec::new();
    for raw in text.split(|ch: char| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'')) {
        let line = raw.trim_matches(|ch: char| matches!(ch, '(' | ')' | ',' | ';' | '.' | '。'));
        if !crate::http_engine::remote_resource_url_allowed(line)
            || !is_auto_watch_download_url(line)
        {
            continue;
        }
        let key = line.to_string();
        if seen.insert(key) {
            urls.push(line.to_string());
        }
        if urls.len() >= 100 {
            break;
        }
    }
    urls
}

fn is_auto_watch_download_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("ftp://") || lower.starts_with("ftps://") || lower.starts_with("sftp://") {
        return true;
    }
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    let Some((_, after_scheme)) = lower.split_once("://") else {
        return false;
    };
    let Some(path_start) = after_scheme.find('/') else {
        return false;
    };
    let path_and_query = &after_scheme[path_start..];
    let path = path_and_query.split(['?', '#']).next().unwrap_or("");
    if path.is_empty() || path.ends_with('/') {
        return false;
    }
    let filename = path.rsplit('/').next().unwrap_or("");
    let Some((stem, ext)) = filename.rsplit_once('.') else {
        return false;
    };
    if stem.is_empty() || ext.is_empty() {
        return false;
    }
    matches!(
        ext,
        // Playlists / streams / metalink
        "m3u8"
            | "mpd"
            | "m3u"
            | "meta4"
            | "metalink"
            // Video & audio
            | "mp4"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "m4v"
            | "ts"
            | "m2ts"
            | "flv"
            | "wmv"
            | "3gp"
            | "mpeg"
            | "mpg"
            | "rmvb"
            | "rm"
            | "vob"
            | "ogv"
            | "mp3"
            | "m4a"
            | "aac"
            | "flac"
            | "wav"
            | "ogg"
            | "oga"
            | "opus"
            | "wma"
            | "ac3"
            | "mka"
            | "aiff"
            | "ape"
            // Archives & disk images
            | "zip"
            | "7z"
            | "rar"
            | "tar"
            | "gz"
            | "tgz"
            | "bz2"
            | "tbz2"
            | "xz"
            | "txz"
            | "zst"
            | "lz"
            | "lzma"
            | "cab"
            | "iso"
            | "img"
            | "vhd"
            | "vhdx"
            | "wim"
            // Installers, packages & binaries
            | "exe"
            | "msi"
            | "msp"
            | "msix"
            | "msixbundle"
            | "appx"
            | "appxbundle"
            | "dmg"
            | "pkg"
            | "apk"
            | "xapk"
            | "ipa"
            | "deb"
            | "rpm"
            | "appimage"
            | "flatpak"
            | "snap"
            | "whl"
            | "jar"
            | "war"
            | "vsix"
            | "xpi"
            | "crx"
            | "nupkg"
            | "bin"
            | "dll"
            | "so"
            | "dylib"
            | "wasm"
            // Documents & ebooks
            | "pdf"
            | "epub"
            | "mobi"
            | "azw3"
            | "djvu"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
            | "rtf"
            | "csv"
            | "txt"
            | "md"
            | "chm"
            | "cbz"
            | "cbr"
            // Images
            | "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "avif"
            | "heic"
            | "heif"
            | "bmp"
            | "tiff"
            | "tif"
            | "ico"
            | "svg"
            | "psd"
            | "raw"
            | "cr2"
            | "nef"
            | "arw"
            | "dng"
            // Fonts / ML / data packages
            | "ttf"
            | "otf"
            | "woff"
            | "woff2"
            | "gguf"
            | "safetensors"
            | "onnx"
            | "ckpt"
            | "pt"
            | "pth"
            | "parquet"
            | "sqlite"
            | "db"
    )
}

fn nul_terminated_len(units: &[u16]) -> Option<usize> {
    units.iter().position(|unit| *unit == 0)
}

pub fn read_text() -> Option<String> {
    #[cfg(windows)]
    {
        windows_clipboard()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn write_files(paths: &[std::path::PathBuf]) -> Result<(), String> {
    wanguan_client::file_transfer::write_files(paths)
}

#[cfg(windows)]
fn windows_clipboard() -> Option<String> {
    // SAFETY: `OpenClipboard(0)` associates clipboard access with the current task; every
    // exit path below calls `CloseClipboard()`, and any `GlobalLock` on the `CF_UNICODETEXT`
    // (13) `HGLOBAL` is bounded by `GlobalSize(handle) / 2`, checked for `u16` alignment
    // and NUL termination before decoding, and paired with `GlobalUnlock(handle)`.
    unsafe {
        if OpenClipboard(0) == 0 {
            return None;
        }
        let marker = wanguan_client::file_transfer::copied_link_format();
        if marker != 0 && GetClipboardData(marker) != 0 {
            CloseClipboard();
            // Reset the watcher's previous text without offering our own copy.
            return Some(String::new());
        }
        let handle = GetClipboardData(13);
        if handle == 0 {
            CloseClipboard();
            return None;
        }
        let units =
            (GlobalSize(handle) / std::mem::size_of::<u16>()).min(MAX_CLIPBOARD_UTF16_UNITS);
        if units == 0 {
            CloseClipboard();
            return None;
        }
        let ptr = GlobalLock(handle) as *const u16;
        if ptr.is_null() || !ptr.is_aligned() {
            if !ptr.is_null() {
                GlobalUnlock(handle);
            }
            CloseClipboard();
            return None;
        }
        let slice = std::slice::from_raw_parts(ptr, units);
        let Some(len) = nul_terminated_len(slice) else {
            GlobalUnlock(handle);
            CloseClipboard();
            return None;
        };
        let text = String::from_utf16_lossy(&slice[..len]);
        GlobalUnlock(handle);
        CloseClipboard();
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }
}

#[cfg(windows)]
#[link(name = "user32")]
// SAFETY: Exact `user32` `stdcall` ABI declarations for Win32 clipboard functions
// (`HWND`/`HANDLE` are pointer-sized `isize`, `BOOL` is `i32`, `UINT` is `u32`).
unsafe extern "system" {
    fn OpenClipboard(owner: isize) -> i32;
    fn CloseClipboard() -> i32;
    fn GetClipboardData(format: u32) -> isize;
}

#[cfg(windows)]
#[link(name = "kernel32")]
// SAFETY: Exact `kernel32` `stdcall` ABI declarations for Win32 `HGLOBAL` memory management.
unsafe extern "system" {
    fn GlobalLock(handle: isize) -> *mut core::ffi::c_void;
    fn GlobalUnlock(handle: isize) -> i32;
    fn GlobalSize(handle: isize) -> usize;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_download_protocols_and_rejects_unsupported_schemes() {
        assert_eq!(
            download_urls("note\nhttps://cdn.test/a.bin\n"),
            ["https://cdn.test/a.bin"]
        );
        for input in [
            "magnet:?xt=urn:btih:abc",
            "not a url",
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
        ] {
            assert!(download_urls(input).is_empty(), "{input}");
        }
    }

    #[test]
    fn preserves_case_distinct_http_resources() {
        assert_eq!(
            download_urls(
                "https://cdn.test/Video.MP4 https://cdn.test/video.mp4 https://cdn.test/Video.MP4"
            ),
            vec![
                "https://cdn.test/Video.MP4".to_string(),
                "https://cdn.test/video.mp4".to_string(),
            ]
        );
    }

    #[test]
    fn bounded_clipboard_text_requires_nul_termination() {
        assert_eq!(nul_terminated_len(&[b'a' as u16, 0, b'b' as u16]), Some(1));
        assert_eq!(nul_terminated_len(&[b'a' as u16, b'b' as u16]), None);
    }

    #[test]
    fn download_urls_filters_web_pages_and_keeps_downloadable_resources() {
        let sample = "\
            https://example.com/\n\
            https://example.com\n\
            https://site.test/article/123\n\
            https://site.test/page.html\n\
            https://site.test/index.htm\n\
            https://site.test/view.php?file=movie.mp4\n\
            https://site.test/legacy.asp\n\
            https://site.test/legacy.aspx\n\
            https://site.test/portal.jsp\n\
            https://my.zip\n\
            javascript:alert(1)\n\
            file:///C:/a.zip\n\
            https://cdn.test/live/master.m3u8?token=abc\n\
            https://cdn.test/stream/manifest.mpd\n\
            https://cdn.test/list.m3u\n\
            https://cdn.test/archive.tar.gz\n\
            https://cdn.test/setup.EXE\n\
            https://cdn.test/video.MP4#t=10\n\
            https://cdn.test/book.pdf\n\
            https://cdn.test/photo.png\n\
            https://cdn.test/firmware.bin\n\
            ftp://mirror.test/pub/file\n\
            ftps://mirror.test/pub/file\n\
            sftp://mirror.test/pub/file\n";
        let matched = download_urls(sample);
        assert_eq!(
            matched,
            vec![
                "https://cdn.test/live/master.m3u8?token=abc",
                "https://cdn.test/stream/manifest.mpd",
                "https://cdn.test/list.m3u",
                "https://cdn.test/archive.tar.gz",
                "https://cdn.test/setup.EXE",
                "https://cdn.test/video.MP4#t=10",
                "https://cdn.test/book.pdf",
                "https://cdn.test/photo.png",
                "https://cdn.test/firmware.bin",
                "ftp://mirror.test/pub/file",
                "ftps://mirror.test/pub/file",
                "sftp://mirror.test/pub/file",
            ]
        );
    }
}
