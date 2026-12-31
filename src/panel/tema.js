"use strict";

// Sayfa çizilmeden çalışsın diye head'de, defer olmadan yüklenir.
const sistemKoyu = matchMedia("(prefers-color-scheme: dark)");
const koyuMu = () => (document.documentElement.dataset.tema ?? (sistemKoyu.matches ? "koyu" : "acik")) === "koyu";
const temaYazisi = () => document.documentElement.lang === "en" ? (koyuMu() ? "Light theme" : "Dark theme") : (koyuMu() ? "Açık tema" : "Koyu tema");

// localStorage porta bağlıdır, pencereli kanca başka porta geçebilir. Çerez porta bakmaz, o yüzden önce o okunur.
const secilen = /(?:^|; )kanca_tema=(acik|koyu)/.exec(document.cookie)?.[1] ?? localStorage.getItem("kanca_tema");
if (secilen) document.documentElement.dataset.tema = secilen;

function temaYazilariniYenile() {
  for (const dugme of document.querySelectorAll(".tema")) dugme.textContent = temaYazisi();
}

function temaDugmesi() {
  const dugme = document.createElement("button");
  dugme.type = "button";
  dugme.className = "yazi tema";
  dugme.textContent = temaYazisi();
  dugme.addEventListener("click", () => {
    const yeni = koyuMu() ? "acik" : "koyu";
    document.documentElement.dataset.tema = yeni;
    localStorage.setItem("kanca_tema", yeni);
    document.cookie = `kanca_tema=${yeni}; path=/; max-age=31536000; SameSite=Strict`;
    temaYazilariniYenile();
  });
  return dugme;
}

sistemKoyu.addEventListener("change", temaYazilariniYenile);
