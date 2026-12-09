# Proje bağlamı
- Amaç: Warframe için AlecaFrame/WFInfo tarzı Türkçe yardımcı overlay. İlk özellik: relic ödül ekranında warframe.market fiyatları.
- Stack: Rust (Tauri 2), WebView2; arayüz düz HTML/CSS/JS (`ui/`).
- Şu anki durum: v0.2.0. Relic ödül overlay oyunda çalıştı (kullanıcı doğruladı). Yeni: relic envanteri (Inventory > Relics ekranını kullanıcı kaydırırken OCR, relics.json, beklenen plat/ducat, droplar + warframe.market canlı fiyat), EE.log equip satırıyla açılan relic'i 1 düşme, EE.cfg FlashDrawScale ile otomatik arayüz ölçeği, overlay ekran yakalamadan hariç.
  Envanter OCR'ı oyunda henüz denenmedi (adet konumu tahmini).

# Kesin kural: SALT OKUNUR
Ban riski olmaması için şunlar ASLA eklenmez: oyun belleği okuma/yazma, DLL/kod enjeksiyonu, Warframe işlemine handle açma (OpenProcess vb.),
oyuna tuş/fare gönderme veya makro, oyun dosyası/cache değiştirme ya da datamine, ağ trafiği dinleme.
İzinli olanlar: EE.log okumak, ekran pikselleri + OCR, ayrı overlay penceresi, herkese açık web API'leri.

# Kural
Her görev bitince "Şu anki durum" satırını 1-2 satır güncelle.
