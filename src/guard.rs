//! Sunucunun kendi ağına istek attırılmasını (SSRF) önler.
//!
//! Adresi kullanıcı verdiği için "http://169.254.169.254/" ya da iç ağdaki bir
//! makine yazılabilir. Ad çözüldükten sonra çıkan IP'ye bakılır. Bağlantı da aynı
//! çözümden kurulduğu için, denetimden sonra DNS cevabını değiştirmek işe yaramaz.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

use crate::error::{Error, Result};

pub struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            let public: Vec<SocketAddr> = found.into_iter().filter(|a| is_public(a.ip())).collect();
            if public.is_empty() {
                return Err(format!("{} iç ağ adresine çözülüyor", name.as_str()).into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

/// Adres kaydedilirken ve her gönderimden önce çağrılır. URL'de doğrudan IP yazılıysa ad çözme adımı hiç çalışmaz.
pub fn check_url(text: &str, allow_private: bool) -> Result<Url> {
    let invalid = |message: &str| Err(Error::Invalid(message.into()));
    let Ok(url) = Url::parse(text) else { return invalid("Adres geçerli bir URL değil.") };
    if !url.username().is_empty() || url.password().is_some() {
        return invalid("Adreste kullanıcı adı ve parola olamaz.");
    }
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    if host.is_empty() {
        return invalid("Adreste sunucu adı yok.");
    }
    if allow_private {
        return if matches!(url.scheme(), "http" | "https") {
            Ok(url)
        } else {
            invalid("Adres http ya da https olmalı.")
        };
    }
    if url.scheme() != "https" {
        return invalid("Adres https olmalı.");
    }
    if host.parse::<IpAddr>().is_ok_and(|ip| !is_public(ip)) {
        return invalid("Adres iç ağı gösteriyor.");
    }
    Ok(url)
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || a >= 240
        // Operatörlerin müşteri ağı, 100.64.0.0/10
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        // Ağ cihazı ölçümleri, 198.18.0.0/15
        || (a == 198 && (18..20).contains(&b)))
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let s = ip.segments();
    // Yalnızca 2000::/3 genel internettir. NAT64 (64:ff9b::/96) ve yerel adresler bunun dışında kalır.
    let global = s[0] & 0xe000 == 0x2000;
    // 6to4 ve Teredo, içlerinde bir IPv4 adresi taşır ve oraya yönlenebilir.
    let tunnel = s[0] == 0x2002 || (s[0] == 0x2001 && s[1] == 0);
    let documentation = s[0] == 0x2001 && s[1] == 0x0db8;
    global && !tunnel && !documentation
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ic_ag_adresleri() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "198.18.0.1",
            "192.0.0.8",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001:0:1::",
            "ff02::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "8.8.8.8", "172.32.0.1", "100.128.0.1", "2606:4700:4700::1111", "::ffff:1.1.1.1"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn adres_denetimi() {
        for bad in [
            "ftp://example.com",
            "http://example.com",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://2130706433/",
            "https://0x7f.1/",
            "https://ali:sifre@example.com/",
            "https://",
            "/yol",
            "https://[::ffff:10.0.0.1]/",
        ] {
            assert!(check_url(bad, false).is_err(), "{bad}");
        }
        assert!(check_url("https://example.com/kanca?x=1", false).is_ok());
        assert!(check_url("http://localhost:8080/", true).is_ok());
        assert!(check_url("file:///etc/passwd", true).is_err());
    }

    #[tokio::test]
    async fn ic_aga_cozulen_ad() {
        let error = PublicOnly.resolve("localhost".parse().unwrap()).await.err().unwrap();
        assert!(error.to_string().contains("iç ağ"));
    }
}
