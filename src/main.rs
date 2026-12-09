#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! WF Overlay TR: Warframe relic ödül fiyat overlay'i ve relic envanteri.
//!
//! Ban riski olmaması için SALT OKUNUR çalışır:
//! - EE.log'u okur (oyunun kendi yazdığı metin dosyası),
//! - ekranın görüntüsünü alıp Windows OCR ile okur,
//! - fiyatları herkese açık web API'lerinden çeker.
//! Oyunun belleğine, dosyalarına, ağ trafiğine dokunmaz; oyuna tuş/fare göndermez.
mod data;
mod eelog;
mod market;
mod ocr;
mod overlay;
mod relics;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
struct Settings {
    /// Oyundaki arayüz ölçeği (HUD Scale), yüzde. 0 = EE.cfg'den otomatik.
    ui_scale: u32,
    hotkey: String,
    inventory_hotkey: String,
    auto_scan: bool,
    show_seconds: u64,
    live_prices: bool,
    /// Relic ödül ekranı geldiğinde seçilen relic'i envanterden 1 düş.
    auto_consume: bool,
    debug_capture: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_scale: 0,
            hotkey: "Ctrl+Alt+F".into(),
            inventory_hotkey: "Ctrl+Alt+I".into(),
            auto_scan: true,
            show_seconds: 15,
            live_prices: true,
            auto_consume: true,
            debug_capture: false,
        }
    }
}

impl Settings {
    fn ui_scale(&self) -> f64 {
        if self.ui_scale == 0 {
            ocr::game_ui_scale()
        } else {
            f64::from(self.ui_scale.clamp(50, 100)) / 100.0
        }
    }
}

#[derive(Clone, Serialize)]
struct HistoryEntry {
    at: u64,
    cards: Vec<overlay::Card>,
}

struct AppState {
    client: reqwest::Client,
    market: market::Market,
    catalog: Mutex<Option<Arc<data::Catalog>>>,
    names: Mutex<Option<Arc<ocr::Names>>>,
    settings: Mutex<Settings>,
    scanning: AtomicBool,
    log_found: AtomicBool,
    shown_at: Mutex<Option<Instant>>,
    history: Mutex<Vec<HistoryEntry>>,
    inventory: Mutex<relics::Store>,
    inventory_scanning: AtomicBool,
    /// EE.log'da görev için seçildiği görülen relic.
    equipped: Mutex<Option<relics::Key>>,
}

#[derive(Serialize)]
struct Status {
    warframe_running: bool,
    log_found: bool,
    log_path: Option<String>,
    parts: usize,
    prices_at: u64,
    settings: Settings,
    game_ui_scale: f64,
    cache_dir: String,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn cache_dir(app: &AppHandle) -> PathBuf {
    app.path().app_cache_dir().unwrap_or_else(|_| std::env::temp_dir().join("wf-overlay-tr"))
}

fn config_dir(app: &AppHandle) -> PathBuf {
    app.path().app_config_dir().unwrap_or_else(|_| std::env::temp_dir().join("wf-overlay-tr"))
}

fn settings_path(app: &AppHandle) -> PathBuf {
    config_dir(app).join("settings.json")
}

/// Taranan relic envanterinin kaydedildiği dosya.
fn inventory_path(app: &AppHandle) -> PathBuf {
    config_dir(app).join("relics.json")
}

fn save_inventory(app: &AppHandle, store: &relics::Store) -> Result<(), String> {
    let path = inventory_path(app);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

async fn catalog(app: &AppHandle, force: bool) -> Result<Arc<data::Catalog>, String> {
    let state = app.state::<AppState>();
    if !force {
        if let Some(catalog) = state.catalog.lock().unwrap().clone() {
            return Ok(catalog);
        }
    }
    let catalog = Arc::new(data::load(&state.client, cache_dir(app), force).await?);
    let names = Arc::new(ocr::Names::new(catalog.parts.iter().map(|p| p.name.as_str())));
    *state.catalog.lock().unwrap() = Some(catalog.clone());
    *state.names.lock().unwrap() = Some(names);
    let _ = app.emit("data-loaded", catalog.parts.len());
    Ok(catalog)
}

fn mark_best(cards: &mut [overlay::Card]) {
    let value = |c: &overlay::Card| c.sell.map(f64::from).or(c.avg).unwrap_or(0.0);
    let top = cards.iter().map(value).fold(0.0, f64::max);
    for card in cards.iter_mut() {
        card.best = top > 0.0 && (value(card) - top).abs() < 1e-9;
    }
}

struct ScanGuard<'a>(&'a AtomicBool);
impl Drop for ScanGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

// ---------------- Relic ödül ekranı ----------------

/// Ödül ekranını okur, overlay'i gösterir, sonra canlı fiyatlarla günceller.
async fn run_scan(app: AppHandle, auto: bool) -> Result<usize, String> {
    let state = app.state::<AppState>();
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err("Zaten taranıyor".into());
    }
    let _guard = ScanGuard(&state.scanning);
    let catalog = catalog(&app, false).await?;
    let names = state.names.lock().unwrap().clone().ok_or("Veri yüklenmedi")?;
    let settings = state.settings.lock().unwrap().clone();
    let ui_scale = settings.ui_scale();
    // Otomatik tetiklemede ödül kartlarının açılma animasyonunu bekle, okunamazsa birkaç kez dene.
    let attempts = if auto { 5 } else { 1 };
    if auto {
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }
    let mut scan = None;
    for attempt in 0..attempts {
        let names = names.clone();
        let result = tauri::async_runtime::spawn_blocking(move || ocr::scan(&names, ui_scale))
            .await
            .map_err(|e| e.to_string())??;
        let done = !result.slots.is_empty();
        scan = Some(result);
        if done || attempt + 1 == attempts {
            break;
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    let scan = scan.ok_or("Tarama yapılamadı")?;
    if settings.debug_capture {
        let dir = cache_dir(&app);
        let _ = std::fs::create_dir_all(&dir);
        let (w, h, pixels) = &scan.image;
        let _ = ocr::save_bmp(&dir.join("son-tarama.bmp"), *w, *h, pixels);
        let _ = std::fs::write(dir.join("son-tarama.txt"), words_text(&scan.words));
    }
    if scan.slots.is_empty() {
        return Err(format!("Ödül okunamadı ({} kelime görüldü). Arayüz ölçeği ayarını kontrol et.", scan.words.len()));
    }
    let (window, css) = overlay::place(&app, scan.client)?;
    let mut cards: Vec<overlay::Card> = scan
        .slots
        .iter()
        .map(|slot| {
            let part = catalog.get(&slot.name);
            overlay::Card {
                name: slot.name.clone(),
                slug: part.and_then(|p| p.slug.clone()),
                ducats: part.map_or(0, |p| p.ducats),
                avg: part.and_then(|p| p.avg),
                volume: part.map_or(0, |p| p.volume),
                vaulted: part.is_some_and(|p| p.vaulted),
                sell: None,
                buy: None,
                best: false,
                x: slot.x / css,
                y: slot.y / css,
            }
        })
        .collect();
    mark_best(&mut cards);
    let count = cards.len();
    *state.shown_at.lock().unwrap() = Some(Instant::now());
    overlay::show(&app, &window, overlay::Payload { cards: cards.clone(), live: false }, settings.show_seconds);
    if settings.live_prices {
        for index in 0..cards.len() {
            let Some(slug) = cards[index].slug.clone() else { continue };
            if let Ok(live) = state.market.top(&state.client, &slug).await {
                for card in cards.iter_mut().filter(|c| c.slug.as_deref() == Some(&slug)) {
                    card.sell = live.sell;
                    card.buy = live.buy;
                }
            }
        }
        mark_best(&mut cards);
        overlay::update(&app, overlay::Payload { cards: cards.clone(), live: true });
    }
    let entry = HistoryEntry { at: now(), cards };
    {
        let mut history = state.history.lock().unwrap();
        history.insert(0, entry.clone());
        history.truncate(30);
    }
    let _ = app.emit("scan-result", entry);
    Ok(count)
}

fn words_text(words: &[ocr::Word]) -> String {
    words
        .iter()
        .map(|w| format!("satır {:>3}  x={:>6.0} y={:>5.0}  {}", w.line, w.x, w.y, w.text))
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------- Relic envanteri ----------------

#[derive(Clone, Serialize)]
struct Consumed {
    relic: String,
    before: u32,
    after: u32,
}

fn relic_label(key: &relics::Key) -> String {
    format!("{} {} {}", key.era, key.code, relics::REFINEMENTS[key.refinement.min(3)])
}

/// Ödül ekranı açıldığında seçili relic harcanır: envanterden 1 düş.
fn consume_equipped(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.settings.lock().unwrap().auto_consume {
        return;
    }
    let Some(key) = state.equipped.lock().unwrap().clone() else { return };
    let mut store = state.inventory.lock().unwrap();
    let Some(before) = store.get(&key) else { return };
    let after = before.saturating_sub(1);
    store.set(key.clone(), after);
    store.updated = now();
    let _ = save_inventory(app, &store);
    drop(store);
    let _ = app.emit("inventory-changed", ());
    let _ = app.emit("relic-consumed", Consumed { relic: relic_label(&key), before, after });
}

fn set_inventory_status(app: &AppHandle, client: Option<ocr::Client>, active: bool, session: &HashMap<relics::Key, u32>) {
    let hotkey = app.state::<AppState>().settings.lock().unwrap().inventory_hotkey.clone();
    let status = overlay::InventoryStatus { active, kinds: session.len(), total: session.values().sum(), hotkey };
    overlay::inventory_status(app, client, status.clone());
    let _ = app.emit("inventory-status", status);
}

/// Kullanıcı Inventory > Relics ekranını kaydırırken ekranı sürekli okur; durdurulunca kaydeder.
async fn inventory_loop(app: AppHandle) -> Result<(), String> {
    let catalog = catalog(&app, false).await?;
    let known: Arc<HashSet<(String, String)>> =
        Arc::new(catalog.relics.iter().map(|r| (r.era.clone(), r.code.clone())).collect());
    let state = app.state::<AppState>();
    let mut session: HashMap<relics::Key, u32> = HashMap::new();
    let mut last_words: Vec<ocr::Word> = Vec::new();
    set_inventory_status(&app, ocr::client(), true, &session);
    while state.inventory_scanning.load(Ordering::SeqCst) {
        // Yalnızca Warframe öndeyken oku: başka pencerelerin içeriğini okumayalım.
        if ocr::active() {
            let ui_scale = state.settings.lock().unwrap().ui_scale();
            let known = known.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                let (client, scale, words) = ocr::read_client()?;
                let seen = relics::parse_inventory(&words, scale * ui_scale, |era, code| {
                    known.contains(&(era.to_owned(), code.to_owned()))
                });
                Ok::<_, String>((client, seen, words))
            })
            .await
            .map_err(|e| e.to_string())?;
            if let Ok((client, seen, words)) = result {
                for item in seen {
                    let count = session.entry(item.key).or_insert(0);
                    *count = (*count).max(item.count);
                }
                last_words = words;
                set_inventory_status(&app, Some(client), true, &session);
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    if state.settings.lock().unwrap().debug_capture {
        let dir = cache_dir(&app);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("son-envanter.txt"), words_text(&last_words));
    }
    if !session.is_empty() {
        let mut store = state.inventory.lock().unwrap();
        for (key, count) in &session {
            store.set(key.clone(), *count);
        }
        store.updated = now();
        save_inventory(&app, &store)?;
    }
    set_inventory_status(&app, None, false, &session);
    overlay::hide(&app);
    let _ = app.emit("inventory-changed", ());
    Ok(())
}

fn start_inventory(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    if !ocr::running() {
        return Err("Warframe açık değil".into());
    }
    if state.inventory_scanning.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = inventory_loop(app.clone()).await {
            app.state::<AppState>().inventory_scanning.store(false, Ordering::SeqCst);
            let _ = app.emit("inventory-error", error);
        }
    });
    Ok(())
}

fn stop_inventory(app: &AppHandle) {
    app.state::<AppState>().inventory_scanning.store(false, Ordering::SeqCst);
}

#[derive(Serialize)]
struct InventoryInfo {
    view: relics::View,
    path: String,
    scanning: bool,
    equipped: Option<String>,
}

#[tauri::command]
async fn inventory_get(app: AppHandle) -> Result<InventoryInfo, String> {
    let catalog = catalog(&app, false).await?;
    let state = app.state::<AppState>();
    let view = relics::view(&state.inventory.lock().unwrap(), &catalog.relics, &catalog.parts);
    let equipped = state.equipped.lock().unwrap().as_ref().map(relic_label);
    let scanning = state.inventory_scanning.load(Ordering::SeqCst);
    Ok(InventoryInfo { view, path: inventory_path(&app).display().to_string(), scanning, equipped })
}

/// Ana penceredeki düğme: oyuna geçmen için önce bekler, sonra taramayı başlatır.
#[tauri::command]
async fn inventory_start(app: AppHandle, delay_ms: u64) -> Result<(), String> {
    tokio::time::sleep(Duration::from_millis(delay_ms.min(10_000))).await;
    start_inventory(&app)
}

#[tauri::command]
fn inventory_stop(app: AppHandle) {
    stop_inventory(&app);
}

#[tauri::command]
fn inventory_set(app: AppHandle, state: State<AppState>, era: String, code: String, refinement: usize, count: u32) -> Result<(), String> {
    let mut store = state.inventory.lock().unwrap();
    store.set(relics::Key { era, code, refinement: refinement.min(3) }, count);
    store.updated = now();
    save_inventory(&app, &store)?;
    drop(store);
    let _ = app.emit("inventory-changed", ());
    Ok(())
}

#[tauri::command]
fn inventory_clear(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let mut store = state.inventory.lock().unwrap();
    *store = relics::Store { entries: Vec::new(), updated: now() };
    save_inventory(&app, &store)?;
    drop(store);
    let _ = app.emit("inventory-changed", ());
    Ok(())
}

#[derive(Serialize)]
struct RewardLive {
    name: String,
    live: Option<market::Live>,
}

/// Bir relic'in droplarının warframe.market canlı fiyatları.
#[tauri::command]
async fn relic_live(app: AppHandle, era: String, code: String) -> Result<Vec<RewardLive>, String> {
    let catalog = catalog(&app, false).await?;
    let state = app.state::<AppState>();
    let relic = catalog
        .relics
        .iter()
        .find(|r| r.era == era && r.code == code)
        .ok_or("Relic bulunamadı")?;
    let mut out = Vec::new();
    for reward in &relic.rewards {
        let slug = catalog.get(&reward.name).and_then(|p| p.slug.clone());
        let live = match slug {
            Some(slug) => state.market.top(&state.client, &slug).await.ok(),
            None => None,
        };
        out.push(RewardLive { name: reward.name.clone(), live });
    }
    Ok(out)
}

// ---------------- Genel komutlar ----------------

fn register_hotkeys(app: &AppHandle, settings: &Settings) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    let _ = shortcuts.unregister_all();
    for hotkey in [&settings.hotkey, &settings.inventory_hotkey] {
        if hotkey.trim().is_empty() {
            continue;
        }
        shortcuts.register(hotkey.as_str()).map_err(|e| format!("Kısayol kaydedilemedi ({hotkey}): {e}"))?;
    }
    Ok(())
}

fn same_shortcut(text: &str, shortcut: &Shortcut) -> bool {
    text.parse::<Shortcut>().is_ok_and(|s| s.id() == shortcut.id())
}

#[tauri::command]
fn get_status(app: AppHandle, state: State<AppState>) -> Status {
    let catalog = state.catalog.lock().unwrap().clone();
    Status {
        warframe_running: ocr::running(),
        log_found: state.log_found.load(Ordering::SeqCst),
        log_path: eelog::path().map(|p| p.display().to_string()),
        parts: catalog.as_ref().map_or(0, |c| c.parts.len()),
        prices_at: catalog.as_ref().map_or(0, |c| c.prices_at),
        settings: state.settings.lock().unwrap().clone(),
        game_ui_scale: ocr::game_ui_scale(),
        cache_dir: cache_dir(&app).display().to_string(),
    }
}

#[tauri::command]
async fn refresh_data(app: AppHandle) -> Result<usize, String> {
    Ok(catalog(&app, true).await?.parts.len())
}

#[tauri::command]
fn save_settings(app: AppHandle, state: State<AppState>, settings: Settings) -> Result<(), String> {
    let mut settings = settings;
    if settings.ui_scale != 0 {
        settings.ui_scale = settings.ui_scale.clamp(50, 100);
    }
    settings.show_seconds = settings.show_seconds.clamp(3, 120);
    if !settings.hotkey.trim().is_empty() && settings.hotkey.trim() == settings.inventory_hotkey.trim() {
        return Err("İki kısayol aynı olamaz".into());
    }
    register_hotkeys(&app, &settings)?;
    let path = settings_path(&app);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    *state.settings.lock().unwrap() = settings;
    Ok(())
}

/// Ana penceredeki "Şimdi tara" düğmesi: oyuna geçmen için önce bekler.
#[tauri::command]
async fn scan_now(app: AppHandle, delay_ms: u64) -> Result<usize, String> {
    tokio::time::sleep(Duration::from_millis(delay_ms.min(10_000))).await;
    run_scan(app, false).await
}

#[tauri::command]
async fn search_parts(app: AppHandle, query: String) -> Result<Vec<data::Part>, String> {
    let catalog = catalog(&app, false).await?;
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let mut found: Vec<data::Part> = catalog
        .parts
        .iter()
        .filter(|p| {
            let name = p.name.to_lowercase();
            words.iter().all(|w| name.contains(w.as_str()))
        })
        .cloned()
        .collect();
    found.sort_by(|a, b| b.avg.unwrap_or(0.0).total_cmp(&a.avg.unwrap_or(0.0)));
    found.truncate(25);
    Ok(found)
}

#[tauri::command]
async fn live_price(state: State<'_, AppState>, slug: String) -> Result<market::Live, String> {
    if !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Geçersiz slug".into());
    }
    state.market.top(&state.client, &slug).await
}

#[tauri::command]
fn get_history(state: State<AppState>) -> Vec<HistoryEntry> {
    state.history.lock().unwrap().clone()
}

#[tauri::command]
fn hide_overlay(app: AppHandle) {
    overlay::hide(&app);
}

fn on_log_event(app: &AppHandle, event: eelog::Event) {
    let state = app.state::<AppState>();
    match event {
        eelog::Event::Equip(text) => {
            if let Some(key) = relics::parse_equip(&text) {
                let _ = app.emit("relic-equipped", relic_label(&key));
                *state.equipped.lock().unwrap() = Some(key);
            }
        }
        eelog::Event::Rewards => {
            consume_equipped(app);
            if !state.settings.lock().unwrap().auto_scan {
                return;
            }
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = run_scan(app.clone(), true).await {
                    let _ = app.emit("scan-error", error);
                }
            });
        }
        eelog::Event::Closed => {
            // Görev bitti: seçili relic artık geçerli değil.
            *state.equipped.lock().unwrap() = None;
            let shown = *state.shown_at.lock().unwrap();
            if shown.is_some_and(|at| at.elapsed() > Duration::from_secs(3)) {
                overlay::hide(app);
            }
        }
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let state = app.state::<AppState>();
                    let settings = state.settings.lock().unwrap().clone();
                    if same_shortcut(&settings.inventory_hotkey, shortcut) {
                        if state.inventory_scanning.load(Ordering::SeqCst) {
                            stop_inventory(app);
                        } else if ocr::active() {
                            if let Err(error) = start_inventory(app) {
                                let _ = app.emit("inventory-error", error);
                            }
                        }
                    } else if same_shortcut(&settings.hotkey, shortcut) && ocr::active() {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Err(error) = run_scan(app.clone(), false).await {
                                let _ = app.emit("scan-error", error);
                            }
                        });
                    }
                })
                .build(),
        )
        .setup(|app| {
            let handle = app.handle().clone();
            let settings: Settings = std::fs::read(settings_path(&handle))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            let inventory: relics::Store = std::fs::read(inventory_path(&handle))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| e.to_string())?;
            app.manage(AppState {
                client,
                market: market::Market::default(),
                catalog: Mutex::new(None),
                names: Mutex::new(None),
                settings: Mutex::new(settings.clone()),
                scanning: AtomicBool::new(false),
                log_found: AtomicBool::new(false),
                shown_at: Mutex::new(None),
                history: Mutex::new(Vec::new()),
                inventory: Mutex::new(inventory),
                inventory_scanning: AtomicBool::new(false),
                equipped: Mutex::new(None),
            });
            if let Err(error) = register_hotkeys(&handle, &settings) {
                eprintln!("{error}");
            }
            // Overlay sayfası önceden yüklensin: ödül ekranında gecikme olmasın.
            let _ = overlay::ensure(&handle);
            let preload = handle.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = catalog(&preload, false).await {
                    let _ = preload.emit("data-error", error);
                }
            });
            let events = handle.clone();
            let status = handle.clone();
            eelog::watch(
                move |event| on_log_event(&events, event),
                move |found| {
                    status.state::<AppState>().log_found.store(found, Ordering::SeqCst);
                    let _ = status.emit("log-status", found);
                },
            );
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    window.app_handle().exit(0);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            refresh_data,
            save_settings,
            scan_now,
            search_parts,
            live_price,
            get_history,
            hide_overlay,
            inventory_get,
            inventory_start,
            inventory_stop,
            inventory_set,
            inventory_clear,
            relic_live
        ])
        .run(tauri::generate_context!())
        .expect("uygulama başlatılamadı");
}
