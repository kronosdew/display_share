# display_share — Teknik Altyapı Planı (Taslak v0.2)

> Durum: Teknoloji yığını ve lisans (GPL-3.0) onaylandı. Linux kapsam dışı. **F0 devam ediyor.**

## 1. Hedef

İki bilgisayar arasında **algılanamayacak kadar düşük gecikmeli** ekran paylaşımı ve ortak çalışma (uzaktan fare/klavye, işaretleme, pano, dosya, ses). Uygulama, isteyen herkesin GitHub'dan ücretsiz indirip kendi kullanabileceği açık kaynak bir ürün olarak yayınlanır.

| Gereksinim | Hedef |
|---|---|
| Platform | Windows 10 (1903+) / 11 ve macOS 13+ (Intel + Apple Silicon). İki yön de çalışır: Win↔Mac, Win↔Win, Mac↔Mac |
| Gecikme (ekrandan ekrana) | LAN: **< 40 ms**, WAN (aynı ülke): **< 100 ms** |
| Görüntü | 1080p60 varsayılan, 4K/60'a kadar, metin keskinliği için 4:4:4 seçeneği |
| Güvenlik | Uçtan uca şifreleme (E2EE); sunucu hiçbir zaman içerik veya anahtar görmez |
| Katılımcı | v1: **2 kişi**; mimari ileride çok katılımcıya genişletilebilir (bkz. §7) |
| Maliyet | Sunucu bütçesi **0 ₺** ile başlanır (bkz. §6) |
| Model | Açık kaynak (GPL-3.0), istenirse kendi sunucusunu kurmak mümkün |

### Temel ilkeler (her karar bunlara göre verilir)

1. **Hesap yok.** E-posta, telefon, kullanıcı adı, kayıt yok. Kimlik = cihazda üretilen anahtar çifti.
2. **Veri tutulmaz.** Sunucularda kalıcı hiçbir şey saklanmaz: kullanıcı listesi, oturum geçmişi, log, analitik yok.
3. **Gizlilik varsayılan.** Telemetri yok, kayıt yok, bulut yok. Pano/dosya/kontrol gibi özellikler varsayılan kapalı, her oturumda açıkça izin verilir.
4. **Maliyet yok.** Kullanıcı için tamamen ücretsiz, geliştirici için ücretsiz altyapı.
5. **Basit.** Aç → kodu paylaş → karşı taraf onaylasın → bağlan.

### Eşleşme akışı

```
Paylaşan: "Bağlantı kodu oluştur" → ekranda tek kullanımlık kod + QR (örn. 7-KAPLAN-MAVI-42, 5 dk geçerli)
İzleyen:  kodu girer / QR'ı okutur
İkisi:    ekranda aynı 4 emoji (SAS) görünür → ikisi de "Eşleşiyor" der
Paylaşan: izinleri seçer (izle / kontrol / pano / dosya) → bağlantı başlar
```
- Kod tek kullanımlık ve kısa ömürlü; kod ele geçirilse bile emoji doğrulaması araya girmeyi engeller (PAKE: SPAKE2 ile kod hiçbir zaman sunucuya açık gitmez).
- İsteğe bağlı **"Bu cihazı hatırla"**: güvenilen cihazın açık anahtarı **sadece kendi bilgisayarında** saklanır; bir dahaki sefere kod gerekmez. Liste tek tuşla silinir.

### Sunucuların ne gördüğü (dürüst tablo)

| Kim | Görür | Görmez |
|---|---|---|
| Sinyalleşme (Cloudflare Worker) | Bağlanmaya çalışan iki IP adresi, zaman. Sadece bellekte, bağlantı kurulunca silinir; loglama kapalı | Ekran, ses, girdi, anahtar, eşleşme kodu |
| TURN (yalnızca gerekirse) | IP adresleri, aktarılan şifreli paket miktarı | İçerik |
| Karşı taraf | Senin IP adresin (doğrudan P2P'nin doğası) | İzin vermediğin hiçbir şey |
| Biz (geliştirici) | **Hiçbir şey** | — |

Ek gizlilik seçenekleri:
- **Sadece yerel ağ modu**: hiçbir sunucuya bağlanmaz.
- **IP gizleme modu**: trafiği her zaman TURN üzerinden geçirir, karşı taraf IP'ni görmez (gecikme biraz artar).
- **Kendi sunucunu kullan**: sinyalleşme/TURN adresleri ayarlardan değiştirilebilir.

## 2. Genel Mimari

```
┌──────────────── Cihaz A (paylaşan) ────────────────┐        ┌──────────────── Cihaz B (izleyen/kontrol eden) ───────┐
│ Ekran yakalama → GPU kodlayıcı → Çerçeve şifreleme │        │ Çerçeve şifre çözme → GPU kod çözücü → wgpu render     │
│ (WGC / SCK)      (HW H.264/HEVC/AV1) (SFrame AES-GCM) ──P2P──▶ (SFrame)              (D3D11VA / VT)    (sıfır kopya)   │
│ Girdi enjeksiyonu ◀── Kontrol kanalı (şifreli) ◀──────────────── Girdi yakalama (fare/klavye)                        │
└────────────────────────────────────────────────────┘  UDP   └───────────────────────────────────────────────────────┘
              │  yalnızca şifreli imzalı zarflar                         │
              └──────────▶ Sinyalleşme (Cloudflare Worker, ücretsiz) ◀───┘
                           STUN (ücretsiz, herkese açık) / TURN (coturn, Oracle Always Free) — P2P olmazsa
                           yalnızca şifreli paketleri aktarır, içeriği göremez
```

Bağlantı önceliği: **aynı ağda mDNS ile sunucusuz keşif → UDP hole punching (P2P) → TURN/UDP → TURN/TCP-TLS 443** (kurumsal ağlar için).

## 3. Teknoloji Seçimleri

| Katman | Seçim | Gerekçe |
|---|---|---|
| Çekirdek dil | **Rust** | Bellek güvenliği (güvenlik ürünü için kritik), C'ye yakın performans, tek kod tabanı ile Win+Mac |
| Masaüstü arayüz | **Tauri 2** (Rust + web UI) | Electron'dan çok daha hafif; arayüz için ui-ux-pro-max skill'i kullanılacak |
| Video görüntüleme | Ayrı native pencere, **wgpu** (D3D12 / Metal) | WebView üzerinden video çizmek ek gecikme getirir; kod çözücü çıktısı doğrudan GPU dokusu olarak çizilir |
| Ekran yakalama | Windows: **Windows.Graphics.Capture** (yedek: DXGI Desktop Duplication) · macOS: **ScreenCaptureKit** | İkisi de GPU dokusu verir, CPU kopyası yok; değişen bölge (dirty rect) bilgisi sağlar |
| Kodlama | Donanım: NVENC / Intel QSV / AMD AMF (Media Foundation üzerinden) · macOS **VideoToolbox**. Yazılım yedeği: openh264 / x264 (zerolatency) | GPU kodlama 1080p kare başına ~2–5 ms |
| Kodek | H.264 (her yerde), HEVC (daha iyi kalite/bit), AV1 (destekleyen GPU'larda) | Pazarlık ile en iyi ortak kodek seçilir. Patent lisansı için işletim sisteminin/GPU'nun kodlayıcısı ve Cisco'nun openh264 ikili dosyası kullanılır |
| Taşıma | **WebRTC** (Rust: `str0m` veya `webrtc-rs`; değerlendirme PoC'de) — RTP/SRTP, ICE, NACK, FEC, Transport-CC/GCC tıkanıklık kontrolü | NAT geçişi, tıkanıklık kontrolü ve kayıp kurtarma kanıtlanmış; sıfırdan yazmak aylarca iş |
| Alternatif taşıma | QUIC (`quinn`) + özel video protokolü | PoC'de WebRTC gecikmesi hedefi tutmazsa B planı |
| Ses | Opus, 10 ms çerçeve | Sesli konuşma ve sistem sesi |
| Sinyalleşme | **Cloudflare Workers + Durable Objects** (WebSocket Hibernation), ücretsiz plan | Sunucu yönetimi yok, maliyet 0; sadece şifreli zarfları iletir. Arayüz soyut tutulur, istenirse Rust `axum` ile kendi sunucunda çalışır |
| STUN | Herkese açık ücretsiz STUN (Cloudflare, Google) | Sadece genel IP'yi öğrenmeye yarar, içerik görmez |
| TURN | **coturn**, Oracle Cloud Always Free VM, kısa ömürlü HMAC kimlik bilgileri | Bağlantıların ~%10–20'sinde gerekir; ücretsiz kotalar yeterli |

## 4. Düşük Gecikme Stratejisi

Gecikme bütçesi (1080p60, LAN):

| Aşama | Bütçe |
|---|---|
| Yakalama (kare bekleme dahil) | 0–8 ms |
| GPU renk dönüşümü + kodlama | 3–5 ms |
| Şifreleme + paketleme | < 0.5 ms |
| Ağ (LAN) | 1–2 ms |
| Jitter tamponu | 0–5 ms (uyarlanabilir, minimum) |
| Kod çözme | 2–4 ms |
| Render + ekran tazeleme | 8–16 ms |
| **Toplam** | **~ 20–40 ms** |

Teknikler:
- **Sıfır kopya boru hattı**: yakalama → kodlayıcı → çözücü → render boyunca veri GPU'da kalır.
- **Kodlayıcı ayarları**: B-frame yok, tek kare gecikme (low-latency / ultra-low-latency preset), küçük VBV tamponu, **intra refresh** (periyodik büyük I-kare yerine kademeli yenileme → ani patlama yok).
- **Kayıp yönetimi**: NACK ile yeniden gönderim (kısa RTT'de), FEC (yüksek RTT'de), kayıpta LTR (long-term reference) ile tam I-kare istemeden kurtarma.
- **Uyarlanabilir bit hızı/çözünürlük/FPS**: ağ bant genişliği tahminine göre anlık ayar; metin ağırlıklı ekranlarda FPS düşük, kalite yüksek; video/oyunda tersi.
- **İmleç ayrı kanalda**: fare imleci video içinde değil, ayrı mesaj olarak gönderilir ve yerelde çizilir → imleç her zaman anında hissedilir.
- **Statik ekranda kare gönderme yok** (dirty rect = 0 ise sadece keep-alive).
- Gecikme her zaman ölçülür: uçtan uca damga ile panelde gerçek zamanlı ms göstergesi.

## 5. Güvenlik ve Şifreleme Mimarisi

### 5.1 Tehdit modeli (özet)
Sunucular (sinyalleşme, TURN) ve ağ **güvenilmez** kabul edilir. Saldırgan: ağı dinleyen/değiştiren (MITM), ele geçirilmiş sunucu, sahte cihaz, yetkisiz uzaktan kontrol denemesi, kötü niyetli güncelleme.

### 5.2 Kimlik ve eşleşme
- Her cihaz ilk kurulumda bir **Ed25519 kimlik anahtarı** + **X25519 anahtarı** üretir. Özel anahtar işletim sistemi kasasında saklanır: macOS **Keychain** (mümkünse Secure Enclave), Windows **DPAPI / Credential Manager** (mümkünse TPM).
- İlk eşleşme: **QR kod veya 6 haneli kod + SAS (Short Authentication String) doğrulaması** (Signal "güvenlik numarası" mantığı). Kullanıcılar iki ekranda aynı emoji/sayı dizisini görüp onaylar → MITM imkânsız hale gelir.
- Eşleşen cihazların açık anahtarları yerel güven listesinde tutulur (TOFU + doğrulama). Anahtar değişirse büyük uyarı ve bağlantı engeli.

### 5.3 Katmanlı şifreleme
1. **Oturum anahtar anlaşması**: **Noise Protocol (XX / IK deseni)**, cihaz kimlik anahtarları ile karşılıklı kimlik doğrulama, her oturumda yeni geçici anahtarlar → **ileri gizlilik (forward secrecy)**.
2. **Taşıma katmanı**: WebRTC **DTLS 1.3 / SRTP**. DTLS parmak izleri Noise kanalı üzerinden imzalanıp doğrulanır → sinyalleşme sunucusu SDP'yi değiştirse bile bağlantı reddedilir.
3. **Uçtan uca çerçeve şifreleme**: **SFrame (RFC 9605)**, AES-256-GCM (Apple Silicon/AES-NI donanım hızlandırmalı), anahtarlar Noise oturumundan HKDF ile türetilir. TURN veya herhangi bir ara katman yalnızca şifreli veri görür.
4. **Anahtar yenileme**: belirli süre/veri miktarında (örn. 10 dk veya 2^32 paket) otomatik rekey.
5. **Post-kuantum (opsiyonel, faz 3)**: hibrit X25519 + ML-KEM-768 anahtar anlaşması ("şimdi topla, sonra çöz" saldırılarına karşı).

Kullanılacak kütüphaneler: `snow` (Noise), `spake2` (kodla eşleşme), `ring` / `aws-lc-rs`, `ed25519-dalek`, `x25519-dalek`, `zeroize` (bellekteki anahtarların silinmesi). Kendi kriptografi primitiflerimizi **yazmıyoruz**.

### 5.4 Yetkilendirme ve kullanıcı güvenliği
- Her bağlantı için paylaşan tarafta **açık onay** (otomatik kabul yalnızca açıkça izin verilen eşleşmiş cihazlar için).
- İzin seviyeleri ayrı ayrı: *sadece izleme* / *işaretleme* / *fare-klavye kontrolü* / *pano* / *dosya transferi*.
- Paylaşan tarafta her zaman görünür **"ekranınız paylaşılıyor" çerçevesi** ve tek tuşla **acil durdurma** kısayolu.
- Paylaşılacak alan seçimi: tüm ekran / tek monitör / tek pencere; hassas pencereleri (parola yöneticisi vb.) hariç tutma listesi.
- Hız sınırlama ve eşleşme kodunda deneme sınırı.
- Oturum geçmişi tutulmaz. İsteğe bağlı yerel denetim kaydı varsayılan **kapalı**; açılırsa sadece cihazda kalır.
- Varsayılan olarak **telemetri yok**.

### 5.5 Sunucu tarafı
- Sinyalleşme sunucusu yalnızca cihaz ID (açık anahtar hash'i) ile yönlendirme yapar; mesajlar uçtan uca şifreli ve imzalı. Kalıcı veri tutmaz, IP loglarını minimumda tutar.
- TURN kimlik bilgileri kısa ömürlü (örn. 10 dk) HMAC ile üretilir.
- TLS 1.3, HSTS; Docker imajları minimal (distroless) ve imzalı.

### 5.6 Yazılım tedarik zinciri ve dağıtım
- Kod imzalama: Windows **Authenticode** (EV sertifika önerilir), macOS **Developer ID + notarization**, Hardened Runtime.
- Güncellemeler imzalı (Tauri updater Ed25519 imzası; ileride TUF), sürüm düşürme saldırısına karşı koruma.
- CI'da: `cargo audit`, `cargo deny` (lisans + güvenlik açığı), `clippy`, SBOM üretimi, ağ/protokol ayrıştırıcıları için **fuzzing** (`cargo-fuzz`), tekrarlanabilir build hedefi.
- `unsafe` Rust yalnızca işletim sistemi API sarmalayıcılarında, ayrı modülde ve incelemeli.
- Yayın öncesi bağımsız güvenlik denetimi (faz 4).

## 6. Sunucusuz / Ücretsiz Altyapı

**Tamamen sunucusuz mümkün mü?** Kısmen. İki cihazın internette birbirini bulması için bir "buluşma noktası" (sinyalleşme) ve bazı ağlarda bir aktarıcı (TURN) şart. Ama bunları **ücretsiz** ve **güvenilmez kabul ederek** (her şey uçtan uca şifreli ve imzalı) çözebiliriz:

| İhtiyaç | Çözüm | Maliyet |
|---|---|---|
| Aynı ağdaki cihazlar | mDNS ile keşif + doğrudan bağlantı. **Hiç sunucu yok** | 0 |
| İnternette buluşma (sinyalleşme) | Cloudflare Workers + Durable Objects ücretsiz planı. Oturum başına birkaç düzine mesaj, günlük ücretsiz istek kotasının çok altında | 0 |
| Genel IP öğrenme (STUN) | Herkese açık STUN sunucuları | 0 |
| P2P kurulamayan ağlar (TURN) | Oracle Cloud **Always Free** ARM VM üzerinde coturn. Aylık ücretsiz çıkış trafiği kotası saatlerce 1080p oturuma yeter (1 saat ≈ 2–4,5 GB) | 0 |
| Yedek (TURN dolarsa/kapanırsa) | Ucuz VPS (Hetzner vb., ~4–5 €/ay, yüksek trafik dahil) | Gerekirse |
| Acil yedek (sinyalleşme çökerse) | **Manuel eşleşme**: şifreli bağlantı teklifi QR / kopyala-yapıştır kod olarak paylaşılır | 0 |

Notlar:
- Uygulama, sinyalleşme ve TURN adreslerini **yapılandırılabilir** tutar; ücretsiz sağlayıcı değişirse kod değişmez.
- Ücretsiz katmanların koşulları değişebilir. Oracle hesabı için kart doğrulaması gerekir, boşta kalan VM'ler geri alınabilir. Bu riskler §11'de.
- Güvenlik bu sağlayıcılara güvenmeye dayanmaz: hepsi yalnızca şifreli veri ve en fazla IP/zaman bilgisi görür.

## 7. Çok Katılımcılı Oturumlar

Kişi sayısı şu noktaları değiştirir:

| Konu | 2 kişi | 3–5 kişi (mesh, sunucusuz) | 6+ kişi |
|---|---|---|---|
| Ağ yapısı | Doğrudan P2P | Paylaşan, her izleyiciye ayrı gönderir | **SFU sunucusu** zorunlu (paylaşan bir kez gönderir, sunucu çoğaltır) |
| Paylaşanın yükleme hızı | 1× (~4–10 Mbps) | N× — 4 izleyici ≈ 16–40 Mbps | 1× |
| Maliyet | 0 | 0 | SFU sunucusu gerekir (aylık ücret) |
| Anahtar yönetimi | Noise ile tek oturum anahtarı | Her çift arasında Noise + paylaşan tarafın **gönderici anahtarı** (sender key) her izleyiciye ayrı iletilir; biri ayrılınca anahtar yenilenir | **MLS (RFC 9420)** grup anahtar protokolü |
| Kontrol | Tek kontrol eden | **Kontrol sırası (floor control)**: aynı anda tek kişi kontrol eder, paylaşan her zaman geri alabilir | Aynı |
| E2EE | ✓ | ✓ | ✓ (SFU şifreli kareleri görür ama çözemez, SFrame sayesinde) |

**Karar:** Asıl ihtiyaç 2 kişi olduğu için:
- v1: **2 kişi**, doğrudan P2P. En basit, en hızlı ve en güvenli yol.
- Mimari çok katılımcıyı engellemeyecek şekilde kurulur: protokolde katılımcı ID'leri, SFrame anahtar ID'leri ve kontrol sırası mesajı baştan tanımlanır, ama 2 kişi için uygulanır.
- Talep olursa v1 sonrasında: önce 5 kişilik mesh (gönderici anahtarları, simulcast), sonra gerekirse SFU.

## 8. Ortak Çalışma Özellikleri

| Özellik | Windows | macOS | Not |
|---|---|---|---|
| Uzaktan fare/klavye | `SendInput` | `CGEvent` (Erişilebilirlik izni) | Klavye düzeni farkları (TR-Q/F, Cmd↔Ctrl eşleme) ele alınacak |
| UAC / güvenli masaüstü | UIAccess veya hizmet modu (faz 3) | — | Normal kullanıcı modunda UAC ekranı kontrol edilemez |
| İşaretleme (çizim, lazer imleç) | Şeffaf üst katman penceresi | Aynı | Her iki taraf da çizebilir |
| Pano senkronu | Metin + görsel | Aynı | Varsayılan kapalı, isteğe bağlı |
| Dosya transferi | Şifreli veri kanalı | Aynı | Sürükle-bırak |
| Ses (konuşma + sistem sesi) | WASAPI loopback | ScreenCaptureKit ses | Opus |
| Çoklu monitör | ✓ | ✓ | Monitör değiştirme |
| Kontrol sırası | ✓ | ✓ | Kontrol isteme / verme / geri alma |
| İzinler | — | Ekran Kaydı + Erişilebilirlik TCC izinleri | İlk açılışta rehberli izin ekranı |

## 9. Depo Yapısı (önerilen)

```
display_share/
├── crates/
│   ├── ds-core/          # oturum durumu, protokol mesajları (protobuf/postcard)
│   ├── ds-capture/       # WGC / DXGI / ScreenCaptureKit
│   ├── ds-codec/         # MF / NVENC / QSV / AMF / VideoToolbox / yazılım yedeği
│   ├── ds-transport/     # WebRTC (ICE, RTP, veri kanalları), bant genişliği kontrolü
│   ├── ds-crypto/        # kimlik, Noise, SFrame, anahtar deposu
│   ├── ds-input/         # girdi yakalama/enjeksiyon, klavye eşleme
│   ├── ds-render/        # wgpu görüntüleyici
│   └── ds-signaling/     # sinyalleşme protokolü + isteğe bağlı kendi sunucu (axum)
├── app/                  # Tauri 2 masaüstü uygulaması (UI)
├── signaling-worker/     # Cloudflare Worker (ücretsiz sinyalleşme)
├── deploy/               # coturn kurulumu (Oracle Always Free), isteğe bağlı Docker Compose
├── docs/                 # mimari, tehdit modeli, protokol belgeleri
└── .github/workflows/    # Windows + macOS (x64/arm64) CI, imzalama
```

## 10. Yol Haritası

| Faz | Kapsam | Çıkış kriteri |
|---|---|---|
| **F0 – PoC (2–3 hafta)** | Win + Mac ekran yakalama → HW kodlama (VideoToolbox / Media Foundation, yedek openh264) → LAN UDP → çözme → wgpu render. `str0m` vs `webrtc-rs` vs QUIC karşılaştırması | LAN'da ölçülmüş < 40 ms ekrandan ekrana gecikme |
| **F1 – Güvenli bağlantı (3–4 hafta)** | Cihaz kimliği, QR/SAS eşleşme, Noise, SFrame, mDNS, Cloudflare Worker sinyalleşme, ücretsiz STUN + Oracle TURN, NAT geçişi, manuel eşleşme yedeği | İnternet üzerinden E2EE bağlantı; sunucu loglarında içerik/anahtar yok (testle doğrulanır) |
| **F2 – Ortak çalışma (3–4 hafta)** | Tauri masaüstü uygulaması + **uygulama içi güncelleme** (§10.1), uzaktan kontrol + izin sistemi, imleç kanalı, işaretleme, pano, ses, çoklu monitör, Tauri arayüzü | Win↔Mac tam kontrol senaryosu uçtan uca çalışır |
| **F3 – Sağlamlaştırma (3 hafta)** | Uyarlanabilir kalite, LTR/FEC, dosya transferi, UAC/hizmet modu, PQ hibrit anahtar, fuzzing, performans profilleme | Kötü ağ (%5 kayıp, 150 ms RTT) testlerinde kullanılabilir deneyim |
| **F4 – Yayın (2 hafta)** | GitHub Releases'ta indirilebilir kurulum paketleri (MSI / DMG), imzalı otomatik güncelleme (Tauri updater, ücretsiz), kurulum/izin rehberi, dokümantasyon. Kod imzalama ve dış güvenlik denetimi kullanıcı sayısına göre | Herkesin indirebildiği v1.0 sürümü |
| **F5 – Çok katılımcı (isteğe bağlı, v1 sonrası)** | 5 kişilik mesh, gönderici anahtarları, kontrol sırası, simulcast; gerekirse SFU | Talebe göre |

### 10.1 Dağıtım ve güncelleme

- **İndirme:** `v*` etiketi push edilince `release.yml` Windows (x64) ve macOS (arm64, x64) paketlerini derleyip GitHub Releases'a yükler; her dosyanın SHA-256 özeti yanında. F0–F1: `ds-poc` arşivleri. F2'den itibaren: `tauri-action` ile MSI/NSIS (Windows) ve DMG (macOS).
- **Uygulama içi güncelleme (F2):** Tauri updater. Uygulama açılışta (ve günde bir) `https://github.com/kronosdew/display_share/releases/latest/download/latest.json` dosyasını kontrol eder; yeni sürüm varsa kullanıcıya sorar, indirir, **Ed25519 imzasını doğrular**, kurar ve yeniden başlatır. İmzası tutmayan güncelleme reddedilir; GitHub hesabı ele geçirilse bile sahte güncelleme kurulamaz.
- **Gizlilik:** Güncelleme kontrolü yalnızca GitHub'a sürüm sorgusudur, kimlik veya kullanım verisi gönderilmez; ayarlardan kapatılabilir.
- **Güncelleme imza anahtarı:** Proje sahibinin bilgisayarında üretilir (`cargo tauri signer generate`), GitHub Secrets'a (`TAURI_SIGNING_PRIVATE_KEY`) eklenir ve güvenli bir yerde yedeklenir. Kaybedilirse mevcut kullanıcılar otomatik güncelleme alamaz.

## 11. Riskler

- **Windows'ta UAC/güvenli masaüstü** kontrolü: hizmet modu gerektirir, güvenlik açısından ek inceleme ister.
- **macOS TCC izinleri** kullanıcı deneyimini zorlaştırır; iyi bir ilk kurulum rehberi şart.
- **Rust WebRTC kütüphanelerinin olgunluğu**: libwebrtc kadar olgun değil; PoC'de ölçülecek, gerekirse libwebrtc (C++) FFI veya QUIC tabanlı B planı.
- **Simetrik NAT / kurumsal güvenlik duvarları**: TURN maliyeti oluşabilir.
- **Kod imzalama**: Başlangıçta imzasız dağıtılır (GitHub Releases). macOS'ta ad-hoc imza kullanılır; kullanıcı ilk açılışta *Sistem Ayarları → Gizlilik ve Güvenlik → Yine de Aç* adımını yapar ve her güncellemede Ekran Kaydı/Erişilebilirlik izinlerini yeniden vermesi gerekebilir. Kullanıcı sayısı artarsa Apple Developer (~99 $/yıl) alınır. Windows için SignPath Foundation ücretsiz açık kaynak imzalamaya başvurulur.
- **Ücretsiz katman riskleri**: Cloudflare/Oracle koşulları değişebilir. Adresler yapılandırılabilir olduğu ve manuel eşleşme yedeği bulunduğu için etki sınırlı.
- **Mesh'te yükleme hızı**: paylaşanın yükleme hızı düşükse izleyici sayısı otomatik sınırlanır.

## 12. Kararlar

| Konu | Durum |
|---|---|
| Teknoloji yığını | ✅ Rust + Tauri 2 + WebRTC |
| Sunucu | ✅ Sunucusuz/ücretsiz: mDNS + Cloudflare Worker + herkese açık STUN + Oracle Always Free TURN |
| Katılımcı | ✅ v1: 2 kişi; çok katılımcı v1 sonrası (F5) |
| Dağıtım | ✅ Açık kaynak, GitHub Releases üzerinden ücretsiz indirme; başlangıçta imzasız |
| Linux | ✅ Kapsam dışı |
| Lisans | ✅ GPL-3.0 |
| F0 (PoC) başlangıcı | ✅ Başladı |
