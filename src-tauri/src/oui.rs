use std::sync::OnceLock;

/// Complete official IEEE/Wireshark 24-bit OUI database (~40,500 prefixes),
/// sorted strictly by 6-char uppercase hex prefix (`AABBCC\tVendor Name`).
const OUI_TSV: &str = include_str!("../data/oui.tsv");

static OUI_INDEX: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();

fn oui_index() -> &'static [(&'static str, &'static str)] {
    OUI_INDEX
        .get_or_init(|| {
            let mut entries = Vec::with_capacity(41_000);
            for line in OUI_TSV.lines() {
                if let Some((prefix, vendor)) = line.split_once('\t') {
                    if prefix.len() == 6 && !vendor.is_empty() {
                        entries.push((prefix, vendor));
                    }
                }
            }
            entries
        })
        .as_slice()
}

/// Offline OUI (MAC prefix) vendor lookup backed by the complete IEEE/Wireshark database.
/// Falls back to `"MAC privada / aleatoria"` when the locally-administered bit is set.
pub fn lookup_vendor(mac: &str) -> String {
    let hex: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .collect::<String>()
        .to_ascii_uppercase();

    if hex.len() < 6 {
        return String::new();
    }

    let table = oui_index();
    if let Ok(idx) = table.binary_search_by_key(&hex.as_str(), |(k, _)| *k) {
        return table[idx].1.to_string();
    }

    // Locally-administered / randomized MAC bit (2nd hex nibble bit 1 set: 2, 6, A, E)
    if let Some(second) = hex.chars().nth(1) {
        if matches!(second, '2' | '6' | 'A' | 'E') {
            return "MAC privada / aleatoria".to_string();
        }
    }

    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups_work_and_table_is_sorted() {
        let table = oui_index();
        assert!(table.len() > 35_000);
        assert!(table.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(lookup_vendor("24:6F:28:11:22:33").contains("Espressif"));
        assert!(lookup_vendor("B4-A3-82-00-00-01").contains("Hikvision"));
        assert!(lookup_vendor("B8:27:EB:AA:BB:CC").contains("Raspberry Pi"));
        assert_eq!(lookup_vendor("DA:11:22:33:44:55"), "MAC privada / aleatoria");
    }
}
