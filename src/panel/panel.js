"use strict";

const SAYFA = 50;
const YENILEME_MS = 3000;
const DURUM = {
  pending: ["Bekliyor", "bekliyor"],
  delivered: ["Teslim edildi", "iyi"],
  failed: ["Başarısız", "kotu"],
};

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
    sessionStorage.removeItem("anahtar");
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

const saat = new Intl.DateTimeFormat("tr", { dateStyle: "short", timeStyle: "medium" });
const zaman = (iso) => h("time", { datetime: iso }, saat.format(new Date(iso)));

function nezamandir(iso) {
  const dakika = Math.round((Date.now() - new Date(iso)) / 60_000);
  if (dakika < 1) return "Az önce hata verdi";
  if (dakika < 60) return `${dakika} dakikadır hata veriyor`;
  const saatler = Math.round(dakika / 60);
  return saatler < 48 ? `${saatler} saattir hata veriyor` : `${Math.round(saatler / 24)} gündür hata veriyor`;
}

// Giriş

function girisSayfasi() {
  const kutu = h("input", { type: "password", autocomplete: "current-password", required: true });
  const form = h("form", {
    async onsubmit(olay) {
      olay.preventDefault();
      sessionStorage.setItem("anahtar", kutu.value);
      try {
        await istek("/endpoints");
        uyar();
        ciz();
      } catch (hata) {
        uyar(hata.message);
      }
    },
  }, h("label", {}, "Erişim anahtarı", kutu, h("small", {}, "Sunucuyu başlatırken verdiğin KANCA_TOKEN değeri.")),
  h("div", {}, h("button", { class: "ana" }, "Gir")));
  ana.replaceChildren(h("div", { class: "giris" }, h("h1", {}, "kanca"), form));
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
  return h("section", { class: "nokta" },
    h("div", { class: "ust" },
      h("a", { class: "adres", href: `#/teslimler?endpoint=${nokta.id}` }, nokta.url), durumYazisi(nokta)),
    h("p", { class: "soluk" }, [nokta.description, olaylar, bekleyen].filter(Boolean).join(" · ")),
    h("div", { class: "dugmeler" },
      nokta.enabled ? dugme("Deneme gönder", async () => {
        await istek(`${yol}/test`, "POST");
        location.hash = `#/teslimler?endpoint=${nokta.id}`;
      }) : null,
      dugme(nokta.enabled ? "Kapat" : "Aç", async () => {
        await istek(yol, "PATCH", { enabled: !nokta.enabled });
        await noktalarSayfasi();
      }),
      dugme("Başarısızları yeniden gönder", async (kendisi) => {
        const { retried } = await istek(`${yol}/retry`, "POST");
        kendisi.textContent = retried ? `${retried} teslim sıraya kondu` : "Başarısız teslim yok";
      })),
    h("details", { open: Boolean(yeni) }, h("summary", {}, "İmza anahtarı ve silme"), h("div", { class: "dugmeler" },
      dugme("İmza anahtarını göster", async () => goster((await istek(`${yol}/secret`)).secret)),
      dugme("Anahtarı değiştir", async () => {
        if (!confirm("Yeni imza anahtarı üretilsin mi? Eskisi bir süre daha geçerli kalır.")) return;
        const yeni = await istek(`${yol}/secret/rotate`, "POST");
        goster(`${yeni.secret}\nEski anahtar ${saat.format(new Date(yeni.old_secret_valid_until))} tarihine kadar geçerli.`);
      }),
      dugme("Sil", async () => {
        if (!confirm(`${nokta.url} ve bütün teslim geçmişi silinsin mi? Geri alınamaz.`)) return;
        await istek(yol, "DELETE");
        await noktalarSayfasi();
      }, "kotu")),
    anahtar));
}

function eklemeFormu() {
  const adres = h("input", { type: "url", required: true, placeholder: "https://ornek.com/webhook" });
  const aciklama = h("input", { maxlength: "200" });
  const olaylar = h("input", { placeholder: "siparis.*, fatura.kesildi" });
  return h("form", {
    class: "ekle",
    hidden: true,
    async onsubmit(olay) {
      olay.preventDefault();
      try {
        const yeni = await istek("/endpoints", "POST", {
          url: adres.value,
          description: aciklama.value,
          events: olaylar.value.split(",").map((o) => o.trim()).filter(Boolean),
        });
        uyar();
        await noktalarSayfasi(yeni);
      } catch (hata) {
        uyar(hata.message);
      }
    },
  },
  h("label", {}, "Adres", adres),
  h("label", {}, "Açıklama (isteğe bağlı)", aciklama),
  h("label", {}, "Olay türleri", olaylar, h("small", {}, "Virgülle ayır. Boş bırakırsan bütün olaylar gönderilir.")),
  h("div", {}, h("button", { class: "ana" }, "Kaydet")));
}

async function noktalarSayfasi(yeni) {
  const { data } = await istek("/endpoints");
  const form = eklemeFormu();
  const ac = h("button", {
    type: "button",
    class: "ana",
    onclick() {
      form.hidden = !form.hidden;
      ac.textContent = form.hidden ? "Uç nokta ekle" : "Vazgeç";
      form.querySelector("input").focus();
    },
  }, "Uç nokta ekle");
  ana.replaceChildren(
    h("div", { class: "baslik" }, h("h1", {}, "Uç noktalar"), ac),
    form,
    ...(data.length ? data.map((n) => noktaSatiri(n, n.id === yeni?.id ? yeni : null)) : [h("p", { class: "soluk" }, "Henüz uç nokta yok. Olayların gönderileceği ilk adresi ekle.")]),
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
    h("div", { class: "baslik" }, h("h1", {}, "Teslimler")),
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
      dugme("Yeniden gönder", async () => {
        await istek(`/deliveries/${id}/retry`, "POST");
        await teslimSayfasi(id);
      }, "ana")),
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

// Yönlendirme

let sayac = 0;
let zamanlayici;

async function ciz() {
  clearTimeout(zamanlayici);
  const benim = ++sayac;
  const girili = sessionStorage.getItem("anahtar") != null;
  ust.hidden = !girili;
  if (!girili) return girisSayfasi();

  const [yol, sorgu] = location.hash.replace(/^#/, "").split("?");
  const teslimler = yol.startsWith("/teslim");
  for (const bag of ust.querySelectorAll("nav a")) {
    if (bag.getAttribute("href") === (teslimler ? "#/teslimler" : "#/")) bag.setAttribute("aria-current", "page");
    else bag.removeAttribute("aria-current");
  }
  try {
    const kimlik = yol.match(/^\/teslim\/(\d+)$/)?.[1];
    const yenile = kimlik ? await teslimSayfasi(kimlik)
      : teslimler ? await teslimlerSayfasi(new URLSearchParams(sorgu))
        : await noktalarSayfasi();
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

document.getElementById("cik").addEventListener("click", () => {
  sessionStorage.removeItem("anahtar");
  uyar();
  ciz();
});
addEventListener("hashchange", () => {
  ciz().then(() => ana.focus({ preventScroll: true }));
  scrollTo(0, 0);
});
ciz();
