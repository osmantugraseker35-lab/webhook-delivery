"use strict";
(() => {
    const key = 'webhook-delivery:language';
    const url = new URL(location.href);
    const requested = url.searchParams.get('lang');
    let saved;
    try { saved = localStorage.getItem(key); } catch {}
    const lang = (requested === 'en' || requested === 'tr' ? requested : saved) === 'tr' ? 'tr' : 'en';
    document.documentElement.lang = lang;
    const labels = {
  "kanca": "Webhook Delivery",
  "Uç noktalar": "Endpoints",
  "Teslimler": "Deliveries",
  "Olay gönder": "Send event",
  "Yönetim": "Administration",
  "Çık": "Sign out",
  "Bu panel JavaScript ile çalışır.": "Enable JavaScript to use this panel.",
  "Bölümler": "Sections"
};
    if (lang === 'en') {
      const translate = value => {
        const text = value.trim();
        return Object.hasOwn(labels, text) ? value.replace(text, () => labels[text]) : value;
      };
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const node = walker.currentNode;
        if (!node.parentElement.closest('script,style,pre,code,textarea,[contenteditable]')) node.data = translate(node.data);
      }
      for (const attr of ['aria-label','title','placeholder','data-koyu','data-acik']) {
        for (const el of document.querySelectorAll('[' + attr + ']')) el.setAttribute(attr, translate(el.getAttribute(attr)));
      }
    }
    const theme = document.querySelector('#tema, button.tema, #theme');
    
    const button = document.createElement('button');
    button.type = 'button';
    button.className = false ? 'plain' : 'language-switch';
    button.textContent = lang === 'en' ? 'Türkçe' : 'English';
    button.lang = lang === 'en' ? 'tr' : 'en';
    button.onclick = () => {
      const next = button.lang;
      try { localStorage.setItem(key, next); } catch {}
      const current = new URL(location.href);
      current.searchParams.set('lang', next);
      location.assign(current.href);
    };
    const place = () => {
      const anchor = document.querySelector('.giris .tema, #ust .tema');
      if (anchor && anchor.previousElementSibling !== button) anchor.before(button);
    };
    new MutationObserver(place).observe(document.body, {childList: true, subtree: true});
    place();
  })();
"use strict";

const SAYFA = 50;
const YENILEME_MS = 3000;
const DURUM = {
  pending: ["Bekliyor", "bekliyor"],
  delivered: ["Teslim edildi", "iyi"],
  failed: [(document.documentElement.lang === "en" ? "Failed" : "Başarısız"), "kotu"],
};

const YETKI = {
  admin: [(document.documentElement.lang === "en" ? "Administrator" : "Yönetici"), "Her şeyi yapar, kullanıcıları yönetir"],
  editor: [(document.documentElement.lang === "en" ? "Editor" : "Düzenleyen"), "Uç noktaları yönetir, olay gönderir"],
  publisher: [(document.documentElement.lang === "en" ? "Application" : "Uygulama"), "Yalnızca olay gönderir"],
  viewer: [(document.documentElement.lang === "en" ? "Viewer" : "İzleyen"), "Yalnızca bakar, imza anahtarlarını göremez"],
};
const BOLUMLER = {
  admin: ["#/", "#/teslimler", "#/gonder", "#/yonetim"],
  editor: ["#/", "#/teslimler", "#/gonder"],
  publisher: ["#/gonder"],
  viewer: ["#/", "#/teslimler"],
};
const YAPTI = {
  "endpoint.add": "uç nokta ekledi",
  "endpoint.change": "uç noktayı değiştirdi",
  "endpoint.enable": "uç noktayı açtı",
  "endpoint.disable": "uç noktayı kapattı",
  "endpoint.delete": "uç noktayı sildi",
  "endpoint.secret": "imza anahtarına baktı",
  "endpoint.rotate": "imza anahtarını değiştirdi",
  "endpoint.retry": "başarısız teslimleri yeniden gönderdi",
  "delivery.retry": "teslimi yeniden gönderdi",
  "user.add": "kullanıcı ekledi",
  "user.change": "kullanıcıyı değiştirdi",
  "user.enable": "kullanıcıyı açtı",
  "user.disable": "kullanıcıyı kapattı",
  "user.rotate": "erişim anahtarını yeniledi",
  "user.delete": "kullanıcıyı sildi",
};

/** Giren kullanıcı. Sunucu her istekte yeniden denetler, burası yalnızca düğmeleri saklar. */
let ben = null;
const duzenler = () => ben.role === "admin" || ben.role === "editor";

const ana = document.getElementById("ana");
const ust = document.getElementById("ust");
const uyari = document.getElementById("uyari");

/** Metinler hep textContent ile konur, alıcının cevabındaki HTML çalışmaz. */
function h(etiket, ozellik = {}, ...cocuklar) {
  const e = document.createElement(etiket);
  for (const [ad, deger] of Object.entries(ozellik)) {
    if (ad.startsWith("on")) e.addEventListener(ad.slice(2), deger);
    else if (typeof deger === "boolean") e.toggleAttribute(ad, deger);
    else if (deger != null) e.setAttribute(ad, deger);
  }
  e.append(...cocuklar.flat().filter((c) => c != null));
  return e;
}

class Hata extends Error {}

async function istek(yol, yontem = "GET", govde) {
  let cevap;
  try {
    cevap = await fetch("/v1" + yol, {
      method: yontem,
      headers: { authorization: "Bearer " + sessionStorage.getItem("anahtar") },
      body: govde && JSON.stringify(govde),
    });
  } catch {
    throw new Hata("Sunucuya ulaşılamıyor.");
  }
  const veri = cevap.status === 204 ? null : await cevap.json().catch(() => null);
  if (cevap.status === 401) {
    cikis();
    ciz();
    throw new Hata(veri.error);
  }
  if (!cevap.ok) throw new Hata(veri?.error ?? `Sunucu ${cevap.status} döndürdü.`);
  return veri;
}

function uyar(metin) {
  uyari.textContent = metin ?? "";
  uyari.hidden = !metin;
}

/** Düğme işini bitirene kadar kapalı kalır, hatası üstte görünür. */
function dugme(metin, is, sinif) {
  return h("button", {
    type: "button",
    class: sinif,
    async onclick(olay) {
      const kendisi = olay.currentTarget;
      kendisi.disabled = true;
      try {
        await is(kendisi);
        uyar();
      } catch (hata) {
        uyar(hata.message);
      } finally {
        kendisi.disabled = false;
      }
    },
  }, metin);
}

const saat = new Intl.DateTimeFormat("tr", { dateStyle: "short", timeStyle: "medium", timeZone: "Europe/Istanbul" });
const zaman = (iso) => h("time", { datetime: iso }, saat.format(new Date(iso)));

function nezamandir(iso) {
  const dakika = Math.round((Date.now() - new Date(iso)) / 60_000);
  if (dakika < 1) return "Az önce hata verdi";
  if (dakika < 60) return `${dakika} dakikadır hata veriyor`;
  const saatler = Math.round(dakika / 60);
  return saatler < 48 ? `${saatler} saattir hata veriyor` : `${Math.round(saatler / 24)} gündür hata veriyor`;
}

// Giriş

function cikis() {
  sessionStorage.removeItem("anahtar");
  ben = null;
}

function girisSayfasi() {
  const kutu = h("input", { type: "password", autocomplete: "current-password", required: true });
  const form = h("form", {
    async onsubmit(olay) {
      olay.preventDefault();
      sessionStorage.setItem("anahtar", kutu.value);
      try {
        await istek("/me");
        uyar();
        await ciz();
      } catch (hata) {
        uyar(hata.message);
      }
    },
  }, h("label", {}, (document.documentElement.lang === "en" ? "Access key" : "Erişim anahtarı"), kutu, h("small", {}, (document.documentElement.lang === "en" ? "Use the key your administrator provided or the server’s KANCA_TOKEN value." : "Yöneticinin sana verdiği anahtar ya da sunucunun KANCA_TOKEN değeri."))),
  h("div", {}, h("button", { class: "ana" }, (document.documentElement.lang === "en" ? "Sign in" : "Gir"))));
  ana.replaceChildren(h("div", { class: "giris" }, h("h1", {}, "Webhook Delivery"), form, temaDugmesi()));
  kutu.focus();
}

// Uç noktalar

function durumYazisi(nokta) {
  if (!nokta.enabled) return h("span", { class: "soluk durum" }, `Kapalı: ${nokta.disabled_reason ?? "elle kapatıldı"}`);
  if (nokta.failing_since) return h("span", { class: "kotu durum" }, nezamandir(nokta.failing_since));
  return h("span", { class: "iyi durum" }, "Çalışıyor");
}

function noktaSatiri(nokta, yeni) {
  const yol = `/endpoints/${nokta.id}`;
  const anahtar = h("code", { class: "anahtar", hidden: true });
  const goster = (deger) => {
    anahtar.textContent = deger;
    anahtar.hidden = false;
  };
  if (yeni) goster(yeni.secret);
  const olaylar = nokta.events.length ? nokta.events.join(", ") : "Bütün olaylar";
  const bekleyen = nokta.pending ? `${nokta.pending} teslim bekliyor` : null;
  const form = noktaFormu(nokta);
  return h("section", { class: "nokta" },
    h("div", { class: "ust" },
      h("a", { class: "adres", href: `#/teslimler?endpoint=${nokta.id}` }, nokta.url), durumYazisi(nokta)),
    h("p", { class: "soluk" }, [nokta.description, olaylar, bekleyen].filter(Boolean).join(" · ")),
    ...(duzenler() ? [h("div", { class: "dugmeler" },
      nokta.enabled ? dugme("Deneme gönder", async () => {
        await istek(`${yol}/test`, "POST");
        location.hash = `#/teslimler?endpoint=${nokta.id}`;
      }) : null,
      dugme("Düzenle", async (kendisi) => {
        form.hidden = !form.hidden;
        kendisi.textContent = form.hidden ? "Düzenle" : (document.documentElement.lang === "en" ? "Cancel" : "Vazgeç");
        if (!form.hidden) form.querySelector("input").focus();
      }),
      dugme(nokta.enabled ? (document.documentElement.lang === "en" ? "Close" : "Kapat") : "Aç", async () => {
        await istek(yol, "PATCH", { enabled: !nokta.enabled });
        await noktalarSayfasi();
      }),
      dugme("Başarısızları yeniden gönder", async (kendisi) => {
        const { retried } = await istek(`${yol}/retry`, "POST");
        kendisi.textContent = retried ? `${retried} teslim sıraya kondu` : "Başarısız teslim yok";
      })),
    form,
    h("details", { open: Boolean(yeni) }, h("summary", {}, "İmza anahtarı ve silme"), h("div", { class: "dugmeler" },
      dugme("İmza anahtarını göster", async () => goster((await istek(`${yol}/secret`)).secret)),
      dugme("Anahtarı değiştir", async () => {
        if (!confirm("Yeni imza anahtarı üretilsin mi? Eskisi bir süre daha geçerli kalır.")) return;
        const yeni = await istek(`${yol}/secret/rotate`, "POST");
        goster(`${yeni.secret}\nEski anahtar ${saat.format(new Date(yeni.old_secret_valid_until))} tarihine kadar geçerli.`);
      }),
      dugme((document.documentElement.lang === "en" ? "Delete" : "Sil"), async () => {
        if (!confirm(`${nokta.url} ve bütün teslim geçmişi silinsin mi? Geri alınamaz.`)) return;
        await istek(yol, "DELETE");
        await noktalarSayfasi();
      }, "kotu")),
    anahtar)] : []));
}

/** Yeni uç nokta için boş, düzenlerken dolu gelir. */
function noktaFormu(nokta) {
  const adres = h("input", { type: "url", required: true, placeholder: "https://ornek.com/webhook", value: nokta?.url });
  const aciklama = h("input", { maxlength: "200", value: nokta?.description });
  const olaylar = h("input", { placeholder: "siparis.*, fatura.kesildi", value: nokta?.events.join(", ") });
  return h("form", {
    class: "ekle",
    hidden: true,
    async onsubmit(olay) {
      olay.preventDefault();
      try {
        const alanlar = {
          url: adres.value,
          description: aciklama.value,
          events: olaylar.value.split(",").map((o) => o.trim()).filter(Boolean),
        };
        const sonuc = nokta ? await istek(`/endpoints/${nokta.id}`, "PATCH", alanlar) : await istek("/endpoints", "POST", alanlar);
        uyar();
        await noktalarSayfasi(nokta ? undefined : sonuc);
      } catch (hata) {
        uyar(hata.message);
      }
    },
  },
  h("label", {}, "Adres", adres),
  h("label", {}, "Açıklama (isteğe bağlı)", aciklama),
  h("label", {}, "Olay türleri", olaylar, h("small", {}, "Virgülle ayır. Boş bırakırsan bütün olaylar gönderilir.")),
  h("div", {}, h("button", { class: "ana" }, (document.documentElement.lang === "en" ? "Save" : "Kaydet"))));
}

async function noktalarSayfasi(yeni) {
  const { data } = await istek("/endpoints");
  const form = noktaFormu();
  const ac = h("button", {
    type: "button",
    class: "ana",
    onclick() {
      form.hidden = !form.hidden;
      ac.textContent = form.hidden ? "Uç nokta ekle" : (document.documentElement.lang === "en" ? "Cancel" : "Vazgeç");
      form.querySelector("input").focus();
    },
  }, "Uç nokta ekle");
  ana.replaceChildren(
    h("div", { class: "baslik" }, h("h1", {}, (document.documentElement.lang === "en" ? "Endpoints" : "Uç noktalar")), duzenler() ? ac : null),
    form,
    ...(data.length ? data.map((n) => noktaSatiri(n, n.id === yeni?.id ? yeni : null)) : [h("p", { class: "soluk" }, duzenler() ? "Henüz uç nokta yok. Olayların gönderileceği ilk adresi ekle." : "Henüz uç nokta yok.")]),
  );
}

// Teslimler

function teslimSatiri(teslim, adresler) {
  const [yazi, sinif] = DURUM[teslim.status];
  const sonraki = teslim.next_attempt_at && teslim.attempts ? [", sonraki deneme ", zaman(teslim.next_attempt_at)] : null;
  return h("tr", {},
    h("td", {}, h("a", { href: `#/teslim/${teslim.id}` }, teslim.event_type)),
    h("td", { class: "uzun" }, adresler.get(teslim.endpoint_id) ?? teslim.endpoint_id,
      teslim.status !== "delivered" && teslim.last_result ? h("div", { class: "soluk" }, `Son sonuç: ${teslim.last_result}`, sonraki) : null),
    h("td", { class: sinif }, yazi),
    h("td", { class: "sayi" }, String(teslim.attempts), h("span", { class: "etiket" }, " deneme")),
    h("td", { class: "soluk" }, zaman(teslim.created_at)));
}

async function teslimlerSayfasi(parametreler) {
  const noktalar = (await istek("/endpoints")).data;
  const adresler = new Map(noktalar.map((n) => [n.id, n.url]));
  const secim = (ad, etiket, secenekler) => {
    const kutu = h("select", {
      onchange() {
        const yeni = new URLSearchParams(parametreler);
        if (kutu.value) yeni.set(ad, kutu.value);
        else yeni.delete(ad);
        location.hash = "#/teslimler" + (yeni.size ? `?${yeni}` : "");
      },
    }, secenekler.map(([deger, metin]) => h("option", { value: deger, selected: deger === (parametreler.get(ad) ?? "") }, metin)));
    return h("label", {}, etiket, kutu);
  };

  const govde = h("tbody");
  const bos = h("p", { class: "soluk", hidden: true }, "Bu süzgece uyan teslim yok.");
  let imlec = null;
  let eskiler = [];
  const sorgu = (ek) => `/deliveries?${new URLSearchParams({ ...Object.fromEntries(parametreler), limit: SAYFA, ...ek })}`;
  const daha = dugme("Daha eskileri göster", async () => {
    const sayfa = await istek(sorgu({ before: imlec }));
    imlec = sayfa.next_before;
    eskiler.push(...sayfa.data.map((t) => teslimSatiri(t, adresler)));
    govde.append(...eskiler.slice(-sayfa.data.length));
    daha.hidden = imlec == null;
  });

  const yenile = async () => {
    // Eski sayfalar açıldıysa liste kaymasın diye olduğu gibi bırakılır.
    if (eskiler.length) return;
    const sayfa = await istek(sorgu({}));
    // Klavyeyle gezen kullanıcının odağı satır yenilenince kaybolmasın.
    const odak = govde.contains(document.activeElement) ? document.activeElement.getAttribute("href") : null;
    imlec = sayfa.next_before;
    govde.replaceChildren(...sayfa.data.map((t) => teslimSatiri(t, adresler)));
    if (odak) govde.querySelector(`a[href="${odak}"]`)?.focus();
    bos.hidden = sayfa.data.length > 0;
    daha.hidden = imlec == null;
  };
  await yenile();
  ana.replaceChildren(
    h("div", { class: "baslik" }, h("h1", {}, (document.documentElement.lang === "en" ? "Deliveries" : "Teslimler"))),
    h("div", { class: "suzgec" },
      secim("status", "Durum", [["", "Hepsi"], ...Object.entries(DURUM).map(([k, [metin]]) => [k, metin])]),
      secim("endpoint", "Uç nokta", [["", "Hepsi"], ...adresler])),
    h("table", { class: "teslimler" },
      h("thead", {}, h("tr", {}, ["Olay", "Uç nokta", "Durum", "Deneme", "Oluşturuldu"].map((b) =>
        h("th", { scope: "col", class: b === "Deneme" ? "sayi" : null }, b)))),
      govde),
    bos, daha);
  return yenile;
}

function bicimle(json) {
  try {
    return JSON.stringify(JSON.parse(json), null, 2);
  } catch {
    return json;
  }
}

async function teslimSayfasi(id) {
  const teslim = await istek(`/deliveries/${id}`);
  const [yazi, sinif] = DURUM[teslim.status];
  ana.replaceChildren(
    h("div", { class: "baslik" }, h("h1", {}, teslim.event_type),
      duzenler() ? dugme("Yeniden gönder", async () => {
        await istek(`/deliveries/${id}/retry`, "POST");
        await teslimSayfasi(id);
      }, "ana") : null),
    h("dl", {},
      h("dt", {}, "Durum"), h("dd", { class: sinif }, yazi),
      h("dt", {}, "Adres"), h("dd", {}, h("a", { href: `#/teslimler?endpoint=${teslim.endpoint_id}` }, teslim.url)),
      h("dt", {}, "Olay kimliği"), h("dd", {}, h("code", {}, teslim.event_id)),
      h("dt", {}, "Oluşturuldu"), h("dd", {}, zaman(teslim.created_at)),
      ...(teslim.next_attempt_at ? [h("dt", {}, "Sıradaki deneme"), h("dd", {}, zaman(teslim.next_attempt_at))] : [])),
    h("h2", {}, "Denemeler"),
    teslim.history.length
      ? h("div", { class: "kaydir" }, h("table", {},
        h("thead", {}, h("tr", {}, ["Zaman", "Süre", "Sonuç", "Alıcının cevabı"].map((b) => h("th", { scope: "col" }, b)))),
        h("tbody", {}, teslim.history.map((d) => h("tr", {},
          h("td", {}, zaman(d.at)),
          h("td", {}, `${d.duration_ms} ms`),
          h("td", { class: d.status >= 200 && d.status < 300 ? "iyi" : "kotu" }, d.error ?? `HTTP ${d.status}`),
          h("td", { class: "uzun" }, d.response ?? h("span", { class: "soluk" }, "Boş")))))))
      : h("p", { class: "soluk" }, "Henüz denenmedi."),
    h("h2", {}, "Gönderilen gövde"),
    h("pre", {}, bicimle(teslim.body)));
  return () => (teslim.status === "pending" ? teslimSayfasi(id) : null);
}

// Olay gönderme

// Yazılan olay yalnızca bellekte durur, tarayıcının depolaması diske düz metin yazardı.
let taslak = { tur: "siparis.odendi", veri: JSON.stringify({ siparis: 4821, tutar: 249.9 }, null, 2) };

function gonderSayfasi() {
  const tur = h("input", { required: true, value: taslak.tur, spellcheck: "false", autocapitalize: "off" });
  const veri = h("textarea", { rows: "8", spellcheck: "false" });
  veri.value = taslak.veri;
  const sonuc = h("p", { role: "status" });
  const oku = () => {
    try {
      return { type: tur.value.trim(), data: JSON.parse(veri.value) };
    } catch {
      veri.focus();
      throw new Hata("Veri geçerli bir JSON değil. Metinler çift tırnak içinde olmalı, son virgül olmamalı.");
    }
  };
  const form = h("form", {
    class: "ekle",
    async onsubmit(olay) {
      olay.preventDefault();
      try {
        const { deliveries } = await istek("/events", "POST", oku());
        taslak = { tur: tur.value, veri: veri.value };
        uyar();
        sonuc.replaceChildren(...(deliveries
          ? [`${deliveries} uç noktaya gönderiliyor. `, ben.role === "publisher" ? "" : h("a", { href: "#/teslimler" }, "Teslimlere bak")]
          : ["Kabul edildi ama bu türü bekleyen açık bir uç nokta yok."]));
      } catch (hata) {
        uyar(hata.message);
      }
    },
  },
  h("label", {}, "Olay türü", tur, h("small", {}, ben.events.length
    ? `Bu anahtarla şunlar gönderilebilir: ${ben.events.join(", ")}`
    : "Noktayla ayrılır. siparis.* bekleyen uç noktalara siparis.odendi de gider.")),
  h("label", {}, "Veri (JSON)", veri),
  h("div", { class: "dugmeler" },
    h("button", { class: "ana" }, (document.documentElement.lang === "en" ? "Send" : "Gönder")),
    dugme("curl komutunu kopyala", async (kendisi) => {
      const govde = JSON.stringify(oku()).replaceAll("'", "'\\''");
      await navigator.clipboard.writeText(`curl ${location.origin}/v1/events -H "Authorization: Bearer $KANCA_TOKEN" -d '${govde}'`);
      kendisi.textContent = "Kopyalandı";
      setTimeout(() => (kendisi.textContent = "curl komutunu kopyala"), 1500);
    })),
  sonuc);
  ana.replaceChildren(h("div", { class: "baslik" }, h("h1", {}, (document.documentElement.lang === "en" ? "Send event" : "Olay gönder"))), form);
}

// Yönetim

/** Yeni kullanıcı için boş, düzenlerken dolu gelir. */
function kullaniciFormu(kisi, bitince) {
  const ad = h("input", { required: true, maxlength: "60", value: kisi?.name, placeholder: "Ayşe ya da mağaza uygulaması" });
  const yetki = h("select", { onchange: () => sigdir() },
    Object.entries(YETKI).map(([k, [adi, ne]]) => h("option", { value: k, selected: k === (kisi?.role ?? "publisher") }, `${adi}: ${ne}`)));
  const olaylar = h("input", { placeholder: "siparis.*", value: kisi?.events.join(", ") });
  const olayKutusu = h("label", {}, "Gönderebileceği olay türleri", olaylar, h("small", {}, "Virgülle ayır. Boş bırakırsan hepsini gönderebilir."));
  const sigdir = () => (olayKutusu.hidden = yetki.value === "viewer");
  sigdir();
  return h("form", {
    class: "ekle",
    hidden: true,
    async onsubmit(olay) {
      olay.preventDefault();
      const alanlar = { name: ad.value, role: yetki.value, events: olaylar.value.split(",").map((o) => o.trim()).filter(Boolean) };
      try {
        const sonuc = await istek(kisi ? `/users/${kisi.id}` : "/users", kisi ? "PATCH" : "POST", alanlar);
        uyar();
        await bitince(kisi ? undefined : sonuc);
      } catch (hata) {
        uyar(hata.message);
      }
    },
  }, h("label", {}, "Ad", ad), h("label", {}, "Yetki", yetki), olayKutusu, h("div", {}, h("button", { class: "ana" }, (document.documentElement.lang === "en" ? "Save" : "Kaydet"))));
}

function anahtarKutusu(anahtar) {
  return h("div", {}, h("p", {}, "Erişim anahtarı yalnızca şimdi görünür, kopyalayıp sakla."),
    h("code", { class: "anahtar" }, anahtar),
    h("div", { class: "dugmeler" }, dugme((document.documentElement.lang === "en" ? "Copy" : "Kopyala"), async (kendisi) => {
      await navigator.clipboard.writeText(anahtar);
      kendisi.textContent = "Kopyalandı";
    })));
}

function kullaniciSatiri(kisi, yeni) {
  const yol = `/users/${kisi.id}`;
  const form = kullaniciFormu(kisi, yonetimSayfasi);
  const kutu = h("div", {}, yeni ? anahtarKutusu(yeni.token) : null);
  const bilgi = [YETKI[kisi.role][0], kisi.events.length ? kisi.events.join(", ") : null, `anahtarı …${kisi.token_ending}`];
  return h("section", { class: "nokta" },
    h("div", { class: "ust" }, h("strong", { class: "adres" }, kisi.name), kisi.enabled
      ? h("span", { class: "soluk durum" }, ...(kisi.last_used_at ? ["Son kullanım ", zaman(kisi.last_used_at)] : ["Hiç kullanılmadı"]))
      : h("span", { class: "kotu durum" }, (document.documentElement.lang === "en" ? "Disabled" : "Kapalı"))),
    h("p", { class: "soluk" }, bilgi.filter(Boolean).join(" · ")),
    h("div", { class: "dugmeler" },
      dugme("Düzenle", async (kendisi) => {
        form.hidden = !form.hidden;
        kendisi.textContent = form.hidden ? "Düzenle" : (document.documentElement.lang === "en" ? "Cancel" : "Vazgeç");
        if (!form.hidden) form.querySelector("input").focus();
      }),
      dugme("Anahtarı yenile", async () => {
        if (!confirm(`${kisi.name} için yeni anahtar üretilsin mi? Eskisi hemen geçersiz olur.`)) return;
        kutu.replaceChildren(anahtarKutusu((await istek(`${yol}/token/rotate`, "POST")).token));
      }),
      dugme(kisi.enabled ? (document.documentElement.lang === "en" ? "Close" : "Kapat") : "Aç", async () => {
        await istek(yol, "PATCH", { enabled: !kisi.enabled });
        await yonetimSayfasi();
      }),
      dugme((document.documentElement.lang === "en" ? "Delete" : "Sil"), async () => {
        if (!confirm(`${kisi.name} silinsin mi? Anahtarı hemen geçersiz olur.`)) return;
        await istek(yol, "DELETE");
        await yonetimSayfasi();
      }, "kotu")),
    form, kutu);
}

const kayitSatiri = (k) => h("tr", {},
  h("td", { class: "soluk" }, zaman(k.at)),
  h("td", {}, h("strong", {}, k.user), ` ${YAPTI[k.action] ?? k.action}`),
  h("td", { class: "uzun" }, k.action.startsWith("delivery.") ? h("a", { href: `#/teslim/${k.target}` }, `Teslim ${k.target}`) : k.target));

async function yonetimSayfasi(yeni) {
  const [kisiler, sunucular, kayit] = await Promise.all([istek("/users"), istek("/servers"), istek("/log?limit=20")]);
  const form = kullaniciFormu(null, yonetimSayfasi);
  const ac = h("button", {
    type: "button",
    class: "ana",
    onclick() {
      form.hidden = !form.hidden;
      ac.textContent = form.hidden ? "Kullanıcı ekle" : (document.documentElement.lang === "en" ? "Cancel" : "Vazgeç");
      if (!form.hidden) form.querySelector("input").focus();
    },
  }, "Kullanıcı ekle");
  const govde = h("tbody", {}, kayit.data.map(kayitSatiri));
  let imlec = kayit.next_before;
  const daha = dugme("Daha eskileri göster", async () => {
    const sayfa = await istek(`/log?limit=50&before=${imlec}`);
    govde.append(...sayfa.data.map(kayitSatiri));
    imlec = sayfa.next_before;
    daha.hidden = imlec == null;
  });
  daha.hidden = imlec == null;
  ana.replaceChildren(
    h("div", { class: "baslik" }, h("h1", {}, "Kullanıcılar"), ac),
    form,
    ...(kisiler.data.length ? kisiler.data.map((k) => kullaniciSatiri(k, k.id === yeni?.id ? yeni : null))
      : [h("p", { class: "soluk" }, "Henüz kullanıcı yok. Her uygulamaya ve kişiye ayrı anahtar verirsen birini kapatmak ötekileri etkilemez.")]),
    h("h2", {}, "Sunucular"),
    h("div", { class: "kaydir" }, h("table", {},
      h("thead", {}, h("tr", {}, ["Sunucu", "Uç nokta", "Açıldığı zaman"].map((b) => h("th", { scope: "col", class: b === "Uç nokta" ? "sayi" : null }, b)))),
      h("tbody", {}, sunucular.data.map((s) => h("tr", {},
        h("td", {}, s.name, s.id === sunucular.this ? h("span", { class: "soluk" }, " (bu sayfayı açan)") : null),
        h("td", { class: "sayi" }, String(s.endpoints)),
        h("td", { class: "soluk" }, zaman(s.started_at))))))),
    h("h2", {}, "Kim ne yaptı"),
    kayit.data.length ? h("div", { class: "kaydir" }, h("table", {}, govde)) : h("p", { class: "soluk" }, "Henüz bir değişiklik yapılmadı."),
    daha);
}

// Yönlendirme

let sayac = 0;
let zamanlayici;

async function ciz() {
  clearTimeout(zamanlayici);
  const benim = ++sayac;
  if (sessionStorage.getItem("anahtar") == null) {
    ust.hidden = true;
    return girisSayfasi();
  }
  if (!ben) {
    try {
      ben = await istek("/me");
    } catch (hata) {
      if (sessionStorage.getItem("anahtar") == null) return;
      uyar(hata.message);
      return ana.replaceChildren(h("p", {}, "Sayfa yüklenemedi."), dugme("Yeniden dene", ciz));
    }
    if (benim !== sayac) return;
  }
  ust.hidden = false;
  document.getElementById("kim").textContent = ben.name;

  const [yol, sorgu] = location.hash.replace(/^#/, "").split("?");
  const teslimler = yol.startsWith("/teslim");
  const acik = BOLUMLER[ben.role];
  const istenen = teslimler ? "#/teslimler" : yol === "/gonder" || yol === "/yonetim" ? `#${yol}` : "#/";
  const bolum = acik.includes(istenen) ? istenen : acik[0];
  for (const bag of ust.querySelectorAll("nav a")) {
    bag.hidden = !acik.includes(bag.getAttribute("href"));
    if (bag.getAttribute("href") === bolum) bag.setAttribute("aria-current", "page");
    else bag.removeAttribute("aria-current");
  }
  try {
    const kimlik = yol.match(/^\/teslim\/(\d+)$/)?.[1];
    const yenile = bolum === "#/teslimler"
      ? await (kimlik ? teslimSayfasi(kimlik) : teslimlerSayfasi(new URLSearchParams(sorgu)))
      : await { "#/gonder": gonderSayfasi, "#/yonetim": yonetimSayfasi, "#/": noktalarSayfasi }[bolum]();
    uyar();
    if (yenile) tekrarla(benim, yenile);
  } catch (hata) {
    if (sessionStorage.getItem("anahtar") == null) return;
    uyar(hata.message);
    ana.replaceChildren(h("p", {}, "Sayfa yüklenemedi."), dugme("Yeniden dene", ciz));
  }
}

function tekrarla(benim, yenile) {
  zamanlayici = setTimeout(async () => {
    if (benim !== sayac) return;
    try {
      if (!document.hidden) await yenile();
      uyar();
    } catch (hata) {
      uyar(hata.message);
    }
    if (benim === sayac) tekrarla(benim, yenile);
  }, YENILEME_MS);
}

document.getElementById("cik").before(temaDugmesi());
document.getElementById("cik").addEventListener("click", () => {
  cikis();
  uyar();
  ciz();
});
/** `--dene` paneli anahtarıyla açar. Anahtar adres çubuğunda kalmaz. */
function baglantidanGir() {
  const anahtar = /^#anahtar=(.+)$/.exec(location.hash)?.[1];
  if (!anahtar) return;
  ben = null;
  sessionStorage.setItem("anahtar", decodeURIComponent(anahtar));
  history.replaceState(null, "", "#/teslimler");
}
addEventListener("hashchange", () => {
  baglantidanGir();
  ciz().then(() => ana.focus({ preventScroll: true }));
  scrollTo(0, 0);
});
baglantidanGir();
ciz();
