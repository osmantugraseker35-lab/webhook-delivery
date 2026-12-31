"use strict";

const SAYFA = 50;
const YENILEME_MS = 3000;
const DURUM = {
  pending: [t("Bekliyor"), "bekliyor"],
  delivered: [t("Teslim edildi"), "iyi"],
  failed: [t("Başarısız"), "kotu"],
};

const YETKI = {
  admin: [t("Yönetici"), t("Her şeyi yapar, kullanıcıları yönetir")],
  editor: [t("Düzenleyen"), t("Uç noktaları yönetir, olay gönderir")],
  publisher: [t("Uygulama"), t("Yalnızca olay gönderir")],
  viewer: [t("İzleyen"), t("Yalnızca bakar, imza anahtarlarını göremez")],
};
const BOLUMLER = {
  admin: ["#/", "#/teslimler", "#/gonder", "#/yonetim"],
  editor: ["#/", "#/teslimler", "#/gonder"],
  publisher: ["#/gonder"],
  viewer: ["#/", "#/teslimler"],
};
const YAPTI = {
  "endpoint.add": t("uç nokta ekledi"),
  "endpoint.change": t("uç noktayı değiştirdi"),
  "endpoint.enable": t("uç noktayı açtı"),
  "endpoint.disable": t("uç noktayı kapattı"),
  "endpoint.delete": t("uç noktayı sildi"),
  "endpoint.secret": t("imza anahtarına baktı"),
  "endpoint.rotate": t("imza anahtarını değiştirdi"),
  "endpoint.retry": t("başarısız teslimleri yeniden gönderdi"),
  "delivery.retry": t("teslimi yeniden gönderdi"),
  "user.add": t("kullanıcı ekledi"),
  "user.change": t("kullanıcıyı değiştirdi"),
  "user.enable": t("kullanıcıyı açtı"),
  "user.disable": t("kullanıcıyı kapattı"),
  "user.rotate": t("erişim anahtarını yeniledi"),
  "user.delete": t("kullanıcıyı sildi"),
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
    throw new Hata(t("Sunucuya ulaşılamıyor."));
  }
  const veri = cevap.status === 204 ? null : await cevap.json().catch(() => null);
  if (cevap.status === 401) {
    cikis();
    ciz();
    throw new Hata(cevir(veri.error));
  }
  if (!cevap.ok) throw new Hata(cevir(veri?.error) ?? t("Sunucu {0} döndürdü.", cevap.status));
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

const saat = new Intl.DateTimeFormat(dil, { dateStyle: "short", timeStyle: "medium", timeZone: "Europe/Istanbul" });
const zaman = (iso) => h("time", { datetime: iso }, saat.format(new Date(iso)));

function nezamandir(iso) {
  const dakika = Math.round((Date.now() - new Date(iso)) / 60_000);
  if (dakika < 1) return t("Az önce hata verdi");
  if (dakika < 60) return t("{0} dakikadır hata veriyor", dakika);
  const saatler = Math.round(dakika / 60);
  return saatler < 48 ? t("{0} saattir hata veriyor", saatler) : t("{0} gündür hata veriyor", Math.round(saatler / 24));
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
  }, h("label", {}, t("Erişim anahtarı"), kutu, h("small", {}, t("Yöneticinin sana verdiği anahtar ya da sunucunun KANCA_TOKEN değeri."))),
  h("div", {}, h("button", { class: "ana" }, t("Gir"))));
  ana.replaceChildren(h("div", { class: "giris" }, h("h1", {}, t("kanca")), form, h("div", { class: "dugmeler" }, dilDugmesi(), temaDugmesi())));
  kutu.focus();
}

// Uç noktalar

function durumYazisi(nokta) {
  if (!nokta.enabled) return h("span", { class: "soluk durum" }, t("Kapalı: {0}", cevir(nokta.disabled_reason ?? "elle kapatıldı")));
  if (nokta.failing_since) return h("span", { class: "kotu durum" }, nezamandir(nokta.failing_since));
  return h("span", { class: "iyi durum" }, t("Çalışıyor"));
}

function noktaSatiri(nokta, yeni) {
  const yol = `/endpoints/${nokta.id}`;
  const anahtar = h("code", { class: "anahtar", hidden: true });
  const goster = (deger) => {
    anahtar.textContent = deger;
    anahtar.hidden = false;
  };
  if (yeni) goster(yeni.secret);
  const olaylar = nokta.events.length ? nokta.events.join(", ") : t("Bütün olaylar");
  const bekleyen = nokta.pending ? t("Bekleyen teslim: {0}", nokta.pending) : null;
  const form = noktaFormu(nokta);
  return h("section", { class: "nokta" },
    h("div", { class: "ust" },
      h("a", { class: "adres", href: `#/teslimler?endpoint=${nokta.id}` }, nokta.url), durumYazisi(nokta)),
    h("p", { class: "soluk" }, [nokta.description, olaylar, bekleyen].filter(Boolean).join(" · ")),
    ...(duzenler() ? [h("div", { class: "dugmeler" },
      nokta.enabled ? dugme(t("Deneme gönder"), async () => {
        await istek(`${yol}/test`, "POST");
        location.hash = `#/teslimler?endpoint=${nokta.id}`;
      }) : null,
      dugme(t("Düzenle"), async (kendisi) => {
        form.hidden = !form.hidden;
        kendisi.textContent = form.hidden ? t("Düzenle") : t("Vazgeç");
        if (!form.hidden) form.querySelector("input").focus();
      }),
      dugme(nokta.enabled ? t("Kapat") : t("Aç"), async () => {
        await istek(yol, "PATCH", { enabled: !nokta.enabled });
        await noktalarSayfasi();
      }),
      dugme(t("Başarısızları yeniden gönder"), async (kendisi) => {
        const { retried } = await istek(`${yol}/retry`, "POST");
        kendisi.textContent = retried ? t("Sıraya konan teslim: {0}", retried) : t("Başarısız teslim yok");
      })),
    form,
    h("details", { open: Boolean(yeni) }, h("summary", {}, t("İmza anahtarı ve silme")), h("div", { class: "dugmeler" },
      dugme(t("İmza anahtarını göster"), async () => goster((await istek(`${yol}/secret`)).secret)),
      dugme(t("Anahtarı değiştir"), async () => {
        if (!confirm(t("Yeni imza anahtarı üretilsin mi? Eskisi bir süre daha geçerli kalır."))) return;
        const yeni = await istek(`${yol}/secret/rotate`, "POST");
        goster(`${yeni.secret}\n${t("Eski anahtar {0} tarihine kadar geçerli.", saat.format(new Date(yeni.old_secret_valid_until)))}`);
      }),
      dugme(t("Sil"), async () => {
        if (!confirm(t("{0} ve bütün teslim geçmişi silinsin mi? Geri alınamaz.", nokta.url))) return;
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
  h("label", {}, t("Adres"), adres),
  h("label", {}, t("Açıklama (isteğe bağlı)"), aciklama),
  h("label", {}, t("Olay türleri"), olaylar, h("small", {}, t("Virgülle ayır. Boş bırakırsan bütün olaylar gönderilir."))),
  h("div", {}, h("button", { class: "ana" }, t("Kaydet"))));
}

async function noktalarSayfasi(yeni) {
  const { data } = await istek("/endpoints");
  const form = noktaFormu();
  const ac = h("button", {
    type: "button",
    class: "ana",
    onclick() {
      form.hidden = !form.hidden;
      ac.textContent = form.hidden ? t("Uç nokta ekle") : t("Vazgeç");
      form.querySelector("input").focus();
    },
  }, t("Uç nokta ekle"));
  ana.replaceChildren(
    h("div", { class: "baslik" }, h("h1", {}, t("Uç noktalar")), duzenler() ? ac : null),
    form,
    ...(data.length ? data.map((n) => noktaSatiri(n, n.id === yeni?.id ? yeni : null)) : [h("p", { class: "soluk" }, duzenler() ? t("Henüz uç nokta yok. Olayların gönderileceği ilk adresi ekle.") : t("Henüz uç nokta yok."))]),
  );
}

// Teslimler

function teslimSatiri(teslim, adresler) {
  const [yazi, sinif] = DURUM[teslim.status];
  const sonraki = teslim.next_attempt_at && teslim.attempts ? [t(", sonraki deneme "), zaman(teslim.next_attempt_at)] : null;
  return h("tr", {},
    h("td", {}, h("a", { href: `#/teslim/${teslim.id}` }, teslim.event_type)),
    h("td", { class: "uzun" }, adresler.get(teslim.endpoint_id) ?? teslim.endpoint_id,
      teslim.status !== "delivered" && teslim.last_result ? h("div", { class: "soluk" }, t("Son sonuç: {0}", cevir(teslim.last_result)), sonraki) : null),
    h("td", { class: sinif }, yazi),
    h("td", { class: "sayi" }, String(teslim.attempts), h("span", { class: "etiket" }, t(" deneme"))),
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
  const bos = h("p", { class: "soluk", hidden: true }, t("Bu süzgece uyan teslim yok."));
  let imlec = null;
  let eskiler = [];
  const sorgu = (ek) => `/deliveries?${new URLSearchParams({ ...Object.fromEntries(parametreler), limit: SAYFA, ...ek })}`;
  const daha = dugme(t("Daha eskileri göster"), async () => {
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
    h("div", { class: "baslik" }, h("h1", {}, t("Teslimler"))),
    h("div", { class: "suzgec" },
      secim("status", t("Durum"), [["", t("Hepsi")], ...Object.entries(DURUM).map(([k, [metin]]) => [k, metin])]),
      secim("endpoint", t("Uç nokta"), [["", t("Hepsi")], ...adresler])),
    h("table", { class: "teslimler" },
      h("thead", {}, h("tr", {}, [t("Olay"), t("Uç nokta"), t("Durum"), t("Deneme"), t("Oluşturuldu")].map((b) =>
        h("th", { scope: "col", class: b === t("Deneme") ? "sayi" : null }, b)))),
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
      duzenler() ? dugme(t("Yeniden gönder"), async () => {
        await istek(`/deliveries/${id}/retry`, "POST");
        await teslimSayfasi(id);
      }, "ana") : null),
    h("dl", {},
      h("dt", {}, t("Durum")), h("dd", { class: sinif }, yazi),
      h("dt", {}, t("Adres")), h("dd", {}, h("a", { href: `#/teslimler?endpoint=${teslim.endpoint_id}` }, teslim.url)),
      h("dt", {}, t("Olay kimliği")), h("dd", {}, h("code", {}, teslim.event_id)),
      h("dt", {}, t("Oluşturuldu")), h("dd", {}, zaman(teslim.created_at)),
      ...(teslim.next_attempt_at ? [h("dt", {}, t("Sıradaki deneme")), h("dd", {}, zaman(teslim.next_attempt_at))] : [])),
    h("h2", {}, t("Denemeler")),
    teslim.history.length
      ? h("div", { class: "kaydir" }, h("table", {},
        h("thead", {}, h("tr", {}, [t("Zaman"), t("Süre"), t("Sonuç"), t("Alıcının cevabı")].map((b) => h("th", { scope: "col" }, b)))),
        h("tbody", {}, teslim.history.map((d) => h("tr", {},
          h("td", {}, zaman(d.at)),
          h("td", {}, `${d.duration_ms} ms`),
          h("td", { class: d.status >= 200 && d.status < 300 ? "iyi" : "kotu" }, cevir(d.error) ?? `HTTP ${d.status}`),
          h("td", { class: "uzun" }, d.response ?? h("span", { class: "soluk" }, t("Boş"))))))))
      : h("p", { class: "soluk" }, t("Henüz denenmedi.")),
    h("h2", {}, t("Gönderilen gövde")),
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
      throw new Hata(t("Veri geçerli bir JSON değil. Metinler çift tırnak içinde olmalı, son virgül olmamalı."));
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
          ? [t("Uç noktaya gönderiliyor: {0}. ", deliveries), ben.role === "publisher" ? "" : h("a", { href: "#/teslimler" }, t("Teslimlere bak"))]
          : [t("Kabul edildi ama bu türü bekleyen açık bir uç nokta yok.")]));
      } catch (hata) {
        uyar(hata.message);
      }
    },
  },
  h("label", {}, t("Olay türü"), tur, h("small", {}, ben.events.length
    ? t("Bu anahtarla şunlar gönderilebilir: {0}", ben.events.join(", "))
    : t("Noktayla ayrılır. siparis.* bekleyen uç noktalara siparis.odendi de gider."))),
  h("label", {}, t("Veri (JSON)"), veri),
  h("div", { class: "dugmeler" },
    h("button", { class: "ana" }, t("Gönder")),
    dugme(t("curl komutunu kopyala"), async (kendisi) => {
      const govde = JSON.stringify(oku()).replaceAll("'", "'\\''");
      await navigator.clipboard.writeText(`curl ${location.origin}/v1/events -H "Authorization: Bearer $KANCA_TOKEN" -d '${govde}'`);
      kendisi.textContent = t("Kopyalandı");
      setTimeout(() => (kendisi.textContent = t("curl komutunu kopyala")), 1500);
    })),
  sonuc);
  ana.replaceChildren(h("div", { class: "baslik" }, h("h1", {}, t("Olay gönder"))), form);
}

// Yönetim

/** Yeni kullanıcı için boş, düzenlerken dolu gelir. */
function kullaniciFormu(kisi, bitince) {
  const ad = h("input", { required: true, maxlength: "60", value: kisi?.name, placeholder: t("Ayşe ya da mağaza uygulaması") });
  const yetki = h("select", { onchange: () => sigdir() },
    Object.entries(YETKI).map(([k, [adi, ne]]) => h("option", { value: k, selected: k === (kisi?.role ?? "publisher") }, `${adi}: ${ne}`)));
  const olaylar = h("input", { placeholder: "siparis.*", value: kisi?.events.join(", ") });
  const olayKutusu = h("label", {}, t("Gönderebileceği olay türleri"), olaylar, h("small", {}, t("Virgülle ayır. Boş bırakırsan hepsini gönderebilir.")));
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
  }, h("label", {}, t("Ad"), ad), h("label", {}, t("Yetki"), yetki), olayKutusu, h("div", {}, h("button", { class: "ana" }, t("Kaydet"))));
}

function anahtarKutusu(anahtar) {
  return h("div", {}, h("p", {}, t("Erişim anahtarı yalnızca şimdi görünür, kopyalayıp sakla.")),
    h("code", { class: "anahtar" }, anahtar),
    h("div", { class: "dugmeler" }, dugme(t("Kopyala"), async (kendisi) => {
      await navigator.clipboard.writeText(anahtar);
      kendisi.textContent = t("Kopyalandı");
    })));
}

function kullaniciSatiri(kisi, yeni) {
  const yol = `/users/${kisi.id}`;
  const form = kullaniciFormu(kisi, yonetimSayfasi);
  const kutu = h("div", {}, yeni ? anahtarKutusu(yeni.token) : null);
  const bilgi = [YETKI[kisi.role][0], kisi.events.length ? kisi.events.join(", ") : null, t("anahtarı …{0}", kisi.token_ending)];
  return h("section", { class: "nokta" },
    h("div", { class: "ust" }, h("strong", { class: "adres" }, kisi.name), kisi.enabled
      ? h("span", { class: "soluk durum" }, ...(kisi.last_used_at ? [t("Son kullanım "), zaman(kisi.last_used_at)] : [t("Hiç kullanılmadı")]))
      : h("span", { class: "kotu durum" }, t("Kapalı"))),
    h("p", { class: "soluk" }, bilgi.filter(Boolean).join(" · ")),
    h("div", { class: "dugmeler" },
      dugme(t("Düzenle"), async (kendisi) => {
        form.hidden = !form.hidden;
        kendisi.textContent = form.hidden ? t("Düzenle") : t("Vazgeç");
        if (!form.hidden) form.querySelector("input").focus();
      }),
      dugme(t("Anahtarı yenile"), async () => {
        if (!confirm(t("{0} için yeni anahtar üretilsin mi? Eskisi hemen geçersiz olur.", kisi.name))) return;
        kutu.replaceChildren(anahtarKutusu((await istek(`${yol}/token/rotate`, "POST")).token));
      }),
      dugme(kisi.enabled ? t("Kapat") : t("Aç"), async () => {
        await istek(yol, "PATCH", { enabled: !kisi.enabled });
        await yonetimSayfasi();
      }),
      dugme(t("Sil"), async () => {
        if (!confirm(t("{0} silinsin mi? Anahtarı hemen geçersiz olur.", kisi.name))) return;
        await istek(yol, "DELETE");
        await yonetimSayfasi();
      }, "kotu")),
    form, kutu);
}

const kayitSatiri = (k) => h("tr", {},
  h("td", { class: "soluk" }, zaman(k.at)),
  h("td", {}, h("strong", {}, k.user), ` ${YAPTI[k.action] ?? k.action}`),
  h("td", { class: "uzun" }, k.action.startsWith("delivery.") ? h("a", { href: `#/teslim/${k.target}` }, t("Teslim {0}", k.target)) : k.target));

async function yonetimSayfasi(yeni) {
  const [kisiler, sunucular, kayit] = await Promise.all([istek("/users"), istek("/servers"), istek("/log?limit=20")]);
  const form = kullaniciFormu(null, yonetimSayfasi);
  const ac = h("button", {
    type: "button",
    class: "ana",
    onclick() {
      form.hidden = !form.hidden;
      ac.textContent = form.hidden ? t("Kullanıcı ekle") : t("Vazgeç");
      if (!form.hidden) form.querySelector("input").focus();
    },
  }, t("Kullanıcı ekle"));
  const govde = h("tbody", {}, kayit.data.map(kayitSatiri));
  let imlec = kayit.next_before;
  const daha = dugme(t("Daha eskileri göster"), async () => {
    const sayfa = await istek(`/log?limit=50&before=${imlec}`);
    govde.append(...sayfa.data.map(kayitSatiri));
    imlec = sayfa.next_before;
    daha.hidden = imlec == null;
  });
  daha.hidden = imlec == null;
  ana.replaceChildren(
    h("div", { class: "baslik" }, h("h1", {}, t("Kullanıcılar")), ac),
    form,
    ...(kisiler.data.length ? kisiler.data.map((k) => kullaniciSatiri(k, k.id === yeni?.id ? yeni : null))
      : [h("p", { class: "soluk" }, t("Henüz kullanıcı yok. Her uygulamaya ve kişiye ayrı anahtar verirsen birini kapatmak ötekileri etkilemez."))]),
    h("h2", {}, t("Sunucular")),
    h("div", { class: "kaydir" }, h("table", {},
      h("thead", {}, h("tr", {}, [t("Sunucu"), t("Uç nokta"), t("Açıldığı zaman")].map((b) => h("th", { scope: "col", class: b === t("Uç nokta") ? "sayi" : null }, b)))),
      h("tbody", {}, sunucular.data.map((s) => h("tr", {},
        h("td", {}, s.name, s.id === sunucular.this ? h("span", { class: "soluk" }, t(" (bu sayfayı açan)")) : null),
        h("td", { class: "sayi" }, String(s.endpoints)),
        h("td", { class: "soluk" }, zaman(s.started_at))))))),
    h("h2", {}, t("Kim ne yaptı")),
    kayit.data.length ? h("div", { class: "kaydir" }, h("table", {}, govde)) : h("p", { class: "soluk" }, t("Henüz bir değişiklik yapılmadı.")),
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
      return ana.replaceChildren(h("p", {}, t("Sayfa yüklenemedi.")), dugme(t("Yeniden dene"), ciz));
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
    ana.replaceChildren(h("p", {}, t("Sayfa yüklenemedi.")), dugme(t("Yeniden dene"), ciz));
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

document.title = t("kanca");
for (const e of document.querySelectorAll("[data-t]")) e.textContent = t(e.textContent);
for (const e of document.querySelectorAll("[data-t-aria]")) e.setAttribute("aria-label", t(e.getAttribute("aria-label")));
document.getElementById("cik").before(dilDugmesi(), temaDugmesi());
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
