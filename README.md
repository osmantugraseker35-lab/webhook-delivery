# kanca

[![test](https://github.com/osmantugraseker35-lab/webhook-delivery/actions/workflows/test.yml/badge.svg)](https://github.com/osmantugraseker35-lab/webhook-delivery/actions/workflows/test.yml)

Webhook teslim sunucusu. Uygulaman olayı bir kez kanca'ya yazar; hangi adreslere gideceği, imzalanması, alıcı kapalıysa yeniden denenmesi ve ne olup bittiğinin kaydı kanca'nın işidir.

Tek dosya çalışır, ayrı bir veritabanı ya da kuyruk istemez. Rust ile yazıldı, verileri SQLite'ta tutar.

![Teslimler sayfası](docs/panel.jpg)

*[English summary below.](#english)*

## İndir

Windows için [webhook-delivery.exe](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest/download/webhook-delivery.exe): kurulum istemez, çift tıklayınca sunucu başlar ve panel kendi penceresinde açılır. Pencereyi kapatınca sunucu da kapanır.

- Sunucu yalnızca `127.0.0.1` dinler. Adres pencere başlığında yazar; 8080 doluysa boş bir port seçilir ve sonraki açılışlarda o kullanılır.
- Panel üstündeki düğmeyle açık ve koyu tema arasında geçilir, seçim hatırlanır; seçmediysen sistem ayarına uyar.
- Panel anahtar sormaz. Kendi programından olay göndermek için **Yönetim** sayfasından "Uygulama" yetkili bir kullanıcı ekle, verilen anahtarı kullan.
- Kayıtlar `%LOCALAPPDATA%\osmantugraseker35-lab\kanca\` altında durur.
- Komut satırındaki gibi alıcılar `https` ve genel adres olmalı. Kendi makinendeki bir alıcıyı denemek için `KANCA_ALLOW_PRIVATE=true` ortam değişkenini ver.
- Exe imzalı olmadığı için Windows ilk açılışta uyarır: **Ek bilgi**, sonra **Yine de çalıştır**.
- WebView2 ister (Windows 11'de hazır). Açılışta güncelleme için GitHub'a bağlanır.

## Denemek için

[Son sürümden](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest) sistemine uygun dosyayı indir, aç ve çalıştır:

```sh
kanca --dene
```

Tarayıcıda dolu bir panel açılır: biri hep çalışan, biri ara sıra bakıma giren, biri yavaş, biri hep hata veren dört alıcı ve birkaç sipariş. **Olay gönder** sayfasından kendin de olay yollayıp yeniden denemeleri izleyebilirsin. Kapatınca hepsi silinir.

## Çalıştırma

```sh
cargo install --git https://github.com/osmantugraseker35-lab/kanca
KANCA_TOKEN=en-az-16-karakterlik-anahtar kanca
```

Docker ile:

```sh
docker build -t kanca .
docker run -p 127.0.0.1:8080:8080 -v kanca:/data -e KANCA_PLAIN_HTTP=true \
  -e KANCA_TOKEN=en-az-16-karakterlik-anahtar -e KANCA_DB_KEY="$(cat db.key)" kanca
```

`db.key` bir kez `openssl rand -base64 32 > db.key` ile üretilir; kaybolursa kayıtlar açılamaz.

Panel `http://localhost:8080` adresinde açılır. Bütün ayarlar için `kanca --help`.

Varsayılan adres `127.0.0.1:8080`. Başka bir adreste dinletmek için sertifika ver:

```sh
kanca --addr 0.0.0.0:8443 --tls-cert zincir.pem --tls-key anahtar.pem
```

TLS 1.2 ve 1.3 sunulur, sertifika dosyaları yenilenince yeniden başlatmadan alınır. Sertifikasız dışarı açılmaz. Önünde TLS'li bir ters vekil varsa (ya da Docker'da olduğu gibi kapalı bir ağdaysa) `--plain-http` ya da `KANCA_PLAIN_HTTP=true` ile bunu kabul edersin.

## Gizlilik ve güvenlik

- Kullanıcı adları, uç nokta adresleri ve açıklamaları, olay gövdeleri, alıcı cevapları ve hataları, denetim kaydındaki adlar ve imza anahtarları veritabanında XChaCha20-Poly1305 ile şifreli durur.
- Şifresiz kalanlar: olay türleri, uç noktanın dinlediği türler, `Idempotency-Key` değerleri, zamanlar, durum kodları, sunucu adları (bilgisayar adı) ve kayıt kimlikleri.
- Ana anahtar `KANCA_DB_KEY` ile verilir. Verilmezse bir dosyada üretilir: Windows'ta `%LOCALAPPDATA%\osmantugraseker35-lab\kanca\anahtar.bin` (DPAPI, yalnızca o Windows kullanıcısı açar), ötekilerde `~/.config/kanca/anahtar` (izin 600). `--key-file` ile yeri değiştirilir. Ayar klasörü yoksa (Docker) veritabanının yanına yazılır ve uyarılır; orada klasörü kopyalayan kayıtları da okur.
- **Anahtar kaybolursa kayıtlar açılamaz.** Windows parolası dışarıdan sıfırlanırsa DPAPI anahtarı da gider. Yedek alıyorsan anahtarı ayrı sakla.
- 0.3 veritabanı ilk açılışta kendiliğinden şifrelenir, yarıda kesilirse bir sonraki açılışta sürer. Önce eski sürümleri kapat; sonra geri dönülemez. Daha önce alınmış yedekler ve diskin silinmiş blokları düz metin kalır.
- Panelin penceresi yalnızca `127.0.0.1` dinler, başka `Host` ya da `Origin` ile gelen isteği reddeder, kayıt klasörünü yalnızca senin hesabına açar. CORS açık değildir.
- Dışarıya yalnızca senin eklediğin alıcılara ve (pencereli sürümde) açılışta güncelleme için GitHub'a bağlanır. Güncelleme isteğinde kullanıcı ya da kayıt bilgisi gitmez.
- Aynı Windows hesabında çalışan başka bir program bu korumaların dışındadır.

## Kullanıcılar

`KANCA_TOKEN` her şeyi yapabilen kurulum anahtarıdır. Panelin **Yönetim** sayfasından her kişiye ve uygulamaya ayrı anahtar verilir:

| Yetki | Yapabildiği |
| --- | --- |
| Yönetici (`admin`) | Her şey, kullanıcılar dahil |
| Düzenleyen (`editor`) | Uç noktaları yönetir, yeniden gönderir, olay yayınlar |
| Uygulama (`publisher`) | Yalnızca olay yayınlar. İstenirse `siparis.*` gibi türlerle sınırlanır |
| İzleyen (`viewer`) | Uç noktalara ve teslimlere bakar, imza anahtarlarını göremez |

Anahtar bir kez gösterilir, veritabanında yalnızca SHA-256 özeti durur. Bir anahtar kapatılınca, yenilenince ya da silinince ötekiler etkilenmez. Yönetici ekledikten sonra sunucu `KANCA_TOKEN` verilmeden de açılır, bu durumda son yönetici silinemez. Uç noktalarda ve kullanıcılarda kimin ne değiştirdiği, imza anahtarına kimin baktığı aynı sayfada yazar.

## Birden çok sunucu

Aynı makinede istediğin kadar kanca aynı veritabanını açabilir:

```sh
kanca --db /srv/kanca.db --addr 127.0.0.1:8081 &
kanca --db /srv/kanca.db --addr 127.0.0.1:8082 &
```

Önlerine koyacağın ters vekil istekleri ikisine dağıtsın. Olay hangisine gelirse gelsin kabul edilir. Uç noktalar sunucular arasında paylaşılır, her birine yalnızca o anki sahibi gönderir; böylece aynı istek iki kez çıkmaz, uç nokta başına istek sınırı da toplamda geçerlidir.

Kapatılan sunucu elindekileri hemen devreder, sürüm yükseltirken sırayla yeniden başlatmak yeter. Ölen ya da donan sunucunun uç noktalarını kalanlar 10 saniye sonra alır (`--takeover`).

Bunun koruduğu şey süreçtir, makine değil. Makine ya da diski giderse ikisi de durur. Dosya ağ diskinde olamaz, SQLite'ın WAL kipi ortak bellek ister.

## Kullanım

Alıcıyı ekle. Cevaptaki `secret`, alıcının imzayı doğrulayacağı anahtardır.

```sh
curl localhost:8080/v1/endpoints -H "Authorization: Bearer $KANCA_TOKEN" \
  -d '{"url": "https://ornek.com/webhook", "events": ["siparis.*"]}'
```

Olay yayınla:

```sh
curl localhost:8080/v1/events -H "Authorization: Bearer $KANCA_TOKEN" \
  -H "Idempotency-Key: siparis-4821-odendi" \
  -d '{"type": "siparis.odendi", "data": {"siparis": 4821, "tutar": 249.90}}'
```

`202` cevabı olayın diske işlendiği anlamına gelir. İstek cevapsız kalırsa aynı `Idempotency-Key` ile tekrarla, olay ikinci kez oluşmaz.

| Yol | İş |
| --- | --- |
| `GET, POST /v1/endpoints` | Listele, ekle |
| `GET, PATCH, DELETE /v1/endpoints/{id}` | Göster, değiştir, sil |
| `GET /v1/endpoints/{id}/secret` | İmza anahtarını göster |
| `POST /v1/endpoints/{id}/secret/rotate` | Anahtarı değiştir, eskisi 24 saat daha geçerli |
| `POST /v1/endpoints/{id}/test` | Deneme olayı gönder |
| `POST /v1/endpoints/{id}/retry` | Başarısız teslimlerin hepsini yeniden sıraya koy |
| `POST /v1/events` | Olay yayınla |
| `GET /v1/deliveries` | Teslimler. Süzgeçler: `endpoint`, `status`, `event`, `before`, `limit` |
| `GET /v1/deliveries/{id}` | Gövde ve deneme geçmişi |
| `POST /v1/deliveries/{id}/retry` | Yeniden gönder |
| `GET /v1/me` | Anahtarın sahibi ve yetkisi |
| `GET, POST /v1/users` | Kullanıcıları listele, ekle: `{"name": "mağaza", "role": "publisher", "events": ["siparis.*"]}` |
| `GET, PATCH, DELETE /v1/users/{id}` | Göster, değiştir (`enabled` ile kapat), sil |
| `POST /v1/users/{id}/token/rotate` | Anahtarı yenile, eskisi hemen geçersiz olur |
| `GET /v1/log` | Kim ne yaptı. Süzgeçler: `before`, `limit` |
| `GET /v1/servers` | Çalışan sunucular ve baktıkları uç nokta sayısı |
| `GET /metrics` | Prometheus ölçümleri, her sunucununki ayrı |

## Alıcı tarafı

İstekler [Standard Webhooks](https://www.standardwebhooks.com/) biçiminde imzalanır, o belirtimin hazır kütüphaneleri kullanılabilir. Elle doğrulamak da birkaç satır:

```python
import base64, hashlib, hmac, time

def dogrula(secret: str, headers, body: bytes) -> bool:
    kimlik, zaman = headers["webhook-id"], headers["webhook-timestamp"]
    if abs(time.time() - int(zaman)) > 300:
        return False
    anahtar = base64.b64decode(secret.removeprefix("whsec_"))
    ozet = hmac.digest(anahtar, f"{kimlik}.{zaman}.".encode() + body, hashlib.sha256)
    beklenen = "v1," + base64.b64encode(ozet).decode()
    return any(hmac.compare_digest(beklenen, imza) for imza in headers["webhook-signature"].split())
```

2xx dışındaki her cevap başarısız sayılır. Aynı olay nadiren iki kez gelebilir, `webhook-id` değerini saklayıp tekrarları atla.

## Davranış

- **En az bir kez teslim.** Kabul edilen olay, sunucu o anda öldürülse bile gönderilir. İstek gidip sonucu yazılamadan süreç ölürse aynı istek bir daha gider.
- **Yeniden deneme.** Varsayılan aralıklar 5 sn, 5 dk, 30 dk, 2 sa, 5 sa, 10 sa, 14 sa; her birine %20'ye kadar sapma eklenir. Alıcının `Retry-After` isteği daha uzunsa ona uyulur.
- **Yavaş alıcı ötekileri bekletmez.** Her uç noktanın kendi sırası ve eşzamanlı istek sınırı var. Toplam sınır dolunca en uzun süredir bekleyen sıra öne geçer.
- **Ölü adresler kapanır.** Alıcı `410 Gone` döndürürse ya da 5 gün boyunca hiçbir teslim başarılı olmazsa uç nokta kapatılır, sebebi panelde yazar.
- **İç ağa istek gitmez.** Yalnızca `https` ve genel IP adresleri kabul edilir. Denetim ad çözümlemesinden sonra yapılır, sonradan iç adrese yönlendirilen bir alan adı da işe yaramaz. Yönlendirmeler izlenmez.
- **Sıra garantisi yok.** Yeniden denenen bir olay, ondan sonra yayınlananın arkasına düşebilir.

## Nasıl çalışıyor

Yazmaların hepsi tek iş parçacığından geçer. O sırada bekleyen işler tek bir SQLite işleminde toplanır, her biri kendi savepoint'inde çalışır, hepsi için diske bir kez `fsync` yapılır ve cevaplar ancak ondan sonra döner. Eşzamanlı istek arttıkça bir `fsync`'e düşen olay da artar:

| Eşzamanlı istemci | Kabul edilen olay/sn | p50 | p99 | Teslim/sn |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 351 | 2,3 ms | 5,9 ms | 350 |
| 8 | 2.561 | 2,5 ms | 8,6 ms | 2.551 |
| 64 | 7.661 | 8,4 ms | 19,5 ms | 7.273 |
| 256 | 11.999 | 21,4 ms | 36,9 ms | 6.837 |

i5-11400F, Windows 11. İstemci, sunucu ve alıcı aynı makinede, uç nokta başına sınır 64. Kendi makinende ölçmek için `cargo run --release --example yuk`.

Tablo 0.3 ile ölçüldü. 0.4'te şifreleme yüzünden 64 ve üstü istemcide aynı makinede %7-16 daha düşük çıktı.

Dağıtıcı bellekte yalnızca her uç noktanın bir sonraki teslim zamanını ve yoldaki istekleri tutar. Sıranın kendisi veritabanındadır, bu yüzden yeniden başlatmanın özel bir kurtarma adımı yok.

## Testler

```sh
cargo test
```

[tests/oldurme.rs](tests/oldurme.rs) sunucuyu ayrı bir süreç olarak açar, sekiz istemci olay yayınlarken 12 kez zorla öldürüp yeniden başlatır ve kabul edilmiş her olayın alıcıya ulaştığını denetler. Bu test iki gerçek hata buldu: istemci bağlantıyı koparınca yazılmış olayın dağıtıcıya haber verilmemesi ve sıra doluyken okunan bir teslimin atlanması. İkisinin de ayrı testi var. İkinci bir testte aynı veritabanını paylaşan iki süreçten biri sırayla öldürülür, öteki kabul etmeyi sürdürüp ölenin uç noktalarını almalıdır.

[tests/ortak.rs](tests/ortak.rs) yük altında sunucu ekleyip çıkarır. Hiçbiri çökmediği için her olay her alıcıya tam bir kez gitmek zorundadır.

## Sınırlar

Sunucular aynı makinede olmak zorunda, makineler arası çoğaltma yok. Olay gövdesi en çok 256 KB. Kullanıcı uç noktaların hepsini görür, uç nokta başına yetki verilemez. 0.2 ve öncesi aynı veritabanını yeni sürümle birlikte açamaz, yükseltirken önce eskisini kapat.

## English

A self-contained webhook delivery server: persist an event once, and kanca signs it ([Standard Webhooks](https://www.standardwebhooks.com/)), fans it out to matching endpoints, retries with backoff, disables dead endpoints and keeps a full attempt history. One Rust binary with embedded SQLite and a small web panel, no external queue.

On Windows there is also [webhook-delivery.exe](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest/download/webhook-delivery.exe), the same server and panel in its own window. It listens on `127.0.0.1` only (the address is in the title bar), needs no key for the panel, and keeps data under `%LOCALAPPDATA%\osmantugraseker35-lab\kanca\`. To publish from your own program, add an application user under **Yönetim** and use its key. The exe is unsigned, so Windows warns on first launch (**More info**, **Run anyway**). It needs WebView2 and checks GitHub for updates on start.

**Privacy and security.** User names, endpoint URLs and descriptions, event bodies, receiver responses, audit log names and signing secrets are encrypted in the database (XChaCha20-Poly1305). Event types, idempotency keys, timestamps and status codes are not. The key comes from `KANCA_DB_KEY`, or is generated in a file (DPAPI on Windows, mode 600 elsewhere); **if you lose it, the data cannot be recovered**. A 0.3 database is encrypted on first start and cannot go back. The CLI listens on `127.0.0.1` by default; use `--tls-cert` and `--tls-key` to listen elsewhere, or `--plain-http` behind a TLS proxy. Outbound connections are only your endpoints and, for the Windows app, the GitHub update check.

Try it without any setup: download a [release](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest) and run `kanca --dene`. It opens a panel with sample receivers (one healthy, one flaky, one slow, one broken) and throws everything away on exit.

Every person and application gets its own key with a role (admin, editor, publisher, viewer), keys can be limited to certain event types, and changes are logged with who made them. Several server processes on the same machine can share one database: each endpoint is leased to one of them, so nothing is sent twice when servers join or leave, and the rest take over within seconds when one dies.

An event is acknowledged only after it is fsynced. Concurrent writes share one fsync (group commit), which takes throughput from about 350 events/s with a single client to about 12,000 events/s with 256 clients on a desktop i5. A test repeatedly kills the server process under load and checks that every acknowledged event still reaches the receiver.

## Lisans

[MIT](LICENSE)
