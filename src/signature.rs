//! Standard Webhooks imzası: https://www.standardwebhooks.com
//!
//! İmzalanan metin "kimlik.zaman.gövde"dir. Zaman imzaya girdiği için alıcı,
//! ele geçirilmiş eski bir isteğin yeniden gönderilmesini fark edebilir.

use base64::prelude::{BASE64_STANDARD, Engine};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

const PREFIX: &str = "whsec_";

pub fn new_secret() -> Vec<u8> {
    rand::random::<[u8; 32]>().to_vec()
}

pub fn encode_secret(secret: &[u8]) -> String {
    format!("{PREFIX}{}", BASE64_STANDARD.encode(secret))
}

pub fn decode_secret(text: &str) -> Option<Vec<u8>> {
    let bytes = BASE64_STANDARD.decode(text.strip_prefix(PREFIX)?).ok()?;
    (24..=64).contains(&bytes.len()).then_some(bytes)
}

/// webhook-signature başlığı. Anahtar değişirken eski ve yeni anahtarın imzaları boşlukla ayrılıp birlikte gönderilir.
pub fn header<'a>(secrets: impl Iterator<Item = &'a [u8]>, id: &str, seconds: i64, body: &[u8]) -> String {
    let signatures: Vec<String> = secrets.map(|secret| sign(secret, id, seconds, body)).collect();
    signatures.join(" ")
}

fn sign(secret: &[u8], id: &str, seconds: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC her uzunlukta anahtar alır");
    mac.update(format!("{id}.{seconds}.").as_bytes());
    mac.update(body);
    format!("v1,{}", BASE64_STANDARD.encode(mac.finalize().into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Standard Webhooks kitaplıklarının testlerindeki örnek.
    #[test]
    fn standart_ornekle_ayni_imza() {
        let secret = decode_secret("whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw").unwrap();
        let header = header(
            [secret.as_slice()].into_iter(),
            "msg_p5jXN8AQM9LWM0D4loKWxJek",
            1_614_265_330,
            br#"{"test": 2432232314}"#,
        );
        assert_eq!(header, "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=");
    }

    #[test]
    fn anahtar_yazimi() {
        let secret = new_secret();
        assert_eq!(decode_secret(&encode_secret(&secret)).unwrap(), secret);
        assert!(decode_secret("whsec_kisa").is_none());
        assert!(decode_secret("MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw").is_none());
    }
}
