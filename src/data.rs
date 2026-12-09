//! Relic ödül kataloğu: hangi item'lar relic'ten düşer, ducat değerleri, ortalama fiyatlar.
//! Kaynaklar (hepsi herkese açık API'ler, oyuna dokunulmaz):
//! - WFCD / WFInfo `filtered_items`: relic ödülleri, ducat, vault durumu
//! - WFCD / WFInfo `prices`: warframe.market'ten türetilmiş günlük ortalama fiyat ve hacim
//! - warframe.market `/v2/items`: item slug'ları (canlı ilan sorgusu için)
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WFI_ITEMS: &str = "https://api.warframestat.us/wfinfo/filtered_items";
const WFI_PRICES: &str = "https://api.warframestat.us/wfinfo/prices";
const WFM_ITEMS: &str = "https://api.warframe.market/v2/items";
pub const USER_AGENT: &str = concat!("wf-overlay-tr/", env!("CARGO_PKG_VERSION"));

const DAY: Duration = Duration::from_secs(24 * 3600);
const HOUR: Duration = Duration::from_secs(3600);

#[derive(Clone, Serialize, Debug, PartialEq)]
pub struct Part {
    /// Oyunda ve warframe.market'te görünen isim, ör. "Ash Prime Chassis Blueprint".
    pub name: String,
    /// warframe.market slug'ı; Forma gibi satılamayan ödüllerde yok.
    pub slug: Option<String>,
    pub ducats: u32,
    /// Günlük ortalama platin (WFInfo custom_avg).
    pub avg: Option<f64>,
    pub volume: u32,
    pub vaulted: bool,
}

#[derive(Clone, Serialize, Default)]
pub struct Catalog {
    pub parts: Vec<Part>,
    pub relics: Vec<crate::relics::Relic>,
    /// Unix saniyesi: fiyatların alındığı zaman.
    pub prices_at: u64,
}

impl Catalog {
    pub fn get(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|part| part.name == name)
    }
}

/// Üç kaynağı birleştirir. Saf fonksiyon: test edilebilir.
pub fn build(filtered: &Value, prices: &Value, wfm: &Value) -> Vec<Part> {
    let mut eqmt: HashMap<&str, (u32, bool)> = HashMap::new();
    if let Some(sets) = filtered["eqmt"].as_object() {
        for set in sets.values() {
            if let Some(parts) = set["parts"].as_object() {
                for (name, part) in parts {
                    let ducats = part["ducats"].as_u64().unwrap_or(0) as u32;
                    eqmt.insert(name, (ducats, part["vaulted"].as_bool().unwrap_or(false)));
                }
            }
        }
    }
    let mut rewards: BTreeSet<&str> = BTreeSet::new();
    let mut in_unvaulted: BTreeSet<&str> = BTreeSet::new();
    if let Some(eras) = filtered["relics"].as_object() {
        for relics in eras.values() {
            for relic in relics.as_object().into_iter().flat_map(|r| r.values()) {
                let vaulted = relic["vaulted"].as_bool().unwrap_or(false);
                for (key, value) in relic.as_object().into_iter().flatten() {
                    if key == "vaulted" {
                        continue;
                    }
                    if let Some(name) = value.as_str() {
                        rewards.insert(name);
                        if !vaulted {
                            in_unvaulted.insert(name);
                        }
                    }
                }
            }
        }
    }
    let mut market: HashMap<String, (&str, u32)> = HashMap::new();
    for item in wfm["data"].as_array().into_iter().flatten() {
        if let (Some(name), Some(slug)) = (item["i18n"]["en"]["name"].as_str(), item["slug"].as_str()) {
            market.insert(name.to_lowercase(), (slug, item["ducats"].as_u64().unwrap_or(0) as u32));
        }
    }
    let mut averages: HashMap<String, (Option<f64>, u32)> = HashMap::new();
    for row in prices.as_array().into_iter().flatten() {
        if let Some(name) = row["name"].as_str() {
            let avg = number(&row["custom_avg"]);
            let volume = number(&row["today_vol"]).unwrap_or(0.0) as u32;
            averages.insert(name.to_lowercase(), (avg, volume));
        }
    }
    rewards
        .into_iter()
        .map(|reward| {
            // filtered_items Warframe parçalarını "Blueprint" olmadan yazar; oyun ve market ekli yazar.
            let with_bp = format!("{reward} Blueprint");
            let (name, entry) = match market.get(&reward.to_lowercase()) {
                Some(entry) => (reward.to_owned(), Some(entry)),
                None => match market.get(&with_bp.to_lowercase()) {
                    Some(entry) => (with_bp, Some(entry)),
                    None => (reward.to_owned(), None),
                },
            };
            let (eq_ducats, eq_vaulted) = eqmt.get(reward).copied().unwrap_or((0, false));
            let (avg, volume) = averages.get(&name.to_lowercase()).copied().unwrap_or((None, 0));
            Part {
                slug: entry.map(|(slug, _)| (*slug).to_owned()),
                ducats: if eq_ducats > 0 { eq_ducats } else { entry.map_or(0, |(_, d)| *d) },
                avg,
                volume,
                vaulted: eq_vaulted || !in_unvaulted.contains(reward),
                name,
            }
        })
        .collect()
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str().and_then(|s| s.parse().ok()))
}

fn age(path: &Path) -> Option<Duration> {
    std::fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()
}

/// Önbellek tazeyse dosyadan okur, değilse indirir; ağ yoksa eski önbelleğe düşer.
async fn cached(client: &reqwest::Client, dir: &Path, file: &str, url: &str, max_age: Duration, force: bool) -> Result<Value, String> {
    let path = dir.join(file);
    let fresh = age(&path).is_some_and(|a| a < max_age);
    if fresh && !force {
        if let Some(value) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            return Ok(value);
        }
    }
    let download = async {
        let response = client
            .get(url)
            .header("User-Agent", USER_AGENT)
            .header("Language", "en")
            .header("Platform", "pc")
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?;
        let bytes = response.bytes().await.map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&path, &bytes);
        Ok::<Value, String>(value)
    };
    match download.await {
        Ok(value) => Ok(value),
        Err(error) => std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| format!("{url}: {error}")),
    }
}

pub async fn load(client: &reqwest::Client, dir: PathBuf, force: bool) -> Result<Catalog, String> {
    let filtered = cached(client, &dir, "filtered_items.json", WFI_ITEMS, DAY, force).await?;
    let prices = cached(client, &dir, "prices.json", WFI_PRICES, HOUR, force).await?;
    let wfm = cached(client, &dir, "wfm_items.json", WFM_ITEMS, DAY, force).await?;
    let parts = build(&filtered, &prices, &wfm);
    let relics = crate::relics::build(&filtered, &parts);
    if parts.is_empty() {
        return Err("Relic verisi boş geldi".into());
    }
    let prices_at = std::fs::metadata(dir.join("prices.json"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(), |d| d.as_secs());
    Ok(Catalog { parts, relics, prices_at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_sources_and_adds_blueprint_suffix() {
        let filtered = json!({
            "relics": {
                "Axi": {"A1": {"vaulted": true, "rare1": "Ash Prime Chassis", "common1": "Forma Blueprint", "uncommon1": null}},
                "Lith": {"B2": {"vaulted": false, "rare1": "Braton Prime Stock"}}
            },
            "eqmt": {
                "Ash Prime": {"parts": {"Ash Prime Chassis": {"ducats": 45, "vaulted": true}}},
                "Braton Prime": {"parts": {"Braton Prime Stock": {"ducats": 15, "vaulted": false}}}
            }
        });
        let prices = json!([{"name": "Ash Prime Chassis Blueprint", "today_vol": "25", "custom_avg": "9.4"}]);
        let wfm = json!({"data": [
            {"slug": "ash_prime_chassis_blueprint", "ducats": 45, "i18n": {"en": {"name": "Ash Prime Chassis Blueprint"}}},
            {"slug": "braton_prime_stock", "ducats": 15, "i18n": {"en": {"name": "Braton Prime Stock"}}}
        ]});
        let parts = build(&filtered, &prices, &wfm);
        assert_eq!(parts.len(), 3);
        let ash = parts.iter().find(|p| p.name == "Ash Prime Chassis Blueprint").unwrap();
        assert_eq!(ash.slug.as_deref(), Some("ash_prime_chassis_blueprint"));
        assert_eq!((ash.ducats, ash.avg, ash.volume, ash.vaulted), (45, Some(9.4), 25, true));
        let forma = parts.iter().find(|p| p.name == "Forma Blueprint").unwrap();
        assert_eq!(forma.slug, None);
        let braton = parts.iter().find(|p| p.name == "Braton Prime Stock").unwrap();
        assert!(!braton.vaulted);
    }
}
