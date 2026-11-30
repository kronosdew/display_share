# Contributing / Katkı

## English

Thanks for your interest! Issues and pull requests in English or Turkish are welcome.

1. **Open an issue first** for anything bigger than a small fix, so we can agree on the approach.
2. Keep changes **small and focused**. One topic per pull request.
3. Before you push, run:
   ```sh
   cargo fmt --all
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
4. **Privacy rules are not negotiable:** no telemetry, no analytics, no accounts, and nothing stored on servers. Pull requests that add any of these will not be merged.
5. Never write your own cryptographic primitives. Use the vetted libraries listed in the technical plan.

By contributing, you agree that your contribution is licensed under [GPL-3.0](LICENSE).

## Türkçe

İlgin için teşekkürler! Türkçe veya İngilizce issue ve pull request'ler memnuniyetle karşılanır.

1. Küçük düzeltmeler dışındaki her şey için **önce bir issue aç**, böylece yaklaşım üzerinde anlaşalım.
2. Değişiklikleri **küçük ve odaklı** tut. Her pull request tek bir konuyu ele alsın.
3. Göndermeden önce şunları çalıştır:
   ```sh
   cargo fmt --all
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
4. **Gizlilik kuralları tartışmaya açık değil:** telemetri, analitik, hesap veya sunucuda veri saklama yok. Bunlardan birini ekleyen pull request'ler birleştirilmez.
5. Kendi kriptografi primitiflerini asla yazma. Teknik planda listelenen, denetlenmiş kütüphaneleri kullan.

Katkıda bulunarak, katkının [GPL-3.0](LICENSE) lisansıyla yayınlanmasını kabul etmiş olursun.
