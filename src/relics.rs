//! Relic envanteri: oyundaki Inventory > Relics ekranını (kullanıcı kendisi kaydırırken) OCR ile okur,
//! relic adı / refinement / adet çıkarır ve her relic için beklenen platin ve ducat değerini hesaplar.
//! Yalnızca ekran pikselleri kullanılır; oyuna hiçbir girdi gönderilmez.
use crate::data::Part;
use crate::ocr::{normalize, Word};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub const ERAS: [&str; 5] = ["Lith", "Meso", "Neo", "Axi", "Vanguard"];
pub const REFINEMENTS: [&str; 4] = ["Intact", "Exceptional", "Flawless", "Radiant"];

/// Ödül başına düşme olasılığı (%): (common, uncommon, rare), refinement sırasıyla.
const CHANCES: [(f64, f64, f64); 4] = [(25.33, 11.0, 2.0), (23.33, 13.0, 4.0), (20.0, 17.0, 6.0), (16.67, 20.0, 10.0)];

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
}

#[derive(Clone, Serialize, Debug)]
pub struct Reward {
    pub name: String,
    pub rarity: Rarity,
}

#[derive(Clone, Serialize, Debug)]
pub struct Relic {
    pub era: String,
    pub code: String,
    pub vaulted: bool,
    pub rewards: Vec<Reward>,
}

pub fn chance(rarity: Rarity, refinement: usize) -> f64 {
    let (c, u, r) = CHANCES[refinement.min(3)];
    match rarity {
        Rarity::Common => c,
        Rarity::Uncommon => u,
        Rarity::Rare => r,
    }
}

/// WFInfo `filtered_items.relics` → relic listesi. Ödül isimleri katalogdaki (market) isimlere çevrilir.
pub fn build(filtered: &Value, parts: &[Part]) -> Vec<Relic> {
    let names: HashMap<&str, &str> = parts.iter().map(|p| (p.name.as_str(), p.name.as_str())).collect();
    let resolve = |raw: &str| -> String {
        if names.contains_key(raw) {
            return raw.to_owned();
        }
        let with_bp = format!("{raw} Blueprint");
        if names.contains_key(with_bp.as_str()) {
            with_bp
        } else {
            raw.to_owned()
        }
    };
    let mut relics = Vec::new();
    for (era, list) in filtered["relics"].as_object().into_iter().flatten() {
        for (code, relic) in list.as_object().into_iter().flatten() {
            let mut rewards = Vec::new();
            for (key, rarity) in [
                ("rare1", Rarity::Rare),
                ("uncommon1", Rarity::Uncommon),
                ("uncommon2", Rarity::Uncommon),
                ("common1", Rarity::Common),
                ("common2", Rarity::Common),
                ("common3", Rarity::Common),
            ] {
                if let Some(name) = relic[key].as_str() {
                    rewards.push(Reward { name: resolve(name), rarity });
                }
            }
            relics.push(Relic {
                era: era.clone(),
                code: code.clone(),
                vaulted: relic["vaulted"].as_bool().unwrap_or(false),
                rewards,
            });
        }
    }
    relics.sort_by(|a, b| (era_rank(&a.era), &a.code).cmp(&(era_rank(&b.era), &b.code)));
    relics
}

fn era_rank(era: &str) -> usize {
    ERAS.iter().position(|e| e.eq_ignore_ascii_case(era)).unwrap_or(9)
}

// ---------- Envanter ekranı ayrıştırma ----------

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub struct Key {
    pub era: String,
    pub code: String,
    /// 0 Intact, 1 Exceptional, 2 Flawless, 3 Radiant
    pub refinement: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub key: Key,
    pub count: u32,
}

fn lev(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let current = row[j + 1];
            row[j + 1] = (previous + usize::from(ca != cb)).min(row[j] + 1).min(row[j + 1] + 1);
            previous = current;
        }
    }
    row[b.len()]
}

/// "L1TH" → Some("Lith"): kısa kelimelerde birebir, uzunlarda 1-2 harf hata payı.
fn era_of(text: &str) -> Option<&'static str> {
    let word = normalize(text).replace(' ', "");
    if word.len() < 3 {
        return None;
    }
    ERAS.iter().copied().find(|era| {
        let target = era.to_lowercase();
        let allowed = match target.len() {
            0..=3 => 0,
            4..=5 => 1,
            _ => 2,
        };
        lev(&word, &target) <= allowed
    })
}

/// "A1", "A l", "AI" (OCR) → "A1". Harf + 1-2 rakam.
fn code_of(text: &str) -> Option<String> {
    let chars: Vec<char> = text.trim_matches(|c: char| !c.is_alphanumeric()).chars().collect();
    if chars.len() < 2 || chars.len() > 3 {
        return None;
    }
    let letter = match chars[0] {
        '0' => 'O',
        '1' => 'I',
        '5' => 'S',
        '8' => 'B',
        c if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
        _ => return None,
    };
    let mut digits = String::new();
    for &c in &chars[1..] {
        digits.push(match c {
            'O' | 'o' | 'D' | 'Q' => '0',
            'I' | 'l' | 'i' | '|' | '!' | 'L' | 'T' => '1',
            'S' | 's' => '5',
            'B' => '8',
            'Z' | 'z' => '2',
            'G' | 'b' => '6',
            c if c.is_ascii_digit() => c,
            _ => return None,
        });
    }
    Some(format!("{letter}{digits}"))
}

fn refinement_of(text: &str) -> Option<usize> {
    let word = normalize(text).replace(' ', "");
    if word.len() < 5 {
        return None;
    }
    REFINEMENTS.iter().position(|r| {
        let target = r.to_lowercase();
        lev(&word, &target) <= 2 || (word.len() >= 6 && target.starts_with(&word))
    })
}

/// EE.log'daki seçim satırından: "Lith C15 Relic [RADIANT]" → Lith / C15 / Radiant(3). Köşeli parantez yoksa Intact.
pub fn parse_equip(text: &str) -> Option<Key> {
    let mut words = text.split_whitespace();
    let era = ERAS.iter().find(|e| words.clone().next().is_some_and(|w| w.eq_ignore_ascii_case(e)))?;
    words.next();
    let code = words.next()?.to_ascii_uppercase();
    let refinement = text
        .split_once('[')
        .and_then(|(_, rest)| rest.split(']').next())
        .and_then(|name| REFINEMENTS.iter().position(|r| r.eq_ignore_ascii_case(name.trim())))
        .unwrap_or(0);
    Some(Key { era: (*era).to_owned(), code, refinement })
}

/// "x12", "12x", "12" → 12
fn count_of(text: &str) -> Option<u32> {
    let trimmed = text.trim().trim_matches(|c: char| c == 'x' || c == 'X' || c == '×' || c == ',' || c == '.');
    if trimmed.is_empty() || trimmed.len() > 4 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    trimmed.parse().ok().filter(|n| (1..=9999).contains(n))
}

/// Ekrandaki kelimelerden relic kutucuklarını çıkarır.
/// `known(era, code)` yalnızca gerçekten var olan relic'leri kabul eder; `scale` 1080p'ye göre ölçek.
pub fn parse_inventory(words: &[Word], scale: f64, known: impl Fn(&str, &str) -> bool) -> Vec<Seen> {
    let mut order: Vec<&Word> = words.iter().collect();
    order.sort_by(|a, b| a.line.cmp(&b.line).then(a.x.total_cmp(&b.x)));
    let tile = 150.0 * scale;
    let mut seen: Vec<Seen> = Vec::new();
    for (index, word) in order.iter().enumerate() {
        let Some(era) = era_of(&word.text) else { continue };
        // Kod ya aynı satırda hemen sağda, ya da isim kaydıysa bir alt satırın başında.
        let next = order[index + 1..].iter().find(|w| {
            (w.line == word.line && w.x > word.x) || (w.line == word.line + 1 && (w.x - word.x).abs() < tile * 0.7)
        });
        let Some(code_word) = next else { continue };
        let Some(code) = code_of(&code_word.text) else { continue };
        if !known(era, &code) {
            continue;
        }
        let left = word.x.min(code_word.x);
        let right = (word.x + word.w).max(code_word.x + code_word.w);
        let center = (left + right) / 2.0;
        let height = word.h.max(1.0);
        // Refinement: isimle aynı kutucukta, yakın satırlarda.
        let refinement = words
            .iter()
            .filter(|w| (w.y - word.y).abs() < height * 3.2 && w.x + w.w > left - tile * 0.4 && w.x < right + tile * 0.4)
            .find_map(|w| refinement_of(&w.text))
            .unwrap_or(0);
        // Adet: ismin üstündeki kutucuk alanında tek başına duran sayı (yoksa 1).
        let count = words
            .iter()
            .filter(|w| {
                let cx = w.x + w.w / 2.0;
                (cx - center).abs() < tile * 0.6 && w.y < word.y - height * 0.5 && w.y > word.y - tile * 1.25
            })
            .filter_map(|w| count_of(&w.text).map(|n| (w.y, n)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(1, |(_, n)| n);
        let key = Key { era: era.to_owned(), code, refinement };
        if let Some(existing) = seen.iter_mut().find(|s| s.key == key) {
            existing.count = existing.count.max(count);
        } else {
            seen.push(Seen { key, count });
        }
    }
    seen
}

// ---------- Envanter deposu ve değer hesabı ----------

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Store {
    pub entries: Vec<(Key, u32)>,
    pub updated: u64,
}

impl Store {
    pub fn get(&self, key: &Key) -> Option<u32> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, c)| *c)
    }

    pub fn set(&mut self, key: Key, count: u32) {
        self.entries.retain(|(k, _)| *k != key);
        if count > 0 {
            self.entries.push((key, count));
        }
    }
}

#[derive(Clone, Serialize)]
pub struct RewardView {
    pub name: String,
    pub rarity: Rarity,
    pub chance: f64,
    pub avg: Option<f64>,
    pub ducats: u32,
}

#[derive(Clone, Serialize)]
pub struct Row {
    pub era: String,
    pub code: String,
    pub refinement: usize,
    pub refinement_name: &'static str,
    pub count: u32,
    pub vaulted: bool,
    /// Bir relic açınca beklenen platin / ducat.
    pub ev_plat: f64,
    pub ev_ducats: f64,
    pub best: Option<String>,
    pub rewards: Vec<RewardView>,
}

#[derive(Clone, Serialize, Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub relic_count: u32,
    pub total_plat: f64,
    pub total_ducats: f64,
    pub updated: u64,
}

pub fn view(store: &Store, relics: &[Relic], parts: &[Part]) -> View {
    let part = |name: &str| parts.iter().find(|p| p.name == name);
    let mut rows: Vec<Row> = store
        .entries
        .iter()
        .filter_map(|(key, count)| {
            let relic = relics.iter().find(|r| r.era.eq_ignore_ascii_case(&key.era) && r.code == key.code)?;
            let rewards: Vec<RewardView> = relic
                .rewards
                .iter()
                .map(|reward| {
                    let p = part(&reward.name);
                    RewardView {
                        name: reward.name.clone(),
                        rarity: reward.rarity,
                        chance: chance(reward.rarity, key.refinement),
                        avg: p.and_then(|p| p.avg),
                        ducats: p.map_or(0, |p| p.ducats),
                    }
                })
                .collect();
            let ev_plat = rewards.iter().map(|r| r.chance / 100.0 * r.avg.unwrap_or(0.0)).sum();
            let ev_ducats = rewards.iter().map(|r| r.chance / 100.0 * f64::from(r.ducats)).sum();
            let best = rewards
                .iter()
                .filter(|r| r.avg.is_some())
                .max_by(|a, b| a.avg.unwrap_or(0.0).total_cmp(&b.avg.unwrap_or(0.0)))
                .map(|r| r.name.clone());
            Some(Row {
                era: relic.era.clone(),
                code: relic.code.clone(),
                refinement: key.refinement,
                refinement_name: REFINEMENTS[key.refinement.min(3)],
                count: *count,
                vaulted: relic.vaulted,
                ev_plat,
                ev_ducats,
                best,
                rewards,
            })
        })
        .collect();
    rows.sort_by(|a, b| b.ev_plat.total_cmp(&a.ev_plat));
    View {
        relic_count: rows.iter().map(|r| r.count).sum(),
        total_plat: rows.iter().map(|r| r.ev_plat * f64::from(r.count)).sum(),
        total_ducats: rows.iter().map(|r| r.ev_ducats * f64::from(r.count)).sum(),
        updated: store.updated,
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, x: f64, y: f64, line: usize) -> Word {
        Word { text: text.into(), x, y, w: 12.0 * text.len() as f64, h: 18.0, line }
    }

    fn known(era: &str, code: &str) -> bool {
        matches!((era, code), ("Lith", "A1") | ("Axi", "S12") | ("Neo", "N9") | ("Vanguard", "B2"))
    }

    #[test]
    fn reads_tiles_with_counts_refinement_and_ocr_noise() {
        let words = vec![
            // Kutucuk 1: adet 12, "LITH A1 RELIC"
            w("12", 110.0, 300.0, 0),
            w("LITH", 100.0, 420.0, 2),
            w("A1", 160.0, 420.0, 2),
            w("RELIC", 195.0, 420.0, 2),
            // Kutucuk 2: adet yok (=1), "AXI S12 RELIC" / "[RADIANT]", OCR "Sl2"
            w("AXI", 300.0, 420.0, 3),
            w("Sl2", 345.0, 420.0, 3),
            w("RELIC", 395.0, 420.0, 3),
            w("[RADIANT]", 320.0, 442.0, 4),
            // Kutucuk 3: isim iki satıra bölünmüş, adet "x3"
            w("x3", 510.0, 300.0, 1),
            w("VANGUARD", 500.0, 420.0, 5),
            w("B2", 520.0, 442.0, 6),
            // Var olmayan relic: atlanmalı
            w("NEO", 700.0, 420.0, 7),
            w("Z9", 745.0, 420.0, 7),
        ];
        let seen = parse_inventory(&words, 1.0, known);
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(seen[0], Seen { key: Key { era: "Lith".into(), code: "A1".into(), refinement: 0 }, count: 12 });
        assert_eq!(seen[1], Seen { key: Key { era: "Axi".into(), code: "S12".into(), refinement: 3 }, count: 1 });
        assert_eq!(seen[2], Seen { key: Key { era: "Vanguard".into(), code: "B2".into(), refinement: 0 }, count: 3 });
    }

    #[test]
    fn expected_value_uses_refinement_chances() {
        let parts = vec![
            Part { name: "Rare Part".into(), slug: None, ducats: 100, avg: Some(50.0), volume: 0, vaulted: false },
            Part { name: "Common Part".into(), slug: None, ducats: 15, avg: Some(2.0), volume: 0, vaulted: false },
        ];
        let relics = vec![Relic {
            era: "Lith".into(),
            code: "A1".into(),
            vaulted: true,
            rewards: vec![
                Reward { name: "Rare Part".into(), rarity: Rarity::Rare },
                Reward { name: "Common Part".into(), rarity: Rarity::Common },
                Reward { name: "Forma Blueprint".into(), rarity: Rarity::Common },
            ],
        }];
        let mut store = Store::default();
        store.set(Key { era: "Lith".into(), code: "A1".into(), refinement: 3 }, 4);
        let view = view(&store, &relics, &parts);
        let row = &view.rows[0];
        // Radiant: rare %10 × 50 + common %16.67 × 2 = 5 + 0.3334
        assert!((row.ev_plat - 5.3334).abs() < 1e-3, "{}", row.ev_plat);
        assert!((row.ev_ducats - (10.0 + 0.1667 * 15.0)).abs() < 1e-3);
        assert_eq!(row.best.as_deref(), Some("Rare Part"));
        assert_eq!(view.relic_count, 4);
        assert!((view.total_plat - row.ev_plat * 4.0).abs() < 1e-9);
    }

    #[test]
    fn parses_equipped_relic_from_log_text() {
        assert_eq!(parse_equip("Lith C15 Relic [RADIANT]"), Some(Key { era: "Lith".into(), code: "C15".into(), refinement: 3 }));
        assert_eq!(parse_equip("Axi A1 Relic"), Some(Key { era: "Axi".into(), code: "A1".into(), refinement: 0 }));
        assert_eq!(parse_equip("Neo N9 Relic [Flawless]").map(|k| k.refinement), Some(2));
        assert_eq!(parse_equip("Requiem I Relic"), None);
    }

    /// Uygulamanın indirdiği gerçek verilerle (önbellek klasörü) relic değerlerini yazdırır.
    #[test]
    #[ignore = "uygulama önbelleğindeki gerçek veriyi okur"]
    fn real_data_lith_c15() {
        let dir = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("com.wfoverlaytr.app");
        let read = |f: &str| -> Value { serde_json::from_slice(&std::fs::read(dir.join(f)).unwrap()).unwrap() };
        let parts = crate::data::build(&read("filtered_items.json"), &read("prices.json"), &read("wfm_items.json"));
        let relics = build(&read("filtered_items.json"), &parts);
        println!("{} relic", relics.len());
        let mut store = Store::default();
        for refinement in 0..4 {
            store.set(Key { era: "Lith".into(), code: "C15".into(), refinement }, 1);
        }
        for row in view(&store, &relics, &parts).rows {
            println!("{} {} {:<11} beklenen {:>5.1}p {:>5.1}d en iyi: {:?}", row.era, row.code, row.refinement_name, row.ev_plat, row.ev_ducats, row.best);
            if row.refinement == 3 {
                for r in &row.rewards {
                    println!("    {:?} %{} {} avg={:?} ducat={}", r.rarity, r.chance, r.name, r.avg, r.ducats);
                }
            }
        }
        assert!(relics.iter().any(|r| r.era == "Lith" && r.code == "C15"));
    }

    #[test]
    fn store_set_replaces_and_removes() {
        let key = Key { era: "Neo".into(), code: "N9".into(), refinement: 1 };
        let mut store = Store::default();
        store.set(key.clone(), 2);
        store.set(key.clone(), 5);
        assert_eq!(store.get(&key), Some(5));
        store.set(key.clone(), 0);
        assert_eq!(store.get(&key), None);
    }
}
