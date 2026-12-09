//! Relic ödül ekranını okur: ekranın ödül isimlerinin olduğu bandının görüntüsünü alır,
//! Windows'un yerleşik OCR motoruyla metne çevirir ve item isimleriyle eşleştirir.
//!
//! Güvenlik: yalnızca ekran pikselleri okunur (GDI BitBlt). Warframe işlemine handle açılmaz,
//! belleği okunmaz, pencereye mesaj/tuş gönderilmez. Oyun penceresi sadece başlığından bulunur.
use serde::Serialize;

/// WFInfo'nun 1920x1080 / %100 arayüz ölçeğindeki ödül alanı ölçüleri.
const REWARD_WIDTH: f64 = 968.0;
/// İsimlerin bulunduğu bant: ekran merkezinin bu kadar üstünden...
const BAND_TOP: f64 = 175.0;
/// ...bu kadar üstüne kadar.
const BAND_BOTTOM: f64 = 5.0;
/// Bu oranın altındaki düzenlenme mesafesi eşleşme sayılır.
const MAX_RATIO: f64 = 0.25;

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    /// İstemci alanına göre fiziksel piksel.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub line: usize,
}

#[derive(Clone, Serialize, Debug, PartialEq)]
pub struct Slot {
    pub name: String,
    pub ratio: f64,
    /// Kartın yerleşeceği nokta (istemci alanına göre fiziksel piksel): slot ortası, isimlerin altı.
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Client {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

pub fn normalize(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '0' => 'o',
            '|' | '1' => 'l',
            '5' => 's',
            c if c.is_alphanumeric() => c.to_ascii_lowercase(),
            _ => ' ',
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn distance(a: &str, b: &str) -> usize {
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
        if row.iter().min().is_some_and(|&m| m * 100 > b.len() * 40) {
            return usize::MAX / 2;
        }
    }
    row[b.len()]
}

pub struct Names {
    list: Vec<(String, String, usize)>,
}

impl Names {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let list = names
            .into_iter()
            .map(|name| {
                let key = normalize(name);
                let count = key.split(' ').count();
                (name.to_owned(), key, count)
            })
            .collect();
        Self { list }
    }

    /// Bir slottaki kelimeler içinde en iyi eşleşen ismi bulur: (isim, oran, kelime aralığı).
    fn best(&self, words: &[String]) -> Option<(&str, f64, usize, usize)> {
        let mut best: Option<(&str, f64, usize, usize)> = None;
        for (name, key, count) in &self.list {
            for size in count.saturating_sub(1).max(1)..=count + 1 {
                for start in 0..words.len() {
                    let end = start + size;
                    if end > words.len() {
                        break;
                    }
                    let window = words[start..end].join(" ");
                    if window.len().abs_diff(key.len()) * 100 > key.len() * 40 {
                        continue;
                    }
                    let ratio = distance(&window, key) as f64 / key.len().max(window.len()).max(1) as f64;
                    let better = match best {
                        None => true,
                        Some((b_name, b_ratio, _, _)) => {
                            ratio < b_ratio - 1e-9 || ((ratio - b_ratio).abs() < 1e-9 && name.len() > b_name.len())
                        }
                    };
                    if ratio <= MAX_RATIO && better {
                        best = Some((name, ratio, start, end));
                    }
                }
            }
        }
        best
    }
}

/// Kelimeleri 1-4 ödüllü düzenlerin her birine göre slotlara böler ve en tutarlı düzeni seçer.
/// `left`/`width`: ödül alanının istemci içindeki yatay konumu; `fallback_y`: kelime yoksa kart yüksekliği.
pub fn read_rewards(words: &[Word], names: &Names, left: f64, width: f64, fallback_y: f64) -> Vec<Slot> {
    let mut best: (bool, usize, f64, Vec<Slot>) = (false, 0, f64::MAX, Vec::new());
    for count in (1..=4usize).rev() {
        let mut slots = Vec::new();
        let mut ratio_sum = 0.0;
        for index in 0..count {
            let slot_left = left + (4 - count) as f64 * width / 8.0 + index as f64 * width / 4.0;
            let slot_right = slot_left + width / 4.0;
            let mut inside: Vec<&Word> = words
                .iter()
                .filter(|w| {
                    let center = w.x + w.w / 2.0;
                    center >= slot_left && center < slot_right
                })
                .collect();
            inside.sort_by(|a, b| a.line.cmp(&b.line).then(a.x.total_cmp(&b.x)));
            let texts: Vec<String> = inside.iter().map(|w| normalize(&w.text)).filter(|t| !t.is_empty()).collect();
            let kept: Vec<&Word> = inside.iter().copied().filter(|w| !normalize(&w.text).is_empty()).collect();
            if let Some((name, ratio, start, end)) = names.best(&texts) {
                let used = &kept[start..end];
                let bottom = used.iter().map(|w| w.y + w.h).fold(f64::MIN, f64::max);
                ratio_sum += ratio;
                slots.push(Slot {
                    name: name.to_owned(),
                    ratio,
                    x: (slot_left + slot_right) / 2.0,
                    y: if bottom > f64::MIN { bottom + 6.0 } else { fallback_y },
                });
            }
        }
        let full = slots.len() == count;
        let key = (full, slots.len(), ratio_sum);
        let better = (key.0, key.1) > (best.0, best.1) || ((key.0, key.1) == (best.0, best.1) && key.2 < best.2);
        if better {
            best = (key.0, key.1, key.2, slots);
        }
    }
    best.3
}

/// İstemci alanı ölçüsüne ve arayüz ölçeğine göre ödül alanı (istemciye göre): (sol, üst, genişlik, yükseklik, ölçek).
pub fn reward_area(client: Client, ui_scale: f64) -> (f64, f64, f64, f64, f64) {
    let (cw, ch) = (f64::from(client.width), f64::from(client.height));
    let scale = (cw / 1920.0).min(ch / 1080.0) * ui_scale;
    let width = REWARD_WIDTH * scale + 24.0 * scale;
    let left = cw / 2.0 - width / 2.0;
    let top = ch / 2.0 - BAND_TOP * scale;
    let height = (BAND_TOP - BAND_BOTTOM) * scale;
    (left, top, width, height, scale)
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetClientRect, GetForegroundWindow, IsIconic};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn game_window() -> Option<HWND> {
        let title = wide("Warframe");
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        (!hwnd.is_null()).then_some(hwnd)
    }

    pub fn running() -> bool {
        game_window().is_some()
    }

    pub fn active() -> bool {
        game_window().is_some_and(|hwnd| unsafe { GetForegroundWindow() } == hwnd)
    }

    pub fn client() -> Option<Client> {
        let hwnd = game_window()?;
        unsafe {
            if IsIconic(hwnd) != 0 {
                return None;
            }
            let mut rect: RECT = std::mem::zeroed();
            if GetClientRect(hwnd, &mut rect) == 0 {
                return None;
            }
            let mut origin = POINT { x: 0, y: 0 };
            ClientToScreen(hwnd, &mut origin);
            let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
            (width > 0 && height > 0).then_some(Client { left: origin.x, top: origin.y, width, height })
        }
    }

    /// Ekranın bir dikdörtgenini `factor` kadar büyüterek BGRA (yukarıdan aşağı) olarak alır.
    pub fn capture(x: i32, y: i32, w: i32, h: i32, factor: f64) -> Result<(i32, i32, Vec<u8>), String> {
        unsafe {
            let (width, height) = ((f64::from(w) * factor) as i32, (f64::from(h) * factor) as i32);
            let screen = GetDC(std::ptr::null_mut());
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(memory, bitmap as HGDIOBJ);
            SetStretchBltMode(memory, HALFTONE);
            let copied = StretchBlt(memory, 0, 0, width, height, screen, x, y, w, h, SRCCOPY);
            let mut header: BITMAPINFO = std::mem::zeroed();
            header.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            header.bmiHeader.biWidth = width;
            header.bmiHeader.biHeight = -height;
            header.bmiHeader.biPlanes = 1;
            header.bmiHeader.biBitCount = 32;
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            let lines = GetDIBits(memory, bitmap, 0, height as u32, pixels.as_mut_ptr().cast(), &mut header, DIB_RGB_COLORS);
            SelectObject(memory, old);
            DeleteObject(bitmap as HGDIOBJ);
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            if copied == 0 || lines == 0 {
                return Err("Ekran görüntüsü alınamadı".into());
            }
            Ok((width, height, pixels))
        }
    }

    pub fn recognize(width: i32, height: i32, pixels: &[u8]) -> Result<Vec<(String, f64, f64, f64, f64, usize)>, String> {
        use windows::core::HSTRING;
        use windows::Globalization::Language;
        use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
        use windows::Media::Ocr::OcrEngine;
        use windows::Storage::Streams::DataWriter;
        let text = |error: windows::core::Error| error.message().to_string();
        let english = Language::CreateLanguage(&HSTRING::from("en-US")).map_err(text)?;
        let engine = if OcrEngine::IsLanguageSupported(&english).unwrap_or(false) {
            OcrEngine::TryCreateFromLanguage(&english)
        } else {
            OcrEngine::TryCreateFromUserProfileLanguages()
        }
        .map_err(|_| "Windows OCR kullanılamıyor (Ayarlar > Dil'den İngilizce dil paketi ekleyin)".to_owned())?;
        let writer = DataWriter::new().map_err(text)?;
        writer.WriteBytes(pixels).map_err(text)?;
        let buffer = writer.DetachBuffer().map_err(text)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, width, height).map_err(text)?;
        let result = engine.RecognizeAsync(&bitmap).map_err(text)?.join().map_err(text)?;
        let mut words = Vec::new();
        for (index, line) in result.Lines().map_err(text)?.into_iter().enumerate() {
            for word in line.Words().map_err(text)? {
                let r = word.BoundingRect().map_err(text)?;
                words.push((
                    word.Text().map_err(text)?.to_string(),
                    f64::from(r.X),
                    f64::from(r.Y),
                    f64::from(r.Width),
                    f64::from(r.Height),
                    index,
                ));
            }
        }
        Ok(words)
    }

    pub fn max_dimension() -> u32 {
        windows::Media::Ocr::OcrEngine::MaxImageDimension().unwrap_or(2600)
    }
}

#[cfg(windows)]
pub use win::{active, client, running};

/// Renkli (tema rengindeki) yazıyı koyu arka plandan ayırır: en parlak kanal → ters çevrilmiş gri.
/// OCR koyu yazı / açık zeminde daha iyi çalışır.
pub fn prepare(pixels: &mut [u8]) {
    let mut low = 255u8;
    let mut high = 0u8;
    for px in pixels.chunks_exact(4) {
        let v = px[0].max(px[1]).max(px[2]);
        low = low.min(v);
        high = high.max(v);
    }
    let span = f64::from(high.saturating_sub(low).max(1));
    for px in pixels.chunks_exact_mut(4) {
        let v = px[0].max(px[1]).max(px[2]);
        let stretched = (f64::from(v - low) / span * 255.0) as u8;
        let out = 255 - stretched;
        px[0] = out;
        px[1] = out;
        px[2] = out;
        px[3] = 255;
    }
}

pub struct Scan {
    pub client: Client,
    pub slots: Vec<Slot>,
    pub words: Vec<Word>,
    /// Hata ayıklama için işlenmiş görüntü.
    pub image: (i32, i32, Vec<u8>),
}

/// Oyun penceresinin ödül bandını okur ve ödülleri döndürür.
#[cfg(windows)]
pub fn scan(names: &Names, ui_scale: f64) -> Result<Scan, String> {
    let client = win::client().ok_or("Warframe penceresi bulunamadı (oyun açık ve simge durumunda değil mi?)")?;
    let (left, top, width, height, scale) = reward_area(client, ui_scale);
    let max = f64::from(win::max_dimension());
    // 1080p'de yazıyı ~2 kat büyüt: Windows OCR küçük yazıda zorlanır.
    let factor = (2.0 / scale).clamp(1.0, 3.0).min(max / width.max(1.0));
    let (w, h, mut pixels) = win::capture(
        client.left + left as i32,
        client.top + top as i32,
        width as i32,
        height as i32,
        factor,
    )?;
    prepare(&mut pixels);
    let raw = win::recognize(w, h, &pixels)?;
    let words: Vec<Word> = raw
        .into_iter()
        .map(|(text, x, y, ww, hh, line)| Word {
            text,
            x: left + x / factor,
            y: top + y / factor,
            w: ww / factor,
            h: hh / factor,
            line,
        })
        .collect();
    let fallback_y = f64::from(client.height) / 2.0 - 20.0 * scale;
    let slots = read_rewards(&words, names, left, width, fallback_y);
    Ok(Scan { client, slots, words, image: (w, h, pixels) })
}

/// Oyunun arayüz ölçeği: `EE.cfg` içindeki `Flash.FlashDrawScale=` (yoksa %100). Dosya yalnızca okunur.
pub fn game_ui_scale() -> f64 {
    let Some(dir) = std::env::var_os("LOCALAPPDATA") else { return 1.0 };
    let path = std::path::PathBuf::from(dir).join("Warframe").join("EE.cfg");
    let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    text.lines()
        .find_map(|line| line.trim().strip_prefix("Flash.FlashDrawScale="))
        .and_then(|value| value.trim().parse::<f64>().ok())
        .map_or(1.0, |scale| scale.clamp(0.5, 1.25))
}

/// Envanter taraması: oyun istemci alanının tamamını üst üste binen 4 parçada büyüterek okur.
/// Döner: (istemci, 1080p'ye göre ölçek, kelimeler). Parçalar arası satır numaraları çakışmaz.
#[cfg(windows)]
pub fn read_client() -> Result<(Client, f64, Vec<Word>), String> {
    let client = win::client().ok_or("Warframe penceresi bulunamadı")?;
    let (cw, ch) = (f64::from(client.width), f64::from(client.height));
    let scale = (cw / 1920.0).min(ch / 1080.0);
    let max = f64::from(win::max_dimension());
    // Bir kutucuk (adet + isim) tamamen en az bir parçada kalsın diye bindirme payı.
    let overlap = 280.0 * scale;
    let (part_w, part_h) = ((cw / 2.0 + overlap / 2.0).min(cw), (ch / 2.0 + overlap / 2.0).min(ch));
    let factor = (1.8 / scale).clamp(1.0, 2.5).min(max / part_w).min(max / part_h);
    let mut words = Vec::new();
    let mut line_base = 0;
    for (column, row) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let x = if column == 0 { 0.0 } else { cw - part_w };
        let y = if row == 0 { 0.0 } else { ch - part_h };
        let (w, h, mut pixels) =
            win::capture(client.left + x as i32, client.top + y as i32, part_w as i32, part_h as i32, factor)?;
        prepare(&mut pixels);
        let mut lines = 0;
        for (text, wx, wy, ww, wh, line) in win::recognize(w, h, &pixels)? {
            lines = lines.max(line + 1);
            words.push(Word { text, x: x + wx / factor, y: y + wy / factor, w: ww / factor, h: wh / factor, line: line_base + line });
        }
        line_base += lines;
    }
    Ok((client, scale, words))
}

/// Hata ayıklama: işlenmiş görüntüyü BMP olarak kaydeder.
pub fn save_bmp(path: &std::path::Path, width: i32, height: i32, pixels: &[u8]) -> std::io::Result<()> {
    let size = 54 + pixels.len() as u32;
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&(-height).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    out.extend_from_slice(pixels);
    std::fs::write(path, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        Names::new([
            "Akstiletto Prime Barrel",
            "Nikana Prime Blueprint",
            "Forma Blueprint",
            "Ash Prime Chassis Blueprint",
            "Braton Prime Stock",
            "Braton Prime Receiver",
        ])
    }

    /// Bir slot ortasına (cx) iki satıra bölünmüş isim yerleştirir.
    fn place(words: &mut Vec<Word>, cx: f64, first: &str, second: &str, line: usize) {
        for (row, text) in [first, second].iter().enumerate() {
            let parts: Vec<&str> = text.split(' ').collect();
            let total = parts.len() as f64 * 70.0;
            for (i, part) in parts.iter().enumerate() {
                words.push(Word {
                    text: (*part).to_owned(),
                    x: cx - total / 2.0 + i as f64 * 70.0,
                    y: 400.0 + row as f64 * 24.0,
                    w: 60.0,
                    h: 20.0,
                    line: line * 2 + row,
                });
            }
        }
    }

    #[test]
    fn reads_four_rewards_with_ocr_noise() {
        let (left, width) = (476.0, 968.0);
        let mut words = Vec::new();
        let slot = width / 4.0;
        place(&mut words, left + slot * 0.5, "AKSTILETTO PRIME", "BARREL", 0);
        place(&mut words, left + slot * 1.5, "NIKANA PR1ME", "BLUEPRINT", 1);
        place(&mut words, left + slot * 2.5, "FORMA", "BLUEPRINT", 2);
        place(&mut words, left + slot * 3.5, "ASH PRIME CHASSIS", "BLUEPR1NT", 3);
        let slots = read_rewards(&words, &names(), left, width, 500.0);
        let got: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(got, ["Akstiletto Prime Barrel", "Nikana Prime Blueprint", "Forma Blueprint", "Ash Prime Chassis Blueprint"]);
        assert!(slots[0].y > 440.0);
    }

    #[test]
    fn reads_three_and_two_reward_layouts() {
        let (left, width) = (476.0, 968.0);
        let eighth = width / 8.0;
        let mut words = Vec::new();
        place(&mut words, left + eighth * 2.0, "BRATON PRIME", "STOCK", 0);
        place(&mut words, left + eighth * 4.0, "BRATON PRIME", "RECEIVER", 1);
        place(&mut words, left + eighth * 6.0, "FORMA", "BLUEPRINT", 2);
        let slots = read_rewards(&words, &names(), left, width, 500.0);
        let got: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(got, ["Braton Prime Stock", "Braton Prime Receiver", "Forma Blueprint"]);

        let mut words = Vec::new();
        place(&mut words, left + eighth * 3.0, "FORMA", "BLUEPRINT", 0);
        place(&mut words, left + eighth * 5.0, "NIKANA PRIME", "BLUEPRINT", 1);
        let slots = read_rewards(&words, &names(), left, width, 500.0);
        let got: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(got, ["Forma Blueprint", "Nikana Prime Blueprint"]);
    }

    #[test]
    fn ignores_unrelated_text() {
        let words = vec![Word { text: "Squad".into(), x: 600.0, y: 400.0, w: 60.0, h: 20.0, line: 0 }];
        assert!(read_rewards(&words, &names(), 476.0, 968.0, 500.0).is_empty());
    }

    #[test]
    #[ignore = "açık Warframe penceresinin ekranını Windows OCR ile okur"]
    fn live_scan_reads_game_window() {
        let scan = scan(&names(), 1.0).unwrap();
        println!("istemci {:?}, {} kelime, {} ödül", scan.client, scan.words.len(), scan.slots.len());
        for word in &scan.words {
            println!("  satır {} x={:.0} y={:.0} {}", word.line, word.x, word.y, word.text);
        }
        let path = std::env::temp_dir().join("wf-overlay-tr-live.bmp");
        save_bmp(&path, scan.image.0, scan.image.1, &scan.image.2).unwrap();
        println!("görüntü: {}", path.display());
    }

    /// WF_SYNTH=dosya.bgra (1056x181, BGRA): 1080p ödül bandı benzeri görüntüyü 2x büyütüp OCR'dan geçirir.
    #[test]
    #[ignore = "WF_SYNTH ortam değişkeninde sentetik görüntü ister"]
    fn synthetic_reward_strip() {
        let path = std::env::var("WF_SYNTH").unwrap();
        let (sw, sh) = (1056usize, 181usize);
        let src = std::fs::read(path).unwrap();
        let (w, h) = (sw * 2, sh * 2);
        let mut pixels = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let s = ((y / 2) * sw + x / 2) * 4;
                pixels[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
        prepare(&mut pixels);
        let raw = win::recognize(w as i32, h as i32, &pixels).unwrap();
        let words: Vec<Word> = raw
            .into_iter()
            .map(|(text, x, y, ww, hh, line)| Word { text, x: x / 2.0, y: y / 2.0, w: ww / 2.0, h: hh / 2.0, line })
            .collect();
        for word in &words {
            println!("  satır {} x={:.0} {}", word.line, word.x, word.text);
        }
        let slots = read_rewards(&words, &names(), 0.0, 1056.0, 0.0);
        let got: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(got, ["Akstiletto Prime Barrel", "Nikana Prime Blueprint", "Forma Blueprint", "Ash Prime Chassis Blueprint"]);
    }

    #[test]
    fn reward_area_scales_with_resolution() {
        let (left, _, width, _, scale) = reward_area(Client { left: 0, top: 0, width: 2560, height: 1440 }, 1.0);
        assert!((scale - 1.3333).abs() < 0.01);
        assert!((left + width / 2.0 - 1280.0).abs() < 0.5);
        let (_, _, _, _, scale) = reward_area(Client { left: 0, top: 0, width: 3440, height: 1440 }, 1.0);
        assert!((scale - 1.3333).abs() < 0.01, "ultrawide uses height");
    }
}
