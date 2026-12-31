"use strict";

// Panel metinlerinin İngilizcesi. Anahtar Türkçe metnin kendisi; {0} yerine sonradan değer girer.
// Nesne düz JSON kalmalı, tests/dil.rs böyle okuyor.
const EN = {
  "kanca": "Webhook Delivery",
  "Bekliyor": "Pending",
  "Teslim edildi": "Delivered",
  "Başarısız": "Failed",
  "Yönetici": "Admin",
  "Düzenleyen": "Editor",
  "Uygulama": "Application",
  "İzleyen": "Viewer",
  "Her şeyi yapar, kullanıcıları yönetir": "Does everything, manages users",
  "Uç noktaları yönetir, olay gönderir": "Manages endpoints, sends events",
  "Yalnızca olay gönderir": "Only sends events",
  "Yalnızca bakar, imza anahtarlarını göremez": "Read only, cannot see signing secrets",
  "uç nokta ekledi": "added an endpoint",
  "uç noktayı değiştirdi": "changed an endpoint",
  "uç noktayı açtı": "enabled an endpoint",
  "uç noktayı kapattı": "disabled an endpoint",
  "uç noktayı sildi": "deleted an endpoint",
  "imza anahtarına baktı": "viewed a signing secret",
  "imza anahtarını değiştirdi": "rotated a signing secret",
  "başarısız teslimleri yeniden gönderdi": "resent failed deliveries",
  "teslimi yeniden gönderdi": "resent a delivery",
  "kullanıcı ekledi": "added a user",
  "kullanıcıyı değiştirdi": "changed a user",
  "kullanıcıyı açtı": "enabled a user",
  "kullanıcıyı kapattı": "disabled a user",
  "erişim anahtarını yeniledi": "renewed an access key",
  "kullanıcıyı sildi": "deleted a user",
  "Sunucuya ulaşılamıyor.": "Cannot reach the server.",
  "Sunucu {0} döndürdü.": "The server returned {0}.",
  "Az önce hata verdi": "Failed just now",
  "{0} dakikadır hata veriyor": "Failing for {0} min",
  "{0} saattir hata veriyor": "Failing for {0} h",
  "{0} gündür hata veriyor": "Failing for {0} d",
  "Erişim anahtarı": "Access key",
  "Yöneticinin sana verdiği anahtar ya da sunucunun KANCA_TOKEN değeri.": "The key your admin gave you, or the server's KANCA_TOKEN.",
  "Gir": "Sign in",
  "Kapalı: {0}": "Disabled: {0}",
  "Çalışıyor": "Working",
  "Bütün olaylar": "All events",
  "Bekleyen teslim: {0}": "Pending deliveries: {0}",
  "Deneme gönder": "Send test",
  "Düzenle": "Edit",
  "Vazgeç": "Cancel",
  "Kapat": "Disable",
  "Aç": "Enable",
  "Başarısızları yeniden gönder": "Resend failed",
  "Sıraya konan teslim: {0}": "Deliveries queued: {0}",
  "Başarısız teslim yok": "No failed deliveries",
  "İmza anahtarı ve silme": "Signing secret and deletion",
  "İmza anahtarını göster": "Show signing secret",
  "Anahtarı değiştir": "Rotate secret",
  "Yeni imza anahtarı üretilsin mi? Eskisi bir süre daha geçerli kalır.": "Generate a new signing secret? The old one stays valid for a while.",
  "Eski anahtar {0} tarihine kadar geçerli.": "The old secret is valid until {0}.",
  "Sil": "Delete",
  "{0} ve bütün teslim geçmişi silinsin mi? Geri alınamaz.": "Delete {0} and its whole delivery history? This cannot be undone.",
  "Adres": "URL",
  "Açıklama (isteğe bağlı)": "Description (optional)",
  "Olay türleri": "Event types",
  "Virgülle ayır. Boş bırakırsan bütün olaylar gönderilir.": "Separate with commas. Leave empty to send all events.",
  "Kaydet": "Save",
  "Uç nokta ekle": "Add endpoint",
  "Uç noktalar": "Endpoints",
  "Henüz uç nokta yok. Olayların gönderileceği ilk adresi ekle.": "No endpoints yet. Add the first URL to send events to.",
  "Henüz uç nokta yok.": "No endpoints yet.",
  ", sonraki deneme ": ", next attempt ",
  "Son sonuç: {0}": "Last result: {0}",
  " deneme": " attempts",
  "Bu süzgece uyan teslim yok.": "No deliveries match this filter.",
  "Daha eskileri göster": "Show older",
  "Teslimler": "Deliveries",
  "Durum": "Status",
  "Uç nokta": "Endpoint",
  "Hepsi": "All",
  "Olay": "Event",
  "Deneme": "Attempts",
  "Oluşturuldu": "Created",
  "Yeniden gönder": "Resend",
  "Olay kimliği": "Event id",
  "Sıradaki deneme": "Next attempt",
  "Denemeler": "Attempts",
  "Zaman": "Time",
  "Süre": "Duration",
  "Sonuç": "Result",
  "Alıcının cevabı": "Receiver response",
  "Boş": "Empty",
  "Henüz denenmedi.": "Not attempted yet.",
  "Gönderilen gövde": "Sent body",
  "Veri geçerli bir JSON değil. Metinler çift tırnak içinde olmalı, son virgül olmamalı.": "The data is not valid JSON. Use double quotes and no trailing comma.",
  "Uç noktaya gönderiliyor: {0}. ": "Sending to endpoints: {0}. ",
  "Teslimlere bak": "View deliveries",
  "Kabul edildi ama bu türü bekleyen açık bir uç nokta yok.": "Accepted, but no enabled endpoint listens for this type.",
  "Olay türü": "Event type",
  "Bu anahtarla şunlar gönderilebilir: {0}": "This key can send: {0}",
  "Noktayla ayrılır. siparis.* bekleyen uç noktalara siparis.odendi de gider.": "Dot separated. Endpoints listening for order.* also get order.paid.",
  "Veri (JSON)": "Data (JSON)",
  "Gönder": "Send",
  "curl komutunu kopyala": "Copy curl command",
  "Kopyalandı": "Copied",
  "Olay gönder": "Send event",
  "Ayşe ya da mağaza uygulaması": "Alex or the shop app",
  "Gönderebileceği olay türleri": "Event types it may send",
  "Virgülle ayır. Boş bırakırsan hepsini gönderebilir.": "Separate with commas. Leave empty to allow all.",
  "Ad": "Name",
  "Yetki": "Role",
  "Erişim anahtarı yalnızca şimdi görünür, kopyalayıp sakla.": "The access key is shown only now. Copy and keep it.",
  "Kopyala": "Copy",
  "anahtarı …{0}": "key …{0}",
  "Son kullanım ": "Last used ",
  "Hiç kullanılmadı": "Never used",
  "Kapalı": "Disabled",
  "Anahtarı yenile": "Renew key",
  "{0} için yeni anahtar üretilsin mi? Eskisi hemen geçersiz olur.": "Generate a new key for {0}? The old one stops working immediately.",
  "{0} silinsin mi? Anahtarı hemen geçersiz olur.": "Delete {0}? The key stops working immediately.",
  "Teslim {0}": "Delivery {0}",
  "Kullanıcı ekle": "Add user",
  "Kullanıcılar": "Users",
  "Henüz kullanıcı yok. Her uygulamaya ve kişiye ayrı anahtar verirsen birini kapatmak ötekileri etkilemez.": "No users yet. Give each app and person its own key so disabling one does not affect the others.",
  "Sunucular": "Servers",
  "Sunucu": "Server",
  "Açıldığı zaman": "Started",
  " (bu sayfayı açan)": " (serving this page)",
  "Kim ne yaptı": "Who did what",
  "Henüz bir değişiklik yapılmadı.": "No changes yet.",
  "Sayfa yüklenemedi.": "The page could not be loaded.",
  "Yeniden dene": "Retry",
  "Açık tema": "Light theme",
  "Koyu tema": "Dark theme",
  "Bölümler": "Sections",
  "Yönetim": "Admin",
  "Çık": "Sign out",

  "Adres bulunamadı.": "Address not found.",
  "Kayıt bulunamadı.": "Record not found.",
  "Kullanıcı bulunamadı.": "User not found.",
  "Uç nokta bulunamadı.": "Endpoint not found.",
  "Teslim bulunamadı.": "Delivery not found.",
  "Bu adresten istek kabul edilmiyor.": "Requests from this address are not accepted.",
  "Sunucuda bir sorun oluştu.": "Something went wrong on the server.",
  "Erişim anahtarı eksik ya da yanlış.": "The access key is missing or wrong.",
  "Bu işe yetkin yok.": "You are not allowed to do this.",
  "Gövde en çok {0} KB olabilir.": "The body can be at most {0} KB.",
  "Gövde okunamadı.": "The body could not be read.",
  "Gövde hatalı: {0}": "Invalid body: {0}",
  "Parametre hatalı: {0}": "Invalid parameter: {0}",
  "secret, whsec_ ile başlayan 24-64 baytlık base64 olmalı.": "secret must be base64 of 24-64 bytes starting with whsec_.",
  "Bu anahtar yalnızca şu türleri yayınlayabilir: {0}": "This key may only publish: {0}",
  "Idempotency-Key 1-255 ASCII karakter olmalı.": "Idempotency-Key must be 1-255 ASCII characters.",
  "En az bir yönetici kalmalı.": "At least one admin must remain.",
  "type, noktayla ayrılmış harf, rakam, _ ve - parçalarından oluşmalı: siparis.yeni": "type must be dot separated parts of letters, digits, _ and -: order.new",
  "En çok 100 olay türü yazılabilir.": "At most 100 event types.",
  "{0} olay türü değil. siparis.yeni ya da siparis.* gibi yaz.": "{0} is not an event type. Write it like order.new or order.*.",
  "Kullanıcı adı 1-60 karakter olmalı.": "The user name must be 1-60 characters.",
  "Bu ad kurulum anahtarına ayrılmış.": "This name is reserved for the setup key.",
  "Açıklama en çok 200 karakter.": "The description can be at most 200 characters.",
  "Bu adda bir kullanıcı var.": "A user with this name exists.",
  "Bu anahtar başka bir olay için kullanılmış.": "This Idempotency-Key was used for another event.",
  "Uç nokta kapalı.": "The endpoint is disabled.",
  "Adres geçerli bir URL değil.": "Not a valid URL.",
  "Adreste kullanıcı adı ve parola olamaz.": "The URL cannot contain a user name or password.",
  "Adreste sunucu adı yok.": "The URL has no host name.",
  "Adres http ya da https olmalı.": "The URL must be http or https.",
  "Adres https olmalı.": "The URL must be https.",
  "Adres iç ağı gösteriyor.": "The URL points to a private network.",
  "elle kapatıldı": "disabled by hand",
  "alıcı 410 Gone döndürdü": "the receiver returned 410 Gone",
  "uzun süredir hiçbir teslim başarılı olmadı": "no delivery has succeeded for a long time",
  "{0} ms içinde cevap gelmedi": "no response within {0} ms",
  "bağlanılamadı: {0}": "could not connect: {0}",
  "{0} iç ağ adresine çözülüyor": "{0} resolves to a private address"
};

// Sistem diline bakılmaz, seçilmediyse İngilizce. Çerez porta bağlı olmadığı için önce o okunur.
const istenenDil = new URLSearchParams(location.search).get("lang");
const dil = [
  istenenDil,
  /(?:^|; )kanca_dil=(tr|en)/.exec(document.cookie)?.[1],
  localStorage.getItem("webhook-delivery:language"),
].find((d) => d === "tr" || d === "en") ?? "en";

function diliSakla(yeni) {
  localStorage.setItem("webhook-delivery:language", yeni);
  document.cookie = `kanca_dil=${yeni}; path=/; max-age=31536000; SameSite=Strict`;
}
if (dil === istenenDil) diliSakla(dil);
document.documentElement.lang = dil;
// Pencereli sürümde pencerenin kendi yazıları da aynı dilde olsun.
window.ipc?.postMessage(dil);

function t(metin, ...degerler) {
  const kalip = dil === "en" ? (EN[metin] ?? metin) : metin;
  return kalip.replace(/\{(\d)\}/g, (_, i) => degerler[i]);
}

/** Sunucunun Türkçe iletisini seçili dile çevirir, tanımadığını olduğu gibi bırakır. */
function cevir(ileti) {
  if (dil === "tr" || ileti == null) return ileti;
  if (Object.hasOwn(EN, ileti)) return EN[ileti];
  for (const kalip of Object.keys(EN)) {
    if (!kalip.includes("{0}")) continue;
    const desen = kalip.split("{0}").map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("(.+)");
    const uyan = new RegExp(`^${desen}$`, "s").exec(ileti);
    if (uyan) return t(kalip, ...uyan.slice(1).map(cevir));
  }
  return ileti;
}

function dilDugmesi() {
  const dugme = document.createElement("button");
  dugme.type = "button";
  dugme.className = "yazi dil";
  dugme.lang = dil === "en" ? "tr" : "en";
  dugme.textContent = dil === "en" ? "Türkçe" : "English";
  dugme.addEventListener("click", () => {
    diliSakla(dugme.lang);
    const adres = new URL(location.href);
    adres.searchParams.delete("lang");
    history.replaceState(null, "", adres);
    location.reload();
  });
  return dugme;
}
