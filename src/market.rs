//! warframe.market canlı ilanları (v2 `orders/item/{slug}/top`).
//! İstekler sıraya alınır (saniyede en fazla ~3) ve 2 dakika önbelleklenir.
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const BASE: &str = "https://api.warframe.market/v2";
const GAP: Duration = Duration::from_millis(350);
const KEEP: Duration = Duration::from_secs(120);

#[derive(Clone, Serialize, Debug, PartialEq)]
pub struct Order {
    pub platinum: u32,
    pub quantity: u32,
    pub user: String,
    pub status: String,
    pub reputation: i64,
}

#[derive(Clone, Serialize, Debug, Default, PartialEq)]
pub struct Live {
    /// Oyundaki/çevrimiçi satıcılar arasında en düşük satış fiyatı.
    pub sell: Option<u32>,
    /// En yüksek alış teklifi.
    pub buy: Option<u32>,
    pub sellers: Vec<Order>,
    pub buyers: Vec<Order>,
}

#[derive(Default)]
pub struct Market {
    last: tokio::sync::Mutex<Option<Instant>>,
    cache: Mutex<HashMap<String, (Instant, Live)>>,
}

fn orders(list: &Value) -> Vec<Order> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["visible"].as_bool().unwrap_or(true))
        .map(|o| Order {
            platinum: o["platinum"].as_u64().unwrap_or(0) as u32,
            quantity: o["quantity"].as_u64().unwrap_or(1) as u32,
            user: o["user"]["ingameName"].as_str().unwrap_or("?").to_owned(),
            status: o["user"]["status"].as_str().unwrap_or("offline").to_owned(),
            reputation: o["user"]["reputation"].as_i64().unwrap_or(0),
        })
        .collect()
}

pub fn parse(body: &Value) -> Live {
    let active = |o: &Order| o.status == "ingame" || o.status == "online";
    let mut sellers: Vec<Order> = orders(&body["data"]["sell"]).into_iter().filter(active).collect();
    let mut buyers: Vec<Order> = orders(&body["data"]["buy"]).into_iter().filter(active).collect();
    // "Oyunda" olanlar önce: whisper'a anında cevap verirler.
    sellers.sort_by_key(|o| (o.platinum, o.status != "ingame"));
    buyers.sort_by_key(|o| (std::cmp::Reverse(o.platinum), o.status != "ingame"));
    Live { sell: sellers.first().map(|o| o.platinum), buy: buyers.first().map(|o| o.platinum), sellers, buyers }
}

impl Market {
    pub async fn top(&self, client: &reqwest::Client, slug: &str) -> Result<Live, String> {
        if let Some((at, live)) = self.cache.lock().unwrap().get(slug) {
            if at.elapsed() < KEEP {
                return Ok(live.clone());
            }
        }
        {
            let mut last = self.last.lock().await;
            if let Some(at) = *last {
                if at.elapsed() < GAP {
                    tokio::time::sleep(GAP - at.elapsed()).await;
                }
            }
            *last = Some(Instant::now());
        }
        let body: Value = client
            .get(format!("{BASE}/orders/item/{slug}/top"))
            .header("User-Agent", crate::data::USER_AGENT)
            .header("Language", "en")
            .header("Platform", "pc")
            .header("Crossplay", "true")
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let live = parse(&body);
        self.cache.lock().unwrap().insert(slug.to_owned(), (Instant::now(), live.clone()));
        Ok(live)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_lowest_active_seller_and_highest_buyer() {
        let body = json!({"data": {
            "sell": [
                {"platinum": 12, "quantity": 1, "visible": true, "user": {"ingameName": "A", "status": "online"}},
                {"platinum": 8, "quantity": 2, "visible": true, "user": {"ingameName": "B", "status": "offline"}},
                {"platinum": 10, "quantity": 1, "visible": true, "user": {"ingameName": "C", "status": "ingame"}}
            ],
            "buy": [
                {"platinum": 6, "quantity": 1, "visible": true, "user": {"ingameName": "D", "status": "ingame"}},
                {"platinum": 7, "quantity": 1, "visible": true, "user": {"ingameName": "E", "status": "online"}}
            ]
        }});
        let live = parse(&body);
        assert_eq!(live.sell, Some(10));
        assert_eq!(live.buy, Some(7));
        assert_eq!(live.sellers.len(), 2);
        assert_eq!(live.sellers[0].user, "C");
    }

    #[test]
    #[ignore = "canlı warframe.market isteği"]
    fn live_top_orders() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let live = rt.block_on(Market::default().top(&reqwest::Client::new(), "ash_prime_set")).unwrap();
        println!("{live:?}");
        assert!(live.sell.is_some());
    }
}
