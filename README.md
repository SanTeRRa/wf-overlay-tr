# WF Overlay TR

Warframe için AlecaFrame / WFInfo tarzı, **ban riski olmayan** (salt okunur) relic ödül fiyat overlay'i.
Rust + Tauri 2, Türkçe arayüz.

## Ne yapar

- Relic açıp ödül seçim ekranı geldiğinde **otomatik** devreye girer (EE.log'daki `Pause countdown done` / `Got rewards` satırları).
- Ödül isimlerini Windows'un yerleşik OCR motoruyla okur (1–4 oyuncu düzeni otomatik algılanır, iki satıra bölünmüş isimler dahil).
- Her ödülün üstüne kart koyar: **warframe.market canlı en düşük satış** (oyundaki/çevrimiçi satıcılar), en yüksek alış,
  günlük ortalama, **ducat**, vault durumu. En değerli ödül altınla işaretlenir.
- Ana pencerede: son taramalar, fiyat arama (canlı ilanlar + `/w` mesajı kopyalama), ayarlar.
- Elle tarama kısayolu: **Ctrl+Alt+F** (yalnızca Warframe öndeyken çalışır, ayarlardan değiştirilebilir).

### Relic envanteri

- Oyunda **Inventory > Relics** ekranını aç, **Ctrl+Alt+I** ile taramayı başlat, sayfayı **kendin** kaydır, aynı tuşla bitir.
  Ekran OCR ile okunur (relic adı, refinement, adet); sonuç `relics.json` dosyasına kaydedilir. Oyunda *Interface > Item Labels* açık olmalı.
- Her relic için **beklenen platin / ducat** (refinement düşme oranlarıyla), en değerli drop, vault durumu; adetler elle düzeltilebilir.
- Droplar listelenir; tek tıkla dropların **warframe.market canlı** satış/alış fiyatları çekilir.
- **Otomatik düşme:** relic seçince oyun EE.log'a `want to equip Lith C15 Relic [RADIANT]` yazar; ödül ekranı açılınca o relic envanterden 1 azalır.
- Arayüz ölçeği EE.cfg'deki `Flash.FlashDrawScale` değerinden otomatik okunur (ayarda 0 = otomatik).

## Ban güvenliği: kesin kurallar

DE'nin [Third-Party Software and You](https://support.warframe.com/hc/en-us/articles/360030014351-Third-Party-Software-and-You)
makalesi ve [EULA](https://www.warframe.com/eula) okunarak tasarlandı. Banlar dosya değiştirme, hile, exploit, otomasyon ve AFK farm için veriliyor.

| Yapar ✅ | Asla yapmaz ❌ |
|---|---|
| `%LOCALAPPDATA%\Warframe\EE.log` dosyasını okur (paylaşımlı okuma) | Oyun belleğini okumak/yazmak |
| Ekran pikselleri (GDI) + Windows OCR | DLL/kod enjeksiyonu |
| Ayrı, tıklamayı geçiren overlay penceresi (ekran görüntülerinden hariç) | Tuş/fare otomasyonu, makro, otomatik kaydırma |
| Oyun penceresini yalnızca başlığından bulur | Warframe işlemine handle açmak (`OpenProcess` yok) |
| Herkese açık API'ler (warframe.market, warframestat.us) | Oyun dosyası/cache değiştirmek, datamine, ağ trafiği dinlemek |

> Not: DE resmi bir "izinli yazılım" listesi yayınlamaz; her harici yazılım "kendi riskinde" kullanılır.
> Bu proje WFInfo/AlecaFrame'in yıllardır kullandığı salt okunur yöntemlerin bile en dar alt kümesini kullanır.

## Gereksinimler

- Windows 10/11, WebView2 (Windows 11'de hazır)
- Oyun dili **İngilizce** (warframe.market isimleri yalnızca İngilizce)
- Ekran modu **Borderless Fullscreen** veya **Windowed** (exclusive fullscreen'de overlay görünmez)
- Windows OCR için İngilizce dil paketi (çoğu sistemde yüklü)
- Oyundaki *Interface > HUD Scale* değeri ayarlara girilmeli (varsayılan %100)

## Geliştirme

```powershell
cargo test                       # birim testleri
cargo run                        # geliştirme sürümü
cargo build --release            # target\release\wf-overlay-tr.exe
```

Canlı testler (varsayılan olarak atlanır):

```powershell
cargo test -- --ignored --nocapture live_top_orders    # warframe.market isteği
cargo test -- --ignored --nocapture live_scan          # açık Warframe penceresini OCR ile okur
```

Klasör yolu çok uzunsa (260+ karakter) MSVC linker `LNK1104` verir; `CARGO_TARGET_DIR` ile kısa bir klasör kullan.

## Yapı

| Dosya | Görev |
|---|---|
| `src/eelog.rs` | EE.log takibi, tetikleyici satırlar |
| `src/ocr.rs` | Ödül alanı geometrisi, ekran yakalama, Windows OCR, isim eşleştirme (Levenshtein) |
| `src/relics.rs` | Relic kataloğu, beklenen değer, envanter ekranı ayrıştırma, `relics.json` deposu |
| `src/data.rs` | Relic ödül kataloğu: WFInfo `filtered_items` + `prices`, warframe.market `/v2/items` (diskte önbellek) |
| `src/market.rs` | warframe.market v2 `orders/item/{slug}/top`, ~3 istek/sn sınırı, 2 dk önbellek |
| `src/overlay.rs` | Şeffaf, tıklamayı geçiren overlay penceresi |
| `ui/` | Ana pencere (`index.html`) ve overlay (`overlay.html`) |

Hata ayıklama: Ayarlar'da "son taramayı kaydet" açılırsa işlenmiş görüntü ve OCR metni önbellek klasörüne
`son-tarama.bmp` / `son-tarama.txt` olarak yazılır (yol ana pencerenin altında görünür).

## Yol haritası

- [x] MVP: otomatik relic ödül fiyatları, canlı warframe.market, ducat, fiyat arama
- [ ] Oyun içinde kalibrasyon (farklı çözünürlük / HUD Scale / tema testleri)
- [ ] Fissure listesi, Cetus/Vallis/Cambion döngüleri, Baro Ki'Teer sayacı (warframestat.us)
- [x] Relic envanteri taraması, beklenen değer, açılan relic'i otomatik düşme
- [ ] Envanter OCR'ının oyun içinde kalibrasyonu (adet/refinement konumları)
- [ ] Set takibi (elle işaretleme), fiyat alarmları
- [ ] Release paketleme (tek ZIP)

## Veri kaynakları

- [warframe.market](https://warframe.market) API v2
- [WFCD / WFInfo](https://github.com/WFCD/WFinfo) `api.warframestat.us/wfinfo/filtered_items` ve `/wfinfo/prices`

Warframe, Digital Extremes Ltd.'nin ticari markasıdır. Bu proje DE ile bağlantılı değildir.
