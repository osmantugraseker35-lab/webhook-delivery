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
