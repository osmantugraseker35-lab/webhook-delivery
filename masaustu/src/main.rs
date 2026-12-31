//! kanca'nın panelini kendi penceresinde açar; sunucu da bu sürecin içinde çalışır.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod lang;
mod net;
mod private;
// Güncelleme modülü başlatıcıyla ortaktır, burada hepsi kullanılmaz.
mod server;
#[allow(dead_code)]
mod update;

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::IconExtWindows;
use tao::window::{Icon, WindowBuilder};
use tokio::sync::oneshot;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, MessageBoxW};
use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebViewBuilder, WebViewBuilderExtWindows};

use net::wide;

const NAME: &str = "kanca";
/// WebView2 yalnızca 127.0.0.1'e gidebilsin. İlk parça wry'nin kendi varsayılanı.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,MediaRouter \
    --disable-background-networking --disable-component-update --disable-domain-reliability --disable-sync --no-pings \
    --disable-breakpad --no-proxy-server --host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"";
/// Mesaj sayfasındaki düğmenin gittiği adres; gezinme durdurulup sunucu yeniden açılır.
const RESTART: &str = "https://yeniden.invalid/";

enum Signal {
    Ready(u16),
    Stopped(Result<(), String>),
    Restart,
    Show,
    /// Panelde dil değişti.
    Language,
    /// Pencere kapanırken sayfa boşaltıldı.
    Unloaded,
}

fn main() {
    // Güncelleme, yeni dosyayı yerine koymadan önce açılıp açılmadığına böyle bakar.
    if std::env::args().any(|arg| arg == "--denetle") {
        return;
    }
    // İkinci açılış bu olayı işaretleyip çıkar, açık pencere öne gelir.
    let (show, second) = unsafe {
        let show = CreateEventW(std::ptr::null(), 0, 0, wide("osmantugraseker35-lab-goster-kanca").as_ptr());
        // Başlatıcı programın açık olduğunu bu addan anlar.
        CreateMutexW(std::ptr::null(), 0, wide("osmantugraseker35-lab-acik-kanca").as_ptr());
        (show as usize, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if second {
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(show as _);
        }
        return;
    }
    let exe = std::env::current_exe().ok();
    if let Err(error) = run(exe.clone(), show) {
        // Veri klasörü meşgulse sorun yeni sürümde değildir, eskisine dönülmez.
        if !busy(&error.to_string())
            && let Some(exe) = &exe
            && update::rollback(exe)
        {
            let _ = std::process::Command::new(exe).spawn();
            return;
        }
        message(&explain(&error.to_string()));
    }
}

/// WebView2, veri klasörü kapanmakta olan ya da başka ayarla açılmış bir süreçteyken bu hatayı verir.
fn busy(error: &str) -> bool {
    error.contains("0x8007139F")
}

fn explain(error: &str) -> String {
    let reason = if wry::webview_version().is_err() {
        lang::WEBVIEW2
    } else if busy(error) {
        lang::BUSY
    } else {
        lang::UNEXPECTED
    };
    format!("{}\n\n{}\n\n{}: {error}", lang::t(lang::NO_WINDOW), lang::t(reason), lang::t(lang::DETAIL))
}

fn run(exe: Option<PathBuf>, show: usize) -> Result<(), Box<dyn std::error::Error>> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA tanımlı değil")?;
    // Kayıtlar exe nereden açılırsa açılsın aynı yerde durur.
    let data = PathBuf::from(local).join("osmantugraseker35-lab").join(NAME);
    std::fs::create_dir_all(&data)?;
    private::lock(&data)?;
    lang::load(&data);
    if let Ok(log) = std::fs::File::create(data.join("kanca.log")) {
        tracing_subscriber::fmt().with_target(false).with_ansi(false).with_writer(Mutex::new(log)).init();
    }
    server::watch_panics();
    // Yalnızca bu süreçte ve pencerede durur: adrese, diske, günlüğe yazılmaz.
    let token = kanca::util::new_token();

    let event_loop = EventLoopBuilder::<Signal>::with_user_event().build();
    let origin = Arc::new(Mutex::new(None::<String>));
    let mut context = WebContext::new(Some(data.clone()));
    // Az önce kapanan ya da güncellenen program klasörü birkaç saniye tutabilir; bu sürede yeniden denenir.
    let mut attempt = 0;
    let (window, webview) = loop {
        let window = WindowBuilder::new()
            .with_title(lang::t(lang::TITLE))
            .with_window_icon(Icon::from_resource(1, None).ok())
            .with_inner_size(LogicalSize::new(1280.0, 820.0))
            .build(&event_loop)?;
        let (allowed, popups) = (origin.clone(), origin.clone());
        let restart = event_loop.create_proxy();
        let unloaded = event_loop.create_proxy();
        let built = WebViewBuilder::new_with_web_context(&mut context)
            .with_html(page(lang::t(lang::STARTING), None))
            .with_initialization_script(sign_in(&token))
            .with_ipc_handler({
                let data = data.clone();
                let proxy = event_loop.create_proxy();
                move |request| {
                    lang::choose(&data, request.body());
                    let _ = proxy.send_event(Signal::Language);
                }
            })
            .with_additional_browser_args(BROWSER_ARGS)
            // Form geçmişi uç nokta adreslerini diske düz metin yazardı.
            .with_general_autofill_enabled(false)
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, PageLoadEvent::Finished) && url == "about:blank" {
                    let _ = unloaded.send_event(Signal::Unloaded);
                }
            })
            .with_clipboard(true)
            .with_hotkeys_zoom(true)
            .with_navigation_handler(move |url| {
                if url == RESTART {
                    let _ = restart.send_event(Signal::Restart);
                    return false;
                }
                inside(&url, allowed.lock().unwrap().as_deref()) || open_outside(&url)
            })
            .with_new_window_req_handler(move |url, _| {
                if inside(&url, popups.lock().unwrap().as_deref()) {
                    return NewWindowResponse::Allow;
                }
                open_outside(&url);
                NewWindowResponse::Deny
            })
            .build(&window);
        match built {
            Ok(webview) => break (window, webview),
            Err(error) if busy(&error.to_string()) && attempt < 20 => {
                attempt += 1;
                thread::sleep(Duration::from_millis(250));
            }
            Err(error) => return Err(error.into()),
        }
    };

    let proxy = event_loop.create_proxy();
    let mut stop = Some(start(&data, &token, proxy.clone()));
    let shown = proxy.clone();
    thread::spawn(move || while unsafe { WaitForSingleObject(show as _, INFINITE) } == 0 && shown.send_event(Signal::Show).is_ok() {});

    // Güncellemeye her açılışta bir kez, arayüzü bekletmeden ve sessizce bakılır.
    if let Some(exe) = exe {
        thread::spawn(move || {
            update::cleanup(NAME, &exe);
            let mut fetch = |url: &str, sink: &mut dyn Write| net::get(url, sink);
            let _ = update::update(NAME, &exe, env!("CARGO_PKG_VERSION"), &mut fetch, &update::starts);
        });
    }

    // Kapanış, sunucu durunca ve sayfa boşaltılınca (sayfaya "pagehide" gelsin) biter.
    let (mut closing, mut running) = (false, true);
    let mut deadline: Option<Instant> = None;
    event_loop.run(move |event, _, control| {
        *control = deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // Yoldaki gönderimler biterken pencere beklemesin.
                window.set_visible(false);
                closing = true;
                deadline = webview.load_url("about:blank").is_ok().then(|| Instant::now() + Duration::from_secs(2));
                if let Some(stop) = stop.take() {
                    let _ = stop.send(());
                }
                if !running && deadline.is_none() {
                    *control = ControlFlow::Exit;
                }
            }
            Event::UserEvent(Signal::Unloaded) | Event::NewEvents(StartCause::ResumeTimeReached { .. }) if closing => {
                deadline = None;
                if !running {
                    *control = ControlFlow::Exit;
                }
            }
            Event::UserEvent(Signal::Ready(port)) if !closing => {
                let address = format!("http://127.0.0.1:{port}");
                *origin.lock().unwrap() = Some(format!("{address}/"));
                window.set_title(&title(Some(&address)));
                let _ = webview.load_url(&format!("{address}/"));
            }
            Event::UserEvent(Signal::Stopped(result)) => {
                running = false;
                stop = None;
                if closing {
                    if deadline.is_none() {
                        *control = ControlFlow::Exit;
                    }
                    return;
                }
                *origin.lock().unwrap() = None;
                window.set_title(&title(None));
                match result {
                    // Kapanırken yeniden açıldıysa sunucu baştan başlar.
                    Ok(()) => (stop, running) = (Some(start(&data, &token, proxy.clone())), true),
                    Err(error) => {
                        let _ = webview.load_html(&page(lang::t(lang::STOPPED), Some(&lang::detail(&error))));
                    }
                }
            }
            Event::UserEvent(Signal::Restart) if !running => {
                let _ = webview.load_html(&page(lang::t(lang::STARTING), None));
                (stop, running) = (Some(start(&data, &token, proxy.clone())), true);
            }
            Event::UserEvent(Signal::Language) => {
                window.set_title(&title(origin.lock().unwrap().as_deref().map(|url| url.trim_end_matches('/'))));
            }
            Event::UserEvent(Signal::Show) => {
                if closing {
                    (closing, deadline) = (false, None);
                    window.set_visible(true);
                    if !running {
                        (stop, running) = (Some(start(&data, &token, proxy.clone())), true);
                    }
                }
                window.set_minimized(false);
                window.set_focus();
            }
            Event::LoopDestroyed => tracing::info!("kapandı"),
            _ => {}
        }
    })
}

fn start(data: &std::path::Path, token: &str, proxy: EventLoopProxy<Signal>) -> oneshot::Sender<()> {
    let (stop, stopped) = oneshot::channel();
    let (data, token) = (data.to_owned(), token.to_owned());
    thread::spawn(move || {
        let ready = proxy.clone();
        let result = server::serve(&data, &token, stopped, |port| {
            let _ = ready.send_event(Signal::Ready(port));
        });
        if let Err(error) = &result {
            tracing::error!(error, "sunucu durdu");
        }
        let _ = proxy.send_event(Signal::Stopped(result));
    });
    stop
}

/// Panel anahtarı `sessionStorage`'dan okur. Oraya yazmak diske iz bırakacağı için okuma burada karşılanır.
fn sign_in(token: &str) -> String {
    format!(
        r#"if (location.protocol === "http:" && location.hostname === "127.0.0.1") {{
  const oku = Storage.prototype.getItem;
  Storage.prototype.getItem = function (ad) {{
    return ad === "anahtar" && this === sessionStorage ? "{token}" : oku.call(this, ad);
  }};
}}"#
    )
}

/// Sunucu yokken gösterilen sayfa. `error` varsa yeniden başlatma düğmesi çıkar.
fn title(address: Option<&str>) -> String {
    let name = lang::t(lang::TITLE);
    address.map_or_else(|| name.into(), |address| format!("{name} - {address}"))
}

fn page(title: &str, error: Option<&str>) -> String {
    let detail = error.map_or_else(String::new, |error| {
        let error = error.replace('&', "&amp;").replace('<', "&lt;");
        format!(
            "<p>{}</p>\
             <p class=ayrinti>{error}</p><a href=\"{RESTART}\">{}</a>",
            lang::t(lang::STOPPED_NOTE),
            lang::t(lang::RESTART)
        )
    });
    format!(
        "<!doctype html><html lang={}><meta charset=utf-8><meta name=color-scheme content=\"light dark\"><title>{}</title>\
         <style>body{{font:16px/1.5 system-ui,sans-serif;max-width:32rem;margin:20vh auto;padding:0 1.5rem}}\
         h1{{font-size:1.3rem}}.ayrinti{{opacity:.65;overflow-wrap:anywhere}}\
         a{{display:inline-block;border:1px solid;border-radius:6px;padding:.4rem 1rem;color:inherit;text-decoration:none}}</style>\
         <h1>{title}</h1>{detail}",
        lang::code(),
        lang::t(lang::TITLE)
    )
}

fn inside(url: &str, origin: Option<&str>) -> bool {
    origin.is_some_and(|origin| url.starts_with(origin)) || url.starts_with("data:") || url.starts_with("about:")
}

/// Dış bağlantılar kullanıcının tarayıcısında açılır; dosya ve başka şemalar açılmaz.
/// Gezinmeyi durdurmak için hep `false` döner.
fn open_outside(url: &str) -> bool {
    if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
        unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                wide("open").as_ptr(),
                wide(url).as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            );
        }
    }
    false
}

fn message(text: &str) {
    unsafe {
        MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(NAME).as_ptr(), 0x10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yalniz_kendi_sunucusunda_gezinir() {
        let origin = Some("http://127.0.0.1:8080/");
        assert!(inside("http://127.0.0.1:8080/#/teslimler", origin));
        for url in ["http://127.0.0.1:80801/", "http://127.0.0.1:9000/", "https://example.com/", "file:///c:/x"] {
            assert!(!inside(url, origin), "{url}");
        }
        assert!(!inside("http://127.0.0.1:8080/", None));
    }

    #[test]
    fn hata_metni_sayfada_etiket_olmaz() {
        let html = page("Sunucu durdu", Some("<script>x</script>"));
        assert!(!html.contains("<script>"));
        assert!(html.contains(RESTART));
        assert!(!page(lang::t(lang::STARTING), None).contains(RESTART));
    }

    #[test]
    fn dil_secilmediyse_ingilizce_secilince_kalici() {
        let data = std::env::temp_dir().join(format!("kanca-masaustu-dil-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        lang::load(&data);
        assert!(page(lang::t(lang::STOPPED), Some("x")).contains("Restart"));
        lang::choose(&data, "tr");
        lang::choose(&data, "<script>");
        lang::load(&data);
        assert!(page(lang::t(lang::STOPPED), Some("x")).contains("Yeniden başlat"));
        lang::choose(&data, "en");
        std::fs::remove_dir_all(data).unwrap();
    }
}
