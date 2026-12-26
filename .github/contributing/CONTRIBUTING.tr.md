# Katkıda Bulunma

[简体中文](../CONTRIBUTING.md) · [繁體中文](CONTRIBUTING.zh-TW.md) · [English](CONTRIBUTING.en.md) · [Español](CONTRIBUTING.es.md) · [Deutsch](CONTRIBUTING.de.md) · [日本語](CONTRIBUTING.ja.md) · [한국어](CONTRIBUTING.ko.md) · [Français](CONTRIBUTING.fr.md) · [Русский](CONTRIBUTING.ru.md) · **Türkçe** · [Português (Brasil)](CONTRIBUTING.pt-BR.md)

Argus'a gösterdiğiniz ilgi için teşekkür ederiz. Bir sorun bildirimi (issue) veya çekme isteği (pull request) açmadan önce lütfen bu kılavuzu okuyun.

## Sorun Bildirme

- Issue şablonları hata raporları, hatalı okumalar, donanım desteği, özellik istekleri ve çeviri sorunlarını kapsar; kullanım soruları için [Tartışmalar](https://github.com/Ray-lea/Argus/discussions/categories/q-a) bölümünü kullanın. Her issue içinde yalnızca tek bir soruna veya isteğe yer verin.
- Özellik önermeden önce [planlanmayan isteklere](../../docs/not-planned.md) (Çince) bakın.
- Hata raporları ve okuma anomalileri tanılama bilgisi gerektirir: **Hakkında** sayfasını açın, **Tanılama bilgilerini kopyala** düğmesine tıklayın ve sonucu (sürüm, çalışma durumu, donanım ve ekran ayarları) yapıştırın. Argus başlatılamıyorsa, tam Argus sürümünü, Windows sürümünü ve kurulum yöntemini belirtin.
- Hata raporları ve okuma anomalileri mutlaka tanılama günlüklerini içermelidir; günlük içermeyen issue'lar doğrudan kapatılır. Günlükler **Hakkında → Günlük klasörünü aç** yolunda bulunur. Argus başlatılamıyorsa, Dosya Gezgini adres çubuğuna `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics` yazın. Olayı kapsayan günlükleri ekleyin ve saat ile saat dilimini belirtin. Sistem donmaları veya mavi ekranlar (BSOD) için, formu doldurmak amacıyla çökertmeyi yeniden tetiklemek yerine mevcut günlükleri ekleyin.
- Argus bir donanımın henüz desteklenmediğini bildirirse donanım desteği şablonunu kullanın: **Hakkında → Donanım desteği** bölümünde **Görüntüle** düğmesine, ardından **Raporu kopyala** düğmesine tıklayın ve sonucu yapıştırın. Günlük eklemek gerekmez. Raporun içeriği ve sonraki adımlar için [donanım desteği](../../docs/guide/hardware-support.md) (Çince) sayfasına bakın. Destek kodunu kendiniz yazmadan önce [yeni donanım ekleme](../../docs/development/hardware-support.md) (Çince) sayfasını okuyun.
- Güvenlik açıklarını herkese açık şekilde paylaşmayın; bunları [güvenlik politikasına](../SECURITY.md) (Çince) göre gizli olarak bildirin.

## Çeviriyle katkıda bulunma

Argus, yerleşik arayüz dilleri için belirlenen 15 dil sınırına ulaştı. Başka bir dil eklemek için bir `.argusplugin` dosyası oluşturup [Language Plugins](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins) kategorisinde paylaşın. Eklenti yayımlama ve güncelleme adımları [İngilizce ve Çince sabitlenmiş rehberde](https://github.com/Ray-lea/Argus/discussions/913) yer alır.

Mevcut bir çeviriyi iyileştirmek için **Translation issue** şablonuyla bir sorun bildirin veya `locales/` dizinindeki düzeltmeleri bir çekme isteğiyle gönderin.

## Çekme İstekleri (Pull Requests)

- Daha büyük değişiklikler (yeni özellikler, mimari değişiklikler, yeni bağımlılıklar) için önce [planlanmayan isteklere](../../docs/not-planned.md) (Çince) bakın, ardından yönü tartışmak üzere bir issue açın.
- Her çekme isteğini tek bir konuya odaklı tutun.
- Yönetici ayrıcalıkları veya bir çekirdek sürücüsü gerektiren özellikler için gereksinimi ve güvenlik sınırını açıklayan bir issue açarak başlayın.

> [!IMPORTANT]
> Ön yüz arayüzünü (UI) etkileyen çekme istekleri kapsamlı biçimde doğrulanmalı ve özellikle büyük yeniden tasarımlar için ekran görüntüleri ile ekran kayıtlarını içermelidir. Tüm arayüz çalışmaları modern UI standartlarını karşılamalı ve mevcut uygulama içi tasarımla tutarlı kalmalıdır; bkz. [tasarım ilkeleri](../../docs/design/README.md) (Çince). Düşük kaliteli ön yüz tasarım katkıları kabul edilmez ve bu gereksinimleri karşılamayan çekme istekleri doğrudan kapatılır.

### PR Açıklaması

- [PR şablonunu](../pull_request_template.md) bir özet, gerekçe, yaklaşım, ayrıntılar, etki ve doğrulama bilgileriyle doldurun; kaynakları, yeni özellikleri ve iyileştirme özetlerini gerektiğinde ekleyin. Açıklamalar Çince veya İngilizce yazılabilir; basit değişiklikleri kısa ve öz tutun.
- Yeni özellikler için giriş noktasını, kullanım adımlarını, varsayılan durumu, kapsamı ve boş veri, kullanılamayan eylem ya da zaten hedef durumda olma halleri dahil tüm sonuçları açıklayın. Ayarları, geçmiş biçimlerini, IPC'yi veya izinleri değiştirirken uyumluluk ve yükseltme etkisini belirtin. Bir PR diğerlerine bağlıysa, birleştirme sırasını listeleyin ve yalnızca bu PR'ın değişikliklerini gösteren bir karşılaştırma bağlantısı ekleyin.
- UI değişiklikleri; yerleşim, stil, metin, etkileşim ve görünüm düzeltmelerini kapsayan, değişiklik sonrası çalışan uygulamanın ekran görüntülerini içermelidir. Mevcut arayüzde yapılan ayarlamalar için öncesi-sonrası karşılaştırmaları önerilir; etkileşim, animasyon, kaydırma veya daha büyük yeniden tasarım değişiklikleri ayrıca bir ekran kaydı ya da kare dizisi içermelidir. Görselleri PR gövdesine yükleyin veya gömün ve sayfa durumunu, dili, temayı, pencere boyutunu ve ölçeği belirtin; sahte (mock) veri kullanılmışsa not düşün. Yalnızca ilgili pencere veya bölgeyi yakalayın; bkz. [ekran görüntüleri ve kayıt](../../docs/development/gpui/verification.md#截图与录制) (Çince).
- Doğrulama kayıtları; değişikliğe uygun biçimde çalıştırılan commit veya derleme sürümünü, ortamı, veri kaynağını, adımları veya komutları, beklenen ve gerçek sonuçları ve kapsanmayan senaryoları nedenleriyle birlikte içermelidir. `main` dalında önceden var olan hatalar için aynı ortam ve komut altındaki temel commit ile karşılaştırma sonuçlarını ekleyin. Sonraki commit'ler davranışı değiştirdiğinde açıklamayı, ekran görüntülerini ve doğrulama sonuçlarını güncelleyin.

### Geliştirme Ortamı

Ön koşullar, yaygın komutlar ve doğrulama yöntemleri için [geliştirme kılavuzuna](../../docs/development/README.md) (Çince), kod düzeni için [mimari belgesine](../../docs/architecture/README.md) (Çince) bakın.

### Gönderim Öncesi Kontroller

- Değişikliklerinizin kapsamına uygun yerel doğrulamayı çalıştırın: belgeleri [belge biçim kılavuzuna](../../docs/development/docs-style.md) (Çince) göre yazın, `pnpm docs:lint` çalıştırın ve farklar ile gerçekleri kontrol edin; yorumların doğruluğunu gözden geçirin; yerel ayar biçimlendirmesini doğrulayıp `pnpm i18n` çalıştırın; Rust ve betik değişiklikleri için ilgili testleri ve derleme kontrollerini çalıştırın; UI değişiklikleri için gerçek çizim ve etkileşimi doğrulayın.
- Resmî bir sürümden önce veya yerel kontrollerin kapsayamadığı geniş çaplı değişiklikler (ortak arayüzler, veri biçimleri, bağımlılıklar, derleme zinciri) için tam `start.bat check` komutunu çalıştırın: Biome, belge denetimi, yerel ayar denetimleri, kod üretimi denetimleri, betik testleri, rustfmt, Clippy (`-D warnings`) ve Rust testleri. PR'lardaki GitHub Actions ayrıca commitlint, bağımlılık güvenlik açığı taramaları ve üçüncü taraf lisans bildirimlerini içeren tam paketi çalıştırır.
- Sürekli yükü etkileyen değişiklikler (örnekleme, çizim, animasyon, önbellekleme, zamanlama) için [performans temelleri ve ölçüm kılavuzuna](../../docs/development/performance.md) (Çince) göre öncesi/sonrası ölçümleri ve koşulları sağlayın. Statik yerleşim ve metin değişiklikleri için etkilenen ekranları doğrulayın. Takılma ve performans gerilemeleri hata olarak değerlendirilir.
- Davranış değiştiğinde (kısayollar, ayarlar, varsayılanlar, modül sorumlulukları), ilgili belgeleri ve etkilenen web sitesi demolarını güncelleyin. Bağımlılık değişikliklerinden sonra `node scripts/notices.mjs` çalıştırın ve güncellenmiş `THIRD-PARTY-NOTICES.txt` dosyasını commit'leyin.

### Commit Mesajları

Hem commit mesajları hem de çekme isteği başlıkları `<type>(<scope>): <açıklama>` biçiminde [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) standardına uymalıdır. Çekme istekleri otomatik olarak denetlenir; yerelde şu komutu çalıştırın:

```bash
pnpm commitlint origin/main..HEAD
```

Geçerli type, scope ve örnekler için [commit'ler ve sürümler](../../docs/development/release.md#提交信息) (Çince) sayfasına bakın.

### Kod Kuralları

- Arayüz metinlerinde resmî yazılı Çince kullanılır; yeni veya güncellenmiş metinleri desteklenen tüm dillerde senkronize edin ve [çoklu dil kılavuzu ve terimler sözlüğüne](../../docs/development/i18n.md) (Çince) uyun. Kod yorumları İngilizce olmalıdır.
- Toplama katmanı WMI olmadan yalnızca NT yerel API'lerini ve Win32 API'lerini kullanır ve standart kullanıcı ayrıcalıkları altında çalışabilmelidir.
- Metin dosyaları LF satır sonu kullanır; `.bat` dosyaları CRLF kullanır.

## Yapay Zekâ Destekli Katkılar

Yapay zekâ desteğiyle hazırlanan issue'lar ve çekme istekleri bunu gövdede belirtmeli ve kullanılan tam model adını ve sürümünü yazmalıdır. İster metin taslağı oluşturmak ister kod ve belge yazmak için olsun, yalnızca "AI" veya bir araç adı yazmak yerine somut model adını ve sürümünü belirtin.

Bağlam, insan incelemesi veya belirli durumun açık bir tanımı olmadan yalnızca yapay zekâ tarafından üretilen issue'lar doğrudan kapatılır.

## Lisans

Bu depoya gönderilen katkılar, proje ile aynı [GNU Affero Genel Kamu Lisansı v3.0 veya üzeri](../../LICENSE) (`AGPL-3.0-or-later`) altında lisanslanır.
