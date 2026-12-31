use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Serialize, Serializer};

const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// Unix zamanı, milisaniye.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Oluşturulma sırasına göre sıralanan rastgele kimlik: 48 bit zaman, 80 bit rastgele.
pub fn new_id(prefix: &str) -> String {
    let bits = (now() as u128) << 80 | (rand::random::<u128>() >> 48);
    let mut id = format!("{prefix}_");
    for i in (0..26).rev() {
        id.push(ALPHABET[(bits >> (i * 5)) as usize & 31] as char);
    }
    id
}

/// 160 bit rastgele erişim anahtarı.
pub fn new_token() -> String {
    let bytes: [u8; 32] = rand::random();
    let mut token = String::from("kanca_");
    token.extend(bytes.iter().map(|byte| ALPHABET[(byte & 31) as usize] as char));
    token
}

pub fn date<S: Serializer>(ms: &i64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&iso8601(*ms))
}

pub fn maybe_date<S: Serializer>(ms: &Option<i64>, serializer: S) -> Result<S::Ok, S::Error> {
    ms.map(iso8601).serialize(serializer)
}

/// 2026-12-31T09:05:00.000Z
pub fn iso8601(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Yıl marttan başlatılırsa artık gün hep sona düşer ve ay hesabı tek formüle iner.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000
    )
}

/// "90s", "5m", "2h", "30d" ya da "250ms".
pub fn parse_duration(text: &str) -> Result<std::time::Duration, String> {
    let split = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let scale = match unit {
        "ms" => 1,
        "s" => 1000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return Err(format!("{text:?} süre değil, 30s, 5m, 2h, 7d gibi yaz")),
    };
    let number: u64 = number.parse().map_err(|_| format!("{text:?} süre değil"))?;
    number
        .checked_mul(scale)
        .filter(|ms| *ms <= 3650 * 86_400_000)
        .map(std::time::Duration::from_millis)
        .ok_or_else(|| format!("{text:?} çok uzun"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tarih_bicimi() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso8601(1_798_707_900_123), "2026-12-31T09:05:00.123Z");
        assert_eq!(iso8601(4_107_542_399_999), "2100-02-28T23:59:59.999Z");
        assert_eq!(iso8601(4_107_542_400_000), "2100-03-01T00:00:00.000Z");
    }

    #[test]
    fn kimlikler_zamana_gore_siralanir() {
        let first = new_id("evt");
        std::thread::sleep(std::time::Duration::from_millis(2));
        let second = new_id("evt");
        assert!(first < second);
        assert_eq!(first.len(), 30);
    }

    #[test]
    fn sure_okuma() {
        assert_eq!(parse_duration("250ms").unwrap().as_millis(), 250);
        assert_eq!(parse_duration("2h").unwrap().as_secs(), 7200);
        for bad in ["", "5", "h", "5 m", "-1s", "99999999999d"] {
            assert!(parse_duration(bad).is_err(), "{bad}");
        }
    }
}
