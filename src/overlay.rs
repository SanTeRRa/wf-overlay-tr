//! Oyunun üstünde duran şeffaf, tıklamaları geçiren relic ödül penceresi.
//! Ayrı bir pencere olarak çizilir; oyuna enjekte edilmez.
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "relic-overlay";
static GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Serialize, Debug)]
pub struct Card {
    pub name: String,
    pub slug: Option<String>,
    pub ducats: u32,
    pub avg: Option<f64>,
    pub volume: u32,
    pub vaulted: bool,
    pub sell: Option<u32>,
    pub buy: Option<u32>,
    pub best: bool,
    /// Overlay penceresine göre CSS pikseli.
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Serialize)]
pub struct Payload {
    pub cards: Vec<Card>,
    pub live: bool,
}

pub fn ensure(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(window);
    }
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
        .title("WF Overlay TR · Relic")
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .resizable(false)
        .visible(false)
        .focused(false)
        .focusable(false)
        .build()
        .map_err(|e| e.to_string())?;
    window.set_ignore_cursor_events(true).map_err(|e| e.to_string())?;
    // Kendi overlay'imiz ekran görüntülerine girmesin: OCR kartlarımızı ya da durum yazısını okumasın.
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
        unsafe { SetWindowDisplayAffinity(hwnd.0 as _, WDA_EXCLUDEFROMCAPTURE) };
    }
    Ok(window)
}

#[derive(Clone, Serialize)]
pub struct InventoryStatus {
    pub active: bool,
    pub kinds: usize,
    pub total: u32,
    pub hotkey: String,
}

/// Envanter taraması sürerken sol üstte durum yazısı (zamanlayıcı yok).
pub fn inventory_status(app: &AppHandle, client: Option<crate::ocr::Client>, status: InventoryStatus) {
    if status.active {
        if let Some(client) = client {
            if let Ok((window, _)) = place(app, client) {
                let _ = window.show();
            }
        }
    }
    let _ = app.emit_to(LABEL, "inventory-status", status);
}

/// Pencereyi oyun istemci alanının üstüne taşır ve CSS ölçeğini döndürür.
pub fn place(app: &AppHandle, client: crate::ocr::Client) -> Result<(tauri::WebviewWindow, f64), String> {
    let window = ensure(app)?;
    let _ = window.set_position(tauri::PhysicalPosition::new(client.left, client.top));
    let _ = window.set_size(tauri::PhysicalSize::new(client.width as u32, client.height as u32));
    let scale = window.scale_factor().unwrap_or(1.0);
    Ok((window, scale))
}

/// Kartları gösterir; `seconds` sonra (bu arada yeni tarama olmadıysa) gizler.
pub fn show(app: &AppHandle, window: &tauri::WebviewWindow, payload: Payload, seconds: u64) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = window.show();
    let _ = window.set_always_on_top(true);
    let _ = app.emit_to(LABEL, "relic-rewards", payload.clone());
    let app = app.clone();
    std::thread::spawn(move || {
        // Pencere yeni oluşturulduysa sayfa henüz yükleniyor olabilir: bir kez daha gönder.
        std::thread::sleep(Duration::from_millis(600));
        if GENERATION.load(Ordering::SeqCst) == generation {
            let _ = app.emit_to(LABEL, "relic-rewards", payload);
        }
        std::thread::sleep(Duration::from_secs(seconds.max(3)));
        if GENERATION.load(Ordering::SeqCst) == generation {
            hide(&app);
        }
    });
}

/// Aynı taramanın canlı fiyatlarla güncellenmiş hali (zamanlayıcıyı sıfırlamaz).
pub fn update(app: &AppHandle, payload: Payload) {
    let _ = app.emit_to(LABEL, "relic-rewards", payload);
}

pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
}
