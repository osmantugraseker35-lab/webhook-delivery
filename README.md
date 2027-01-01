# Webhook Delivery

A self-hosted server that signs, sends and retries your webhooks.

**[Download for Windows](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest/download/webhook-delivery.exe)**

English · [Türkçe](#türkçe)

![Webhook Delivery](docs/screenshot-en.webp)

[![test](https://github.com/osmantugraseker35-lab/webhook-delivery/actions/workflows/test.yml/badge.svg)](https://github.com/osmantugraseker35-lab/webhook-delivery/actions/workflows/test.yml)

Your app writes an event once. Where it goes, signing it, retrying while a receiver is down and keeping the record of what happened are the server's job. It runs as a single file and needs no separate database or queue. It is written in Rust and keeps its data in SQLite. In Turkish it is called kanca; the server binary, settings and API keep that name.

## Download

For Windows: [webhook-delivery.exe](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest/download/webhook-delivery.exe). No setup; double-click and the server starts with the panel in its own window. Closing the window stops the server.

- It listens on `127.0.0.1` only. The address is in the title bar; if 8080 is taken a free port is picked and used again on later starts.
- A button at the top of the panel switches between light and dark, and the choice is remembered; until you choose, it follows the system setting.
- The panel asks for no key. To send events from your own program, add a user with the "Application" role on the **Admin** page and use the key it gives you.
- Data lives in `%LOCALAPPDATA%\osmantugraseker35-lab\kanca\`.
- As on the command line, receivers must be `https` on a public address. To try a receiver on your own machine, set the environment variable `KANCA_ALLOW_PRIVATE=true`.
- 0.4.0 and 0.4.1 cannot update themselves: download the new exe once by hand. Your data stays.
- The panel and window open in English; the **Türkçe** button or `?lang=tr` switches, and the choice is remembered.
- The exe is unsigned, so Windows warns on first launch: **More info**, then **Run anyway**.
- It needs WebView2 (included in Windows 11). On start it connects to GitHub to look for an update.

## Try it

Download the file for your system from the [latest release](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest), unpack it and run:

```sh
kanca --dene
```

A filled panel opens in the browser: four receivers, one that always works, one that goes into maintenance now and then, one slow and one that always fails, and a few orders. You can send events yourself from the **Send event** page and watch the retries. Everything is deleted when you close it. The sample data is in Turkish.

## Running

```sh
cargo install --git https://github.com/osmantugraseker35-lab/webhook-delivery
KANCA_TOKEN=a-key-of-at-least-16-characters kanca
```

With Docker:

```sh
docker build -t kanca .
docker run -p 127.0.0.1:8080:8080 -v kanca:/data -e KANCA_PLAIN_HTTP=true \
  -e KANCA_TOKEN=a-key-of-at-least-16-characters -e KANCA_DB_KEY="$(cat db.key)" kanca
```

Create `db.key` once with `openssl rand -base64 32 > db.key`. If it is lost the records cannot be opened.

The panel opens at `http://localhost:8080`. All settings: `kanca --help`.

The default address is `127.0.0.1:8080`. To listen on another address give a certificate:

```sh
kanca --addr 0.0.0.0:8443 --tls-cert chain.pem --tls-key key.pem
```

TLS 1.2 and 1.3 are offered, and renewed certificate files are picked up without a restart. It does not open to the outside without a certificate. If a TLS reverse proxy sits in front (or it is on a closed network, as in Docker), accept that with `--plain-http` or `KANCA_PLAIN_HTTP=true`.

## Privacy and security

- User names, endpoint URLs and descriptions, event bodies, receiver responses and errors, names in the audit log and signing secrets are stored encrypted in the database (XChaCha20-Poly1305).
- Not encrypted: event types, the types an endpoint listens to, `Idempotency-Key` values, timestamps, status codes, server names (the computer name) and record ids.
- The main key can be given with `KANCA_DB_KEY`. Otherwise it is generated in a file: on Windows `%LOCALAPPDATA%\osmantugraseker35-lab\kanca\anahtar.bin` (DPAPI, only that Windows user can open it), elsewhere `~/.config/kanca/anahtar` (mode 600). `--key-file` moves it. Without a config folder (Docker) it is written next to the database with a warning; there, whoever copies the folder can also read the records.
- **If the key is lost the records cannot be opened.** If the Windows password is reset from outside, the DPAPI key goes too. If you take backups, keep the key separately.
- A 0.3 database is encrypted on first start by itself, and an interrupted run continues on the next start. While another program is still reading the database the old plain text cannot be erased; the running server retries until the reader closes. Close old versions first; there is no way back afterwards. Backups taken earlier and deleted blocks on disk stay in plain text.
- The panel window listens only on `127.0.0.1`, rejects requests with another `Host` or `Origin`, and opens the data folder only to your account. CORS is not open.
- It connects out only to the receivers you added and (in the window version) to GitHub for updates at start. No user or record information goes in the update request.
- Another program running under the same Windows account is outside these protections.

## Users

`KANCA_TOKEN` is the setup key that can do everything. Every person and application gets its own key from the panel's **Admin** page:

| Role | What it can do |
| --- | --- |
| Admin (`admin`) | Everything, users included |
| Editor (`editor`) | Manages endpoints, resends, publishes events |
| Application (`publisher`) | Only publishes events. Can be limited to types such as `order.*` |
| Viewer (`viewer`) | Looks at endpoints and deliveries, cannot see signing secrets |

A key is shown once; only its SHA-256 digest is kept in the database. Disabling, renewing or deleting one key does not affect the others. Once an admin is added the server also starts without `KANCA_TOKEN`, and then the last admin cannot be deleted. The same page shows who changed what on endpoints and users and who looked at a signing secret.

## More than one server

On the same machine any number of servers can open the same database:

```sh
kanca --db /srv/kanca.db --addr 127.0.0.1:8081 &
kanca --db /srv/kanca.db --addr 127.0.0.1:8082 &
```

Let the reverse proxy in front spread requests between them. An event is accepted whichever server it reaches. Endpoints are shared out between servers and only the current owner sends to each, so the same request does not go out twice and the per-endpoint limit holds in total.

A server being shut down hands over what it holds at once, so restarting them one by one is enough for an upgrade. The endpoints of a dead or frozen server are taken over by the rest after 10 seconds (`--takeover`).

This protects against losing a process, not a machine. If the machine or its disk goes, both stop. The file cannot be on a network drive; SQLite's WAL mode needs shared memory.

## Usage

Add a receiver. The `secret` in the reply is the key the receiver verifies signatures with.

```sh
curl localhost:8080/v1/endpoints -H "Authorization: Bearer $KANCA_TOKEN" \
  -d '{"url": "https://example.com/webhook", "events": ["order.*"]}'
```

Publish an event:

```sh
curl localhost:8080/v1/events -H "Authorization: Bearer $KANCA_TOKEN" \
  -H "Idempotency-Key: order-4821-paid" \
  -d '{"type": "order.paid", "data": {"order": 4821, "amount": 249.90}}'
```

A `202` reply means the event is on disk. If a request gets no reply, repeat it with the same `Idempotency-Key`; the event is not created twice.

| Route | Does |
| --- | --- |
| `GET, POST /v1/endpoints` | List, add |
| `GET, PATCH, DELETE /v1/endpoints/{id}` | Show, change, delete |
| `GET /v1/endpoints/{id}/secret` | Show the signing secret |
| `POST /v1/endpoints/{id}/secret/rotate` | Change the secret; the old one stays valid for 24 hours |
| `POST /v1/endpoints/{id}/test` | Send a test event |
| `POST /v1/endpoints/{id}/retry` | Queue all failed deliveries again |
| `POST /v1/events` | Publish an event |
| `GET /v1/deliveries` | Deliveries. Filters: `endpoint`, `status`, `event`, `before`, `limit` |
| `GET /v1/deliveries/{id}` | Body and attempt history |
| `POST /v1/deliveries/{id}/retry` | Send again |
| `GET /v1/me` | Owner and role of the key |
| `GET, POST /v1/users` | List users, add: `{"name": "shop", "role": "publisher", "events": ["order.*"]}` |
| `GET, PATCH, DELETE /v1/users/{id}` | Show, change (disable with `enabled`), delete |
| `POST /v1/users/{id}/token/rotate` | Renew the key; the old one stops at once |
| `GET /v1/log` | Who did what. Filters: `before`, `limit` |
| `GET /v1/servers` | Running servers and how many endpoints each handles |
| `GET /metrics` | Prometheus metrics, separate for each server |

## The receiving side

Requests are signed in the [Standard Webhooks](https://www.standardwebhooks.com/) form, so the ready libraries of that specification can be used. Verifying by hand is a few lines:

```python
import base64, hashlib, hmac, time

def verify(secret: str, headers, body: bytes) -> bool:
    ident, sent = headers["webhook-id"], headers["webhook-timestamp"]
    if abs(time.time() - int(sent)) > 300:
        return False
    key = base64.b64decode(secret.removeprefix("whsec_"))
    digest = hmac.digest(key, f"{ident}.{sent}.".encode() + body, hashlib.sha256)
    expected = "v1," + base64.b64encode(digest).decode()
    return any(hmac.compare_digest(expected, sig) for sig in headers["webhook-signature"].split())
```

Any reply other than 2xx counts as failed. The same event can rarely arrive twice; store `webhook-id` and skip repeats.

## Behaviour

- **At least once delivery.** An accepted event is sent even if the server is killed at that moment. If the process dies after the request went out but before its result was written, the same request goes again.
- **Retries.** The default intervals are 5 s, 5 min, 30 min, 2 h, 5 h, 10 h, 14 h, each with up to 20% jitter. If the receiver's `Retry-After` is longer, it is followed.
- **A slow receiver does not hold up the others.** Each endpoint has its own queue and limit on concurrent requests. When the total limit is full, the queue that has waited longest goes first.
- **Dead addresses are closed.** If a receiver returns `410 Gone`, or no delivery succeeds for 5 days, the endpoint is disabled and the panel says why.
- **No requests to the internal network.** Only `https` and public IP addresses are accepted. The check is made after name resolution, so a domain later pointed at an internal address does not work either. Redirects are not followed.
- **No ordering guarantee.** A retried event can fall behind one published after it.

## How it works

All writes go through a single thread. Jobs waiting at that moment are gathered into one SQLite transaction, each runs in its own savepoint, the disk is `fsync`ed once for all of them and replies return only after that. The more concurrent requests, the more events share one `fsync`:

| Concurrent clients | Accepted events/s | p50 | p99 | Deliveries/s |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 351 | 2.3 ms | 5.9 ms | 350 |
| 8 | 2,561 | 2.5 ms | 8.6 ms | 2,551 |
| 64 | 7,661 | 8.4 ms | 19.5 ms | 7,273 |
| 256 | 11,999 | 21.4 ms | 36.9 ms | 6,837 |

i5-11400F, Windows 11. Client, server and receiver on the same machine, limit of 64 per endpoint. To measure on your machine: `cargo run --release --example yuk`.

The table was measured with 0.3. Because of encryption, 0.4 came out 7-16% lower on the same machine with 64 clients and more.

The dispatcher keeps in memory only the next delivery time of each endpoint and the requests in flight. The queue itself is in the database, so a restart needs no special recovery step.

## Tests

```sh
cargo test
```

[tests/oldurme.rs](tests/oldurme.rs) starts the server as a separate process, kills and restarts it 12 times while eight clients publish events, and checks that every accepted event reached the receiver. This test found two real bugs: the dispatcher was not told about a written event when the client dropped the connection, and a delivery read while the queue was full was skipped. Both have their own test. In a second test, one of two processes sharing a database is killed in turn, and the other must keep accepting and take over the dead one's endpoints.

[tests/ortak.rs](tests/ortak.rs) adds and removes servers under load. Since none of them crashes, every event has to reach every receiver exactly once.

## Limits

Servers must be on the same machine; there is no replication between machines. An event body is at most 256 KB. A user sees all endpoints; there are no per-endpoint permissions. 0.2 and earlier cannot open the same database together with the new version, so close the old one first when upgrading.

## License

[MIT](LICENSE)

---

# Türkçe

Webhook'larını imzalayıp gönderen ve yeniden deneyen, kendi sunucunda çalışan araç.

**[Windows için indir](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest/download/webhook-delivery.exe)**

[English](#webhook-delivery) · Türkçe

![Webhook Delivery, Türkçe arayüz](docs/screenshot-tr.webp)

Webhook teslim sunucusu. Uygulaman olayı bir kez kanca'ya yazar; hangi adreslere gideceği, imzalanması, alıcı kapalıysa yeniden denenmesi ve ne olup bittiğinin kaydı kanca'nın işidir.

Tek dosya çalışır, ayrı bir veritabanı ya da kuyruk istemez. Rust ile yazıldı, verileri SQLite'ta tutar.

## İndir

Windows için [webhook-delivery.exe](https://github.com/osmantugraseker35-lab/webhook-delivery/releases/latest/download/webhook-delivery.exe): kurulum istemez, çift tıklayınca sunucu başlar ve panel kendi penceresinde açılır. Pencereyi kapatınca sunucu da kapanır.

- Sunucu yalnızca `127.0.0.1` dinler. Adres pencere başlığında yazar; 8080 doluysa boş bir port seçilir ve sonraki açılışlarda o kullanılır.
- Panel üstündeki düğmeyle açık ve koyu tema arasında geçilir, seçim hatırlanır; seçmediysen sistem ayarına uyar.
- Panel anahtar sormaz. Kendi programından olay göndermek için **Yönetim** sayfasından "Uygulama" yetkili bir kullanıcı ekle, verilen anahtarı kullan.
- Kayıtlar `%LOCALAPPDATA%\osmantugraseker35-lab\kanca\` altında durur.
- Komut satırındaki gibi alıcılar `https` ve genel adres olmalı. Kendi makinendeki bir alıcıyı denemek için `KANCA_ALLOW_PRIVATE=true` ortam değişkenini ver.
- 0.4.0 ve 0.4.1 kendini güncelleyemez: yeni exe'yi bir kez elle indir. Kayıtlar yerinde kalır.
- Panel ve pencere İngilizce açılır; **Türkçe** düğmesi ya da `?lang=tr` ile değişir, seçim hatırlanır.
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
cargo install --git https://github.com/osmantugraseker35-lab/webhook-delivery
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
- 0.3 veritabanı ilk açılışta kendiliğinden şifrelenir, yarıda kesilirse bir sonraki açılışta sürer. Veritabanını başka bir program okurken eski düz metin silinemez; çalışan sunucu, okuyan kapanana kadar yeniden dener. Önce eski sürümleri kapat; sonra geri dönülemez. Daha önce alınmış yedekler ve diskin silinmiş blokları düz metin kalır.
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

## Lisans

[MIT](LICENSE)
