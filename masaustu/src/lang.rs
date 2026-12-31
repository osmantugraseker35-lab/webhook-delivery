//! Pencerenin kendi yazıları. Her biri `[İngilizce, Türkçe]` olduğu için eksik çeviri derlenmez.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

static TURKISH: AtomicBool = AtomicBool::new(false);
const FILE: &str = "dil.txt";

pub const TITLE: [&str; 2] = ["Webhook Delivery", "kanca"];
pub const WEBVIEW2: [&str; 2] = [
    "This program needs Microsoft Edge WebView2. Windows 11 has it, on Windows 10 install it from \
     https://go.microsoft.com/fwlink/p/?LinkId=2124703",
    "Bu program Microsoft Edge WebView2 ister. Windows 11'de hazır gelir, Windows 10'da \
     https://go.microsoft.com/fwlink/p/?LinkId=2124703 adresinden kurulabilir.",
];
pub const BUSY: [&str; 2] = [
    "The program may not have fully closed yet. Try again in a few seconds.",
    "Program arka planda tam kapanmamış olabilir. Birkaç saniye sonra yeniden deneyin.",
];
pub const UNEXPECTED: [&str; 2] = ["Something unexpected went wrong.", "Beklenmeyen bir sorun çıktı."];
pub const NO_WINDOW: [&str; 2] = ["The window could not be opened.", "Pencere açılamadı."];
pub const DETAIL: [&str; 2] = ["Detail", "Ayrıntı"];
pub const STARTING: [&str; 2] = ["Starting the server…", "Sunucu başlatılıyor…"];
pub const STOPPED: [&str; 2] = ["The server stopped", "Sunucu durdu"];
pub const STOPPED_NOTE: [&str; 2] = [
    "The panel is not running and events are not accepted. Saved records stay on disk.",
    "Panel şu an çalışmıyor, olaylar da kabul edilmiyor. Kayıtlı olanlar diskte duruyor.",
];
pub const RESTART: [&str; 2] = ["Restart", "Yeniden başlat"];
pub const CRASH: [&str; 2] = ["Something unexpected went wrong.", "Beklenmeyen bir hata oldu."];

pub fn code() -> &'static str {
    if TURKISH.load(Ordering::Relaxed) { "tr" } else { "en" }
}

pub fn t(text: [&'static str; 2]) -> &'static str {
    text[usize::from(TURKISH.load(Ordering::Relaxed))]
}

/// Panelde seçilen dil; seçilmediyse İngilizce.
pub fn load(data: &Path) {
    TURKISH.store(std::fs::read_to_string(data.join(FILE)).is_ok_and(|code| code == "tr"), Ordering::Relaxed);
}

/// Sayfadan gelen ileti; "tr" ve "en" dışındakiler yok sayılır.
pub fn choose(data: &Path, code: &str) {
    if matches!(code, "tr" | "en") {
        TURKISH.store(code == "tr", Ordering::Relaxed);
        let _ = std::fs::write(data.join(FILE), code);
    }
}

/// Sunucunun bilinen hataları: iletideki ayırt edici parça ve İngilizcesi. Ardından gelen ayrıntı korunur.
const SERVER_ERRORS: [(&str, &str); 8] = [
    ("anahtar yanlış ya da veri bozulmuş", "The records cannot be opened with this key: wrong key or damaged data."),
    ("anahtarı bulunamadı", "The database is encrypted but its key was not found. If the key is lost, the records cannot be opened."),
    ("bir kanca anahtarı değil", "The key file is not a valid key."),
    ("eski sürüm bir kanca kullanıyor", "An older version is using the database. Close it first."),
    ("veritabanı: ", "Database error: "),
    ("dosya: ", "File error: "),
    ("http sunucusu durdu", "The HTTP server stopped."),
    ("dağıtıcı durdu", "The delivery worker stopped."),
];

/// "Sunucu durdu" ekranındaki ayrıntı. Tanınmayan ileti olduğu gibi kalır.
pub fn detail(error: &str) -> String {
    if TURKISH.load(Ordering::Relaxed) {
        return error.into();
    }
    for (turkish, english) in SERVER_ERRORS {
        if let Some((_, rest)) = error.split_once(turkish) {
            // Yalnızca öneklerin ardındaki ayrıntı (SQLite ve işletim sistemi iletisi) gösterilir.
            return if english.ends_with(' ') { format!("{english}{rest}") } else { english.into() };
        }
    }
    error.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinen_hata_ingilizce_gosterilir() {
        let sources = concat!(
            include_str!("../../src/db.rs"),
            include_str!("../../src/vault.rs"),
            include_str!("../../src/lib.rs"),
            include_str!("../../src/error.rs")
        );
        for (turkish, english) in SERVER_ERRORS {
            assert!(sources.contains(turkish), "sunucuda artık yok: {turkish}");
            assert!(!english.contains(['ç', 'ğ', 'ı', 'ö', 'ş', 'ü']), "{english}");
        }
        assert_eq!(detail("veritabanı: file is not a database"), "Database error: file is not a database");
        assert_eq!(detail("something else"), "something else");
    }
}
