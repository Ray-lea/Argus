<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Argus logosu">

# Argus

**Hızlı, modern ve bilgi dolu bir Windows görev yöneticisi**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="README.zh-TW.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-inactive-dark.svg"><img src="../docs/images/languages/zh-TW-inactive-light.svg" alt="繁體中文" height="32"></picture></a>
  <a href="README.en.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/en-inactive-dark.svg"><img src="../docs/images/languages/en-inactive-light.svg" alt="English" height="32"></picture></a>
  <a href="README.es.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/es-inactive-dark.svg"><img src="../docs/images/languages/es-inactive-light.svg" alt="Español" height="32"></picture></a>
  <a href="README.de.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/de-inactive-dark.svg"><img src="../docs/images/languages/de-inactive-light.svg" alt="Deutsch" height="32"></picture></a>
  <a href="README.ja.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ja-inactive-dark.svg"><img src="../docs/images/languages/ja-inactive-light.svg" alt="日本語" height="32"></picture></a>
  <a href="README.ko.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ko-inactive-dark.svg"><img src="../docs/images/languages/ko-inactive-light.svg" alt="한국어" height="32"></picture></a>
  <br>
  <a href="README.fr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/fr-inactive-dark.svg"><img src="../docs/images/languages/fr-inactive-light.svg" alt="Français" height="32"></picture></a>
  <a href="README.ru.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ru-inactive-dark.svg"><img src="../docs/images/languages/ru-inactive-light.svg" alt="Русский" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-active-dark.svg"><img src="../docs/images/languages/tr-active-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="README.pt-BR.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-inactive-dark.svg"><img src="../docs/images/languages/pt-BR-inactive-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/tr/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/tr-dark.svg"><img src="../docs/images/website/tr-light.svg" alt="Web sitesi ve canlı demo"></picture></a>

[Resmî web sitesinde](https://argustask.com/tr/) tam etkileşimli arayüzü ve rehberli turu kurulum gerekmeden doğrudan tarayıcınızda deneyin

[![Son sürüm](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases&sort=semver&label=s%C3%BCr%C3%BCm&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![İndirmeler](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=indirmeler&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-sistem-gereksinimleri)
[![Lisans](https://img.shields.io/badge/license-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[Özellikler](#-özellikler) · [İndir](#download) · [Kaynaktan derle](#-kaynaktan-derle) · [Klavye kısayolları](#-klavye-kısayolları) · [Belgeler](#-belgeler) · [Topluluk](#-topluluk)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="Argus İşlemler sayfası; uygulamalar ada göre sıralanmış. Listenin üzerindeki grafikler son bir dakikanın CPU, bellek, disk, ağ ve GPU etkinliğini gösteriyor.">
</picture>

<br>

Argus, Rust ile Windows yerel API'lerini doğrudan sorgular; GPUI Kit yerel bileşenleriyle oluşturulan bir arayüze ve ekranın yenileme hızında akıcı biçimde akan grafiklere sahiptir. Proje adını Yunan mitolojisindeki yüz gözlü dev Argus Panoptes'ten alır.

## ⭐ Yıldız geçmişi

Argus günlük iş akışınızda işinize yarıyorsa lütfen GitHub'da yıldız vermeyi düşünün. Bu, projeyi desteklemenin en doğrudan yoludur ve daha fazla kişinin keşfetmesine yardımcı olur.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Argus'un zaman içindeki yıldız sayısı">
  </picture>
</a>

## ✨ Özellikler

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-tr-dark.svg"><img src="../docs/images/features/processes-tr-light.svg" width="390" alt="İşlemler sayfası uygulamalar görünümünden işlem ağacına geçiyor; ardından code araması yalnızca Visual Studio Code ve alt işlemlerini bırakıyor"></picture><br><b>İşlemler</b>: uygulamaya, işlem ağacına veya listeye göre göz atın; arayın, sıralayın ve tüm ağacı sonlandırın. Birden fazla işlem seçerek birlikte sonlandırın veya önceliklerini değiştirin.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-tr-dark.svg"><img src="../docs/images/features/performance-tr-light.svg" width="390" alt="Performans sayfası CPU kullanımını, hızını, sıcaklığını ve gücünü, her P çekirdeği ve E çekirdeği için ayrı grafikle gösteriyor"></picture><br><b>Performans</b>: çekirdek başına CPU yükü, hızı, sıcaklığı ve gücü ile birlikte bellek, diskler, ağ ve GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-tr-dark.svg"><img src="../docs/images/features/history-tr-light.svg" width="390" alt="Geçmiş sayfasında zaman aralığı listesinden 3 gün seçiliyor, ardından grafikteki iki dönem sırayla tıklanıyor ve her birindeki en yoğun işlemler aşağıda listeleniyor"></picture><br><b>Geçmiş</b>: bir zaman aralığı seçin ve grafikteki herhangi bir ana tıklayarak o andaki en yoğun işlemleri görün</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-tr-dark.svg"><img src="../docs/images/features/files-tr-light.svg" width="390" alt="Bir elektronik tablo pencereye bırakılıyor; açılan iletişim kutusu Excel ve Dosya Gezgini'ni dosyayı kullanıyor olarak listeliyor ve biri sonlandırılıyor"></picture><br><b>Dosya kilitleri</b>: bir dosyayı veya klasörü pencereye bırakarak onu kullanan işlemleri listeleyin</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-tr-dark.svg"><img src="../docs/images/features/rules-tr-light.svg" width="390" alt="HandBrake'e sağ tıklanıyor, önceliği Düşük olarak ayarlanıyor ve ardından Verimlilik modu açılıyor"></picture><br><b>Sağ tık menüsü</b>: öncelik ayarlayın, Verimlilik modunu açın veya her başlangıçta uygulanan bir kural ekleyin</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-tr-dark.svg"><img src="../docs/images/features/ports-tr-light.svg" width="390" alt="Bağlantılar sayfasında 8080 araması bu bağlantı noktasında dinleyen işlemi ve ona bağlı olan işlemi buluyor ve bağlantı kapatılıyor"></picture><br><b>Bağlantılar ve bağlantı noktaları</b>: bağlantı noktasına göre bağlantıları ve işlemlerini bulun ve kapatın</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-tr-dark.svg"><img src="../docs/images/features/ai-tr-light.svg" width="806" alt="Bir yapay zekâ istemcisi bilgisayarın dün öğleden sonra neden yavaşladığını soruyor ve MCP üzerinden iki Argus aracını çağırdıktan sonra yanıtlıyor; yanında Argus Geçmiş sayfası 15:05–15:20 aralığını işaretliyor ve bu aralıktaki en yoğun işlemleri listeliyor"></picture><br><b>Yapay zekâ erişimi</b>: bu bilgisayardaki yapay zekâ istemcileri MCP aracılığıyla işlemleri, performansı, geçmişi, hizmetleri ve başlangıç öğelerini okuyabilir; salt okunurdur ve varsayılan olarak kapalıdır (<a href="../docs-en/guide/settings/ai-access.md">kılavuz</a>, İngilizce)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Hizmetler ve başlangıç uygulamaları</b><br>Hizmetleri başlatın, durdurun ve silin, başlangıç türlerini değiştirin ve başlangıç uygulamalarını etkinleştirin, devre dışı bırakın veya silin. Başlangıç sayfası sistem dışı zamanlanmış görevleri içerir ve “Konum” sütununa göre filtrelemeyi destekler.</td>
<td width="50%" valign="top"><b>Sistem tepsisi ve izleyiciler</b><br>Tepsi simgesi canlı CPU kullanımını gösterir; masaüstü ve görev çubuğu izleyicileri değerleri ekranda tutar. <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> pencereyi her zaman gösterir veya gizler.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Görev Yöneticisi değiştirme</b><br><a href="../docs-en/architecture/task-manager.md">Windows Görev Yöneticisi'nin yerini alabilir</a> (İngilizce) ve <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> ile açılabilir; yeni görevler çalıştırır ve Windows Gezgini'ni yeniden başlatır. Yeni görev çalıştır, “Şu kimlikle çalıştır” altında beş seçenek sunar.</td>
<td width="50%" valign="top"><b>Görünüm ve diller</b><br>Sistem vurgu rengini ve açık veya koyu temayı izleyen Mica arka planı; 11 arayüz dili</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Uygulama içi güncellemeler</b><br>Kararlı ve Beta kanalları, arka planda indirme ve uygulama içi sürüm notları</td>
<td width="50%" valign="top"><b>İzinler</b><br>Standart kullanıcılar tüm işlemleri görebilir; ayrıcalıklı hizmet ve yönetici olarak başlatma isteğe bağlıdır</td>
</tr>
</table>

<details>
<summary><b>Argus'u bir yapay zekâ istemcisine ekleme</b></summary>

Ayarlar'ın **Yapay zekâ erişimi** bölümünde **Yapay zekâ istemcilerine izin ver** seçeneğini açın, ardından Argus'u şu iki yoldan biriyle ekleyin:

- **Yapay zekâ istemcisinin kurmasına izin verin**: **Yapay zekâ istemcisinin kurmasına izin verin** kartındaki **Talimatı kopyala**'ya tıklayın ve talimatı komut çalıştırabilen veya dosya düzenleyebilen bir kodlama asistanı gibi bir yapay zekâ istemcisine gönderin; istemci Argus'u kendi MCP yapılandırmasına ekler.
- **Elle ekleyin**: **İstemci kurulumu** kartındaki **Yapılandırmayı kopyala**'ya tıklayın ve yapay zekâ istemcisinin MCP yapılandırma dosyasıyla birleştirin. Yapılandırma aşağıdaki örneğe benzer; program yolu kartta gösterilen yoldur.

```json
{
  "mcpServers": {
    "argus": {
      "command": "C:\\Program Files\\Argus\\argus.exe",
      "args": ["--mcp"]
    }
  }
}
```

Yapay zekâ istemcileri yalnızca veri okuyabilir: işlemleri sonlandıramaz veya ayarları değiştiremezler; kendilerine komut satırları, pencere başlıkları, hesap adları, ağ bağlantıları veya adresleri verilmez. Bir yapay zekâ istemcisi sorgu sonuçlarını kullandığı model hizmetine gönderebilir; bu nedenle açmadan önce gizlilik koşullarını gözden geçirin. Ayrıntılar için [Yapay zekâ erişimi](../docs-en/guide/settings/ai-access.md) (İngilizce) sayfasına bakın.

</details>

<sub>README'nin izin verdiği alan ve görsel biçimleri nedeniyle yukarıdaki demolar, örnek işlemler ve verilerle hazırlanmış Argus arayüzünün sadeleştirilmiş yeniden çizimleridir. Yalnızca referans amaçlıdır; esas alınan uygulamanın kendisidir.</sub>

<a id="download"></a>

## 📦 İndir

En son kararlı sürümü ve SHA-256 sağlama toplamlarını [resmî indirme sayfasından](https://argustask.com/tr/download/) edinin. Tüm sürümler [GitHub Releases](https://github.com/Ray-lea/Argus/releases) üzerinde mevcuttur.

| Dosya | Açıklama |
| --- | --- |
| `Argus_<version>_x64-setup.exe` / `Argus_<version>_arm64-setup.exe` | **Yükleyici (önerilen).** Tüm kullanıcılar için `Program Files` içine kurar; kurulum ve güncelleme yönetici izni gerektirir. Uygulama içi güncellemeleri destekler. |
| `Argus_<version>_x64.exe` / `Argus_<version>_arm64.exe` | **Taşınabilir sürüm.** Doğrudan bağımsız bir yürütülebilir dosya olarak çalışır ve yüklü sürümle ayarları ve geçmişi paylaşır; otomatik güncellemeleri desteklemez. |
| `SHA256SUMS.txt` | Yukarıdaki sürüm dosyalarının SHA-256 sağlama toplamları. |

[Kod imzalama politikası](#code-signing-policy) · [Gizlilik politikası](../PRIVACY.md#english) (İngilizce)

## 💻 Sistem gereksinimleri

- **İşletim sistemi**: Windows 10 sürüm 22H2 (derleme 19045) veya üzeri, Windows 11 dahil (x64 ve ARM64)
- **Grafik**: DirectX 11 destekleyen bir grafik cihazı ve sürücüsü

Test edilmiş Windows sürümleri, özellik farkları ve izin gereksinimleri için [uyumluluk](../docs-en/guide/hardware-data.md#system-compatibility) (İngilizce) bölümüne bakın.

## 🔧 Kaynaktan derle

Ön koşullar:

- Rust `stable-x86_64-pc-windows-msvc` veya `stable-aarch64-pc-windows-msvc` araç zinciri (1.100.0 veya üzeri)
- Node.js 26.x (26.13.1 ve üzeri; 24.x LTS 24.22.3 ve üzeri de desteklenir) ve pnpm 12.26.0
- Visual Studio Build Tools ("C++ ile masaüstü geliştirme" iş yükü)

Depo kök dizininde PowerShell üzerinden şu komutları çalıştırın:

```powershell
.\start.bat           # geliştirme modu: Rust ve kaynak değişiklikleri otomatik yeniden derlenir ve başlatılır; başarısız derlemeler çalışan örneği korur
.\start.bat build     # yayın derlemesi: target\release\argus.exe çıktısını üretir
```

Kod denetimleri, yükleyici paketleme ve önbellek temizliği için [geliştirme kılavuzuna](../docs-en/development/README.md) (İngilizce) bakın.

## 🔑 Klavye kısayolları

| Eylem | Tuşlar |
| --- | --- |
| Sayfa değiştir | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Sonraki / önceki sayfa | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| İşlem ara | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Güncellemeleri geçici olarak duraklat | <kbd>Ctrl</kbd> tuşunu basılı tutun; sürdürmek için bırakın (İşlemler ve Performans) |
| Ayrıntıları aç | <kbd>Enter</kbd> |
| Görevi sonlandır | <kbd>Alt</kbd>+<kbd>E</kbd> veya <kbd>Delete</kbd> (<kbd>Shift</kbd>+<kbd>Delete</kbd> onayı atlar) |
| Pencereyi göster veya gizle (genel) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

Tam kısayol listesi **Ayarlar → Klavye kısayolları → Kısayolları görüntüle** altında bulunur; ayrıntılı kullanım bilgileri [kullanıcı kılavuzunda](../docs-en/guide/README.md) (İngilizce) yer alır.

## 📚 Belgeler

Resmî belgeler İngilizce (`docs-en/`) ve Çince (`docs/`) olarak sunulmaktadır; [çevrimiçi belgeler](https://argustask.com/en/docs/) (hem kararlı hem geliştirme sürümleri) de mevcuttur.

| Belge | Genel bakış |
| --- | --- |
| [Başlarken](../docs-en/start/quick-start.md) | Hızlı başlangıç, Argus'a giriş, kurulum ve güncellemeler, Windows Görev Yöneticisi ile karşılaştırma (İngilizce) |
| [Kullanıcı kılavuzu](../docs-en/guide/README.md) | Arayüz ve işlemler, arka plan tepsisi ve kısayollar, ayarlar, donanım veri kaynakları ve sınırlar (İngilizce) |
| [Geliştirme kılavuzu](../docs-en/development/README.md) | Ortam ve komutlar, derlemeler ve önbellekler, performans temelleri ve ölçüm (İngilizce) |
| [Mimari](../docs-en/architecture/README.md) | Sistem katmanları ve veri akışı, teknoloji yığını, modül sorumlulukları (İngilizce) |
| [Tasarım](../docs-en/design/README.md) | Tasarım ilkeleri, grafik animasyonu, pencere görünümü ve malzemeler (İngilizce) |
| [Bilinen sorunlar](../docs-en/known-issues.md) | Mevcut sürümün bilinen sınırlamaları (İngilizce) |
| [Değişiklik günlüğü](../changelog/tr-TR.md) | Her sürümdeki ayrıntılı değişiklikler |

## 💬 Topluluk

[![QQ grubu 453803497](https://img.shields.io/badge/QQ%20grubu-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Telegram kanalı @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Sorun bildirmek, özellik önermek veya diğer kullanıcılarla deneyim paylaşmak için Çince konuşulan QQ grubuna katılabilirsiniz. Telegram kanalı sürüm güncellemelerini ve proje haberlerini paylaşır. Her ikisine de Argus içinden **Hakkında → QQ grubuna katıl** ve **Hakkında → Kanala katıl** yoluyla ulaşabilirsiniz.

## 🤝 Katkıda bulunma

Sorun bildirimleri ve çekme istekleri memnuniyetle karşılanır; lütfen önce [katkı kılavuzunu](../.github/contributing/CONTRIBUTING.en.md) (İngilizce) okuyun. Güvenlik açıklarını [güvenlik politikasında](../.github/SECURITY.md) (Çince) açıklandığı şekilde gizli olarak bildirin.

## 🧭 Yol haritası

Yayımlanan değişiklikler için [değişiklik günlüğüne](../changelog/tr-TR.md) ve planlanan çalışmalar için [yol haritasına](../docs-en/roadmap.md) (İngilizce) bakın. Güncel öncelikler şunları içerir:

- [ ] **Genişletilmiş donanım sensörleri**: resmî PawnIO sürücüsü aracılığıyla tüketici donanımı sensör kapsamını genişletmeye devam etmek (bkz. [donanım kapsamı](../docs-en/guide/hardware-data.md), İngilizce)
- [ ] **Genişletilmiş klavye kısayolları**: sol ve sağ değiştirici tuşları ayırt etmek ve yalnızca değiştirici tuşlardan veya iki normal tuştan oluşan bileşimleri desteklemek

<a id="code-signing-policy"></a>

## 🔐 Kod imzalama politikası

Ücretsiz kod imzalama [SignPath.io](https://about.signpath.io/) tarafından, sertifika ise [SignPath Foundation](https://signpath.org/) tarafından sağlanmaktadır.

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Test imzalama entegre edilmiştir; resmî sürümler şu anda Windows Authenticode imzaları olmadan yayımlanmaktadır. Üretim imzalaması etkinleştirildiğinde, bu deponun kaynak kodundan GitHub Actions tarafından derlenen Argus uygulamasını, Görev Yöneticisi yardımcılarını, kaldırıcıyı ve yükleyiciyi kapsayacaktır. Birlikte gelen üçüncü taraf programlar kendi özgün imzalarını korur.

- **Kod sorumluları ve gözden geçirenler**: [@Ray-lea](https://github.com/Ray-lea), kodun bakımından ve dış katkıların incelenmesinden sorumludur.
- **Onaylayanlar**: [@Ray-lea](https://github.com/Ray-lea), her üretim imzalama isteğini el ile onaylamaktan sorumludur.
- **Gizlilik politikası**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). Varsayılan olarak etkin güncelleme denetimlerini, proxy yedeğini, isteğe bağlı PawnIO indirmelerini, gönüllü geri bildirimi ve üçüncü taraf veri işlemeyi kapsar.

Uygulama içi güncellemeler, yükleyicileri ve sürüm numaralarını doğrulamak için ayrı bir Minisign sürüm anahtarı kullanır; Windows Authenticode ise bir yürütülebilir dosyanın imzalayıcısını tanımlar.

## 🙏 Teşekkürler

Argus aşağıdaki açık kaynak projeleri üzerine kurulmuştur, içten teşekkürlerimizle:

| Proje | Kullanım amacı |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | Yerel masaüstü bileşenleri, pencereler, tablolar ve grafikler |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows yerel API'leri için Rust bağlamaları |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Geliştirme denetimleri ve Windows paketleme |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) ve diğer Rust crate'leri | Serileştirme, ağ iletişimi ve diğer temel işlevler |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | İsteğe bağlı çekirdek sensörlerinin arkasındaki imzalı sürücü ve toplama modülleri |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU tabloları gibi CPU yazmaç düzeni referansları |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | GPU telemetri arayüzleri |

Tüm üçüncü taraf bileşenleri ve lisans bildirimleri [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt) dosyasında listelenmiştir.

Desteği için [LINUX DO](https://linux.do/) topluluğuna teşekkürler.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-tr-dark.svg"><img src="../docs/images/supporters/bronyaicu-tr-light.svg" width="720" alt="Proje desteği ve özel teşekkür: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

## 📄 Lisans

Argus, [GNU Affero Genel Kamu Lisansı](../LICENSE) sürüm 3 veya (isteğinize bağlı olarak) daha sonraki herhangi bir sürümü (`AGPL-3.0-or-later`) altında yayımlanan özgür bir yazılımdır.

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Ray-lea/Argus Etkin Katkıda Bulunanlar - Son 28 gün" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<div align="center">
<br>
<sub>Argus · Windows için görev yöneticisi · © 2026 Argus contributors</sub>
</div>
