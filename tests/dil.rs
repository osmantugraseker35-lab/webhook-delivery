//! Paneldeki ve API'nin döndürdüğü her Türkçe metnin İngilizcesi `dil.js` içinde durmalı.

use std::collections::BTreeMap;

/// `marker` sonrasındaki çift tırnaklı metinler.
fn after<'a>(source: &'a str, marker: &'a str) -> impl Iterator<Item = &'a str> {
    source.split(marker).skip(1).filter_map(|rest| {
        let rest = rest.trim_start().strip_prefix('"')?;
        rest.split_once('"').map(|(text, _)| text)
    })
}

/// Rust'taki `{ad}` yer tutucusu paneldeki `{0}` olur.
fn placeholder(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '{' => inside = true,
            '}' => {
                inside = false;
                out.push_str("{0}");
            }
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("{0}:{0}", "{0}").replace("{0}?", "{0}")
}

#[test]
fn her_metnin_cevirisi_var() {
    let dil = include_str!("../src/panel/dil.js");
    let start = dil.find("const EN = ").unwrap() + "const EN = ".len();
    let end = start + dil[start..].find("\n};").unwrap() + 2;
    let english: BTreeMap<String, String> = serde_json::from_str(&dil[start..end]).unwrap();

    let mut wanted = Vec::new();
    for source in [include_str!("../src/panel/panel.js"), include_str!("../src/panel/tema.js")] {
        // `t(` başka bir adın sonu olmasın (`sort(` gibi).
        for (at, _) in source.match_indices("t(\"") {
            if !source[..at].ends_with(|c: char| c.is_alphanumeric()) {
                wanted.push(after(&source[at..], "t(").next().unwrap().to_string());
            }
        }
    }
    let html = include_str!("../src/panel/index.html");
    wanted.extend(html.split(" data-t>").skip(1).map(|rest| rest.split('<').next().unwrap().to_string()));
    for source in [
        include_str!("../src/api.rs"),
        include_str!("../src/users.rs"),
        include_str!("../src/store.rs"),
        include_str!("../src/guard.rs"),
    ] {
        let source = source.split("#[cfg(test)]").next().unwrap();
        for marker in ["Invalid(", "Forbidden(", "Conflict(", "invalid(", "Invalid(format!(", "Forbidden(format!("] {
            wanted.extend(after(source, marker).map(placeholder));
        }
    }
    assert!(wanted.len() > 100, "metinler okunamadı");

    let missing: Vec<_> = wanted.iter().filter(|text| !english.contains_key(*text)).collect();
    assert!(missing.is_empty(), "çevirisi yok: {missing:#?}");
    for (turkish, english) in &english {
        assert!(!english.is_empty(), "{turkish}");
        assert_eq!(turkish.contains("{0}"), english.contains("{0}"), "{turkish}");
    }
}
