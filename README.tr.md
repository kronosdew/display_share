<p align="right"><a href="README.md">English</a> · <b>Türkçe</b></p>

# display_share

İki bilgisayar (Windows / macOS) arasında düşük gecikmeli, uçtan uca şifreli, açık kaynak ekran paylaşımı ve uzaktan ortak çalışma aracı.

**Hesap yok. Veri tutulmaz. Ücretsiz.**

- 🔒 **Gizlilik önce gelir:** Uçtan uca şifreleme ve tek kullanımlık kod + emoji doğrulamasıyla eşleşme. Telemetri yok, hiçbir sunucuda veri saklanmaz.
- ⚡ **Düşük gecikme:** Ekran kartıyla yakalama ve kodlama, cihazlar arası doğrudan bağlantı. Hedef: yerel ağda 40 ms'nin, internette 100 ms'nin altı.
- 🖥️ **Çapraz platform:** Windows 10/11 ve macOS 13+ (Apple Silicon ve Intel), her yönde.
- 🤝 **Ortak çalışma:** İzinle uzaktan fare/klavye kontrolü, ekran üzerine çizim, pano, dosya aktarımı, ses.
- 💸 **Ücretsiz:** Ücretsiz altyapıyla çalışır. İstersen kendi sunucunu da kullanabilirsin.

> [!WARNING]
> **Durum: erken prototip (F0).** Şu anki `ds-poc` aracı **henüz şifreli değil**. Yalnızca güvendiğin yerel ağda gecikme testi için kullan. Şifreleme ve eşleşme F1'de geliyor; ayrıntılar [Yol haritası](#yol-haritası) bölümünde.

## İndir

En güncel sürüm **[Releases](https://github.com/kronosdew/display_share/releases/latest)** sayfasında:

| Platform | Dosya |
|---|---|
| Windows 10/11 (x64) | `ds-poc-windows-x64.zip` |
| macOS, Apple Silicon (M1/M2/M3/M4) | `ds-poc-macos-arm64.tar.gz` |
| macOS, Intel | `ds-poc-macos-x64.tar.gz` |

Her dosyanın yanında doğrulama için bir `.sha256` dosyası var.

**İmzasız sürüm:** Uygulama henüz kod imzalı değil, bu yüzden ilk açılışta işletim sistemi uyarı verir.
- **macOS:** *Sistem Ayarları → Gizlilik ve Güvenlik* bölümünde **Yine de Aç**'a tıkla. Ya da terminalde `xattr -d com.apple.quarantine ds-poc` komutunu çalıştır.
- **Windows:** SmartScreen penceresinde **Ek bilgi → Yine de çalıştır**'ı seç.

Güncellemeler: Masaüstü uygulaması (F2'den itibaren) kendini uygulama içinden günceller. Prototipin yeni sürümünü elle indirmen gerekir.

## Prototipi denemek

**İzleyecek** bilgisayarda:

```sh
ds-poc recv                                   # 9000 portunu dinler, pencere açar
```

**Paylaşacak** bilgisayarda (izleyen bilgisayarın yerel IP adresiyle):

```sh
ds-poc monitors                               # ekranları listeler
ds-poc send --to 192.168.1.20:9000            # isteğe bağlı: --monitor 0 --fps 60 --bitrate-kbps 8000
```

Kodlayıcı: Varsayılan olarak ekran kartının donanım H.264 kodlayıcısı kullanılır (macOS: VideoToolbox, Windows: Media Foundation → NVIDIA/Intel/AMD). Açılamazsa openh264 yazılım kodlayıcısına geçilir. Belirli bir kodlayıcıyı zorlamak için `--encoder platform` veya `--encoder openh264` kullan. Kullanılan kodlayıcı başlangıçta ekrana yazılır.

Tek bilgisayarda ölçmek için: `ds-poc loopback --seconds 10`

İzinler:
- **macOS:** Terminal uygulamana *Sistem Ayarları → Gizlilik ve Güvenlik → Ekran Kaydı* izni ver.
- **Windows:** Güvenlik duvarı sorduğunda alıcıya izin ver (özel ağ).

Sayıların anlamı:
- `gecikme`: Gönderende ekran yakalandığı andan, karenin izleyenin penceresine ulaştığı ana kadar geçen süre. Saatler otomatik eşitlenir. Monitörün kendi tazeleme süresi (60 Hz'de 0–16 ms) buna eklenir.
- `kodlama` / `çözme`: Görüntünün kodlanma ve çözülme süresi.
- `kayıp`: Ağda kaybolan kare sayısı. Kare kaybolunca otomatik olarak yeni anahtar kare istenir.

## Kaynaktan derleme

Gerekenler: [Rust](https://rustup.rs) (stable).
- **Windows:** Visual Studio Build Tools, "C++ ile masaüstü geliştirme" bileşeniyle.
- **macOS:** `xcode-select --install`.

```sh
cargo build --release -p ds-poc     # -> target/release/ds-poc(.exe)
cargo test --workspace
```

## Yol haritası

| Aşama | Kapsam | Durum |
|---|---|---|
| F0 | Yakalama → H.264 → UDP → gösterim, gecikme ölçümü | 🚧 Devam ediyor |
| F1 | Uçtan uca şifreleme (Noise + SFrame), kod/QR ile eşleşme, internet üzerinden bağlantı | ⏳ |
| F2 | Masaüstü uygulaması (Tauri), uygulama içi güncelleme, uzaktan kontrol, çizim, pano, ses | ⏳ |
| F3 | Uyarlanabilir kalite, donanım kodlayıcılar, dosya aktarımı, sağlamlaştırma | ⏳ |
| F4 | v1.0 sürümü | ⏳ |

Ayrıntılı teknik plan: [`docs/TEKNIK_PLAN.md`](docs/TEKNIK_PLAN.md)

## Güvenlik

Güvenlik açıklarını lütfen gizli olarak bildir; ayrıntılar [SECURITY.md](SECURITY.md) dosyasında.

## Katkı

Bkz. [CONTRIBUTING.md](CONTRIBUTING.md).

## Lisans

[GPL-3.0](LICENSE). Değiştirilmiş bir sürümü dağıtan herkes, o sürümün kaynak kodunu da yayınlamak zorundadır. Böylece araç ve tüm kopyaları açık ve denetlenebilir kalır.
