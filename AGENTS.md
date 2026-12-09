# Proje bağlamı
- Amaç: Warframe için AlecaFrame/WFInfo tarzı Türkçe yardımcı overlay. İlk özellik: relic ödül ekranında warframe.market fiyatları.
- Stack: Rust (Tauri 2), WebView2; arayüz düz HTML/CSS/JS (`ui/`).
- Şu anki durum: v0.1.0 MVP. EE.log tetikleme, Windows OCR ile 1-4 ödül okuma, warframe.market canlı fiyat + WFInfo ortalama + ducat, fiyat arama, ayarlar. Birim testleri ve sentetik OCR testi geçiyor; gerçek relic ekranında henüz doğrulanmadı.

# Kesin kural: SALT OKUNUR
Ban riski olmaması için şunlar ASLA eklenmez: oyun belleği okuma/yazma, DLL/kod enjeksiyonu, Warframe işlemine handle açma (OpenProcess vb.),
oyuna tuş/fare gönderme veya makro, oyun dosyası/cache değiştirme ya da datamine, ağ trafiği dinleme.
İzinli olanlar: EE.log okumak, ekran pikselleri + OCR, ayrı overlay penceresi, herkese açık web API'leri.

# Kural
Her görev bitince "Şu anki durum" satırını 1-2 satır güncelle.
