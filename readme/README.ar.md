<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="شعار Argus">

# Argus

**مدير مهام سريع وحديث وغني بالمعلومات لنظام Windows**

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
  <a href="README.tr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-inactive-dark.svg"><img src="../docs/images/languages/tr-inactive-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="README.pt-BR.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-inactive-dark.svg"><img src="../docs/images/languages/pt-BR-inactive-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-active-dark.svg"><img src="../docs/images/languages/ar-active-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/en/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/ar-dark.svg"><img src="../docs/images/website/ar-light.svg" alt="الموقع الرسمي والتجربة المباشرة"></picture></a>

جرّب الواجهة الكاملة والجولة الإرشادية مباشرة في المتصفح على [الموقع الرسمي](https://argustask.com/en/) دون الحاجة إلى التثبيت

[![أحدث إصدار](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases&sort=semver&label=release&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![التنزيلات](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=downloads&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![المنصة](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-متطلبات-النظام)
[![الترخيص](https://img.shields.io/badge/license-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>

[الميزات](#-الميزات) · [التنزيل](#-التنزيل) · [البناء من المصدر](#-البناء-من-المصدر) · [اختصارات لوحة المفاتيح](#-اختصارات-لوحة-المفاتيح) · [التوثيق](#-التوثيق) · [المجتمع](#-المجتمع)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="صفحة العمليات في Argus مع ترتيب التطبيقات حسب الاسم. تعرض الرسوم البيانية فوق القائمة نشاط المعالج والذاكرة والقرص والشبكة ووحدة معالجة الرسوميات خلال الدقيقة الأخيرة.">
</picture>

<br>

يستعلم Argus عن واجهات Windows البرمجية الأصلية مباشرة بلغة Rust، وتقوم واجهته على مكوّنات GPUI Kit الأصلية مع رسوم بيانية تنساب بسلاسة بمعدل تحديث الشاشة. سُمّي المشروع تيمنًا بأرغوس بانوبتس، العملاق ذي المئة عين في الأساطير الإغريقية.

> تعرض لقطة الشاشة والعروض التوضيحية أدناه واجهة Argus باللغة الإنجليزية. الواجهة نفسها متاحة بالعربية، مع عكس كامل للتخطيط من اليمين إلى اليسار.

## ⭐ سجل النجوم

إذا كان Argus مفيدًا في عملك اليومي، فنرجو منحه نجمة على GitHub. فهي أبسط وسيلة لدعم المشروع، وتساعد مزيدًا من الناس على اكتشافه.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="عدد نجوم Argus عبر الزمن">
  </picture>
</a>

## ✨ الميزات

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-en-dark.svg"><img src="../docs/images/features/processes-en-light.svg" width="390" alt="تنتقل صفحة العمليات من عرض التطبيقات إلى شجرة العمليات، ثم يُبقي البحث عن code برنامج Visual Studio Code وعملياته الفرعية فقط"></picture><br><b>العمليات</b>: تصفّح حسب التطبيق أو شجرة العمليات أو القائمة، مع البحث والترتيب وإنهاء شجرة كاملة. حدّد عدة عمليات لإنهائها أو تغيير أولويتها معًا.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-en-dark.svg"><img src="../docs/images/features/performance-en-light.svg" width="390" alt="تعرض صفحة الأداء استخدام المعالج وسرعته ودرجة حرارته واستهلاكه للطاقة، مع رسم بياني لكل نواة من نوع P ونوع E"></picture><br><b>الأداء</b>: حمل كل نواة من المعالج وسرعتها ودرجة حرارتها واستهلاكها للطاقة، إضافةً إلى الذاكرة والأقراص والشبكة ووحدة معالجة الرسوميات</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-en-dark.svg"><img src="../docs/images/features/history-en-light.svg" width="390" alt="في صفحة السجل يُختار نطاق 3 أيام من قائمة النطاقات الزمنية، ثم يُنقر على فترتين في الرسم البياني بالتتابع، فتُعرض تحتهما أكثر العمليات نشاطًا في كل منهما"></picture><br><b>السجل</b>: اختر نطاقًا زمنيًا وانقر أي لحظة في الرسم البياني لمعرفة أكثر العمليات نشاطًا في ذلك الوقت</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-en-dark.svg"><img src="../docs/images/features/files-en-light.svg" width="390" alt="يُسقَط ملف جدول بيانات على النافذة، فيعرض مربع حوار Excel وWindows Explorer بوصفهما يستخدمانه، ثم تُنهى إحدى العمليتين"></picture><br><b>أقفال الملفات</b>: أسقِط ملفًا أو مجلدًا على النافذة لعرض العمليات التي تستخدمه</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-en-dark.svg"><img src="../docs/images/features/rules-en-light.svg" width="390" alt="يُنقر بزر الفأرة الأيمن على HandBrake فتُضبط أولويته على منخفضة، ثم يُفعَّل وضع الكفاءة"></picture><br><b>قائمة السياق</b>: اضبط الأولوية، أو فعّل وضع الكفاءة، أو أضف قاعدة تُطبَّق عند كل تشغيل</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-en-dark.svg"><img src="../docs/images/features/ports-en-light.svg" width="390" alt="يعثر البحث عن 8080 في صفحة الاتصالات على العملية التي تستمع إلى المنفذ والعملية المتصلة به، ثم يُغلق الاتصال"></picture><br><b>الاتصالات والمنافذ</b>: ابحث عن الاتصالات وعملياتها حسب المنفذ، وأغلقها</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-en-dark.svg"><img src="../docs/images/features/ai-en-light.svg" width="806" alt="يسأل عميل ذكاء اصطناعي عن سبب بطء الحاسوب بعد ظهر أمس، ويجيب بعد استدعاء أداتين من Argus عبر MCP؛ وبجانبه صفحة السجل في Argus تحدد الفترة من 15:05 إلى 15:20 وتعرض أكثر العمليات نشاطًا فيها"></picture><br><b>وصول الذكاء الاصطناعي</b>: يمكن لعملاء الذكاء الاصطناعي على هذا الحاسوب قراءة العمليات والأداء والسجل والخدمات وعناصر بدء التشغيل عبر MCP، للقراءة فقط ومعطّل افتراضيًا (<a href="../docs-en/guide/settings/ai-access.md">الدليل</a>، بالإنجليزية)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>الخدمات وتطبيقات بدء التشغيل</b><br>ابدأ الخدمات وأوقفها واحذفها، وغيّر نوع بدء تشغيلها، وفعّل تطبيقات بدء التشغيل أو عطّلها أو احذفها. يشمل بدء التشغيل المهام المجدولة غير التابعة للنظام، ويدعم التصفية حسب عمود «الموقع».</td>
<td width="50%" valign="top"><b>منطقة الإعلام والمراقبات</b><br>تعرض أيقونة منطقة الإعلام استخدام المعالج لحظيًا، وتُبقي مراقبات سطح المكتب وشريط المهام القراءات ظاهرة؛ ويُظهر <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> النافذة أو يخفيها في أي وقت</td>
</tr>
<tr>
<td width="50%" valign="top"><b>استبدال مدير المهام</b><br>يمكنه <a href="../docs-en/architecture/task-manager.md">استبدال مدير مهام Windows</a> (بالإنجليزية) والفتح عند <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>؛ ويشغّل مهام جديدة ويعيد تشغيل Windows Explorer. يقدّم تشغيل مهمة جديدة خمسة خيارات ضمن «التشغيل بصفة».</td>
<td width="50%" valign="top"><b>المظهر واللغات</b><br>خلفية Mica تتبع لون التمييز في النظام وسمته الفاتح أو الداكن؛ 10 لغات للواجهة، منها العربية بتخطيط معكوس من اليمين إلى اليسار</td>
</tr>
<tr>
<td width="50%" valign="top"><b>التحديثات داخل التطبيق</b><br>قناتان مستقرة وتجريبية، وتنزيل في الخلفية، وملاحظات الإصدار داخل التطبيق</td>
<td width="50%" valign="top"><b>الأذونات</b><br>كل العمليات ظاهرة للمستخدم العادي؛ والخدمة ذات الامتيازات وبدء التشغيل بصلاحيات المسؤول اختياريان</td>
</tr>
</table>

<details>
<summary><b>إضافة Argus إلى عميل ذكاء اصطناعي</b></summary>

فعّل **السماح لعملاء الذكاء الاصطناعي** في مجموعة **وصول الذكاء الاصطناعي** ضمن الإعدادات، ثم أضف Argus بإحدى الطريقتين:

- **دع عميل الذكاء الاصطناعي يتولى الأمر**: انقر **نسخ التعليمات** في بطاقة **دع عميل الذكاء الاصطناعي يجهّزه** وأرسل التعليمات إلى عميل قادر على تشغيل الأوامر أو تحرير الملفات، مثل مساعد البرمجة؛ فيضيف العميل Argus إلى إعدادات MCP الخاصة به.
- **أضفه يدويًا**: انقر **نسخ الإعدادات** في بطاقة **إعداد العميل** وادمجها في ملف إعدادات MCP الخاص بعميل الذكاء الاصطناعي. تشبه المثال أدناه، ومسار البرنامج هو المعروض في البطاقة.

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

يقتصر عمل عملاء الذكاء الاصطناعي على قراءة البيانات: فلا يمكنهم إنهاء العمليات أو تغيير الإعدادات، ولا تُعطى لهم أسطر الأوامر ولا عناوين النوافذ ولا أسماء الحسابات ولا اتصالات الشبكة ولا العناوين. وقد يرسل العميل نتائج الاستعلام إلى خدمة النموذج التي يستخدمها، فراجع شروط الخصوصية لديه قبل التفعيل. للتفاصيل انظر [وصول الذكاء الاصطناعي](../docs-en/guide/settings/ai-access.md) (بالإنجليزية).

</details>

<sub>نظرًا إلى المساحة وصيغ الصور التي يتيحها ملف README، فإن العروض أعلاه رسوم مبسطة لواجهة Argus بعمليات وبيانات نموذجية. وهي للاستئناس فقط؛ والتطبيق نفسه هو المرجع.</sub>

## 📦 التنزيل

احصل على أحدث إصدار مستقر وقيم SHA-256 للتحقق من [صفحة التنزيل الرسمية](https://argustask.com/en/download/). وجميع الإصدارات متاحة في [GitHub Releases](https://github.com/Ray-lea/Argus/releases).

| الملف | الوصف |
| --- | --- |
| `Argus_<version>_x64-setup.exe` / `Argus_<version>_arm64-setup.exe` | **برنامج التثبيت (موصى به).** يُثبَّت لجميع المستخدمين في `Program Files`؛ ويتطلب التثبيت والتحديث صلاحيات المسؤول. يدعم التحديثات داخل التطبيق. |
| `Argus_<version>_x64.exe` / `Argus_<version>_arm64.exe` | **النسخة المحمولة.** تعمل مباشرة بوصفها ملفًا تنفيذيًا مستقلًا وتشارك الإعدادات والسجل مع النسخة المثبّتة؛ ولا تدعم التحديث التلقائي. |
| `SHA256SUMS.txt` | قيم SHA-256 للتحقق من ملفات الإصدار أعلاه. |

[سياسة توقيع الشيفرة](#code-signing-policy) · [سياسة الخصوصية](../PRIVACY.md#english)

## 💻 متطلبات النظام

- **نظام التشغيل**: Windows 10 الإصدار 22H2 (البنية 19045) أو أحدث، بما في ذلك Windows 11 (x64 وARM64)
- **الرسوميات**: جهاز رسوميات ومشغّل يدعمان DirectX 11

انظر [التوافق](../docs-en/guide/hardware-data.md#system-compatibility) (بالإنجليزية) لمعرفة إصدارات Windows التي جرى اختبارها، والفروق بين الميزات، ومتطلبات الأذونات.

## 🔧 البناء من المصدر

المتطلبات:

- سلسلة أدوات Rust ‏`stable-x86_64-pc-windows-msvc` أو `stable-aarch64-pc-windows-msvc` (الإصدار 1.100.0 أو أحدث)
- Node.js 26.x بدءًا من 26.13.1 (وتُدعم أيضًا 24.x LTS بدءًا من 24.22.3) وpnpm 12.26.0
- Visual Studio Build Tools (حمل عمل «تطوير سطح المكتب بلغة C++»)

شغّل الأوامر الآتية في PowerShell من جذر المستودع:

```powershell
.\start.bat           # وضع التطوير: تُعاد عند تغيّر Rust أو الموارد عملية البناء والتشغيل تلقائيًا؛ وإذا فشل البناء بقيت النسخة العاملة
.\start.bat build     # بناء الإصدار: الناتج target\release\argus.exe
```

لفحص الشيفرة وتحزيم برنامج التثبيت وتنظيف الذاكرات المؤقتة، انظر [دليل التطوير](../docs-en/development/README.md) (بالإنجليزية).

## 🔑 اختصارات لوحة المفاتيح

| الإجراء | المفاتيح |
| --- | --- |
| التبديل بين الصفحات | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| الصفحة التالية / السابقة | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| البحث في العمليات | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| إيقاف التحديث مؤقتًا | اضغط <kbd>Ctrl</kbd> مطولًا، وأفلته للاستئناف (في العمليات والأداء) |
| فتح التفاصيل | <kbd>Enter</kbd> |
| إنهاء المهمة | <kbd>Alt</kbd>+<kbd>E</kbd> أو <kbd>Delete</kbd> (ويتخطى <kbd>Shift</kbd>+<kbd>Delete</kbd> التأكيد) |
| إظهار النافذة أو إخفاؤها (عام) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

القائمة الكاملة للاختصارات متاحة في الإعدادات ← اختصارات لوحة المفاتيح ← عرض الاختصارات، وتجد مزيدًا من تفاصيل الاستخدام في [دليل المستخدم](../docs-en/guide/README.md) (بالإنجليزية).

## 📚 التوثيق

التوثيق التفصيلي مكتوب بالإنجليزية؛ وتتوفر أيضًا [وثائق على الإنترنت](https://argustask.com/en/docs/) (للإصدار المستقر وإصدار التطوير).

| الوثيقة | نبذة |
| --- | --- |
| [البدء](../docs-en/start/quick-start.md) | بدء سريع، ومدخل إلى Argus، والتثبيت والتحديث، والمقارنة بمدير مهام Windows |
| [دليل المستخدم](../docs-en/guide/README.md) | الواجهة والعمليات، ومنطقة الإعلام والاختصارات، والإعدادات، ومصادر بيانات العتاد وحدودها |
| [دليل التطوير](../docs-en/development/README.md) | البيئة والأوامر، والبناء والذاكرات المؤقتة، ومرجعيات الأداء وقياسه |
| [البنية](../docs-en/architecture/README.md) | طبقات النظام وتدفق البيانات، والتقنيات، ومسؤوليات الوحدات |
| [التصميم](../docs-en/design/README.md) | مبادئ التصميم، وحركة الرسوم البيانية، ومظهر النافذة ومواد الخلفية |
| [المشكلات المعروفة](../docs-en/known-issues.md) | القيود المعروفة في الإصدار الحالي |
| [سجل التغييرات](../changelog/ar-SA.md) | التغييرات التفصيلية في كل إصدار |

## 💬 المجتمع

[![مجموعة QQ ‏453803497](https://img.shields.io/badge/QQ%20group-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![قناة Telegram ‏@argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

انضم إلى مجموعة QQ الناطقة بالصينية للإبلاغ عن المشكلات واقتراح الميزات وتبادل الخبرات مع المستخدمين الآخرين. وتنشر قناة Telegram أخبار الإصدارات والمشروع. ويمكن الوصول إلى الاثنتين من Argus عبر «حول» ← «الانضمام إلى مجموعة QQ» و«حول» ← «الانضمام إلى القناة».

## 🤝 المساهمة

نرحّب بالمشكلات وطلبات الدمج؛ يُرجى قراءة [دليل المساهمة](../.github/contributing/CONTRIBUTING.en.md) (بالإنجليزية) أولًا. وأبلغ عن الثغرات الأمنية على نحو خاص كما توضح [سياسة الأمان](../.github/SECURITY.md) (بالصينية).

## 🧭 خارطة الطريق

انظر [سجل التغييرات](../changelog/ar-SA.md) للتغييرات التي صدرت، و[خارطة الطريق](../docs-en/roadmap.md) (بالإنجليزية) للأعمال المخطط لها. ومن الأولويات الحالية ما يأتي.

- [ ] **توسيع مستشعرات العتاد**: مواصلة توسيع تغطية مستشعرات عتاد المستهلكين عبر مشغّل PawnIO الرسمي (انظر [تغطية العتاد](../docs-en/guide/hardware-data.md)، بالإنجليزية)
- [ ] **توسيع اختصارات لوحة المفاتيح**: التمييز بين مفاتيح التعديل اليسرى واليمنى، ودعم التركيبات المكوّنة من مفاتيح التعديل وحدها أو من مفتاحين غير تعديليين

<a id="code-signing-policy"></a>

## 🔐 سياسة توقيع الشيفرة

توقيع الشيفرة المجاني مقدَّم من [SignPath.io](https://about.signpath.io/)، والشهادة من [SignPath Foundation](https://signpath.org/).

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

التوقيع التجريبي مدمج؛ وتصدر الإصدارات الرسمية حاليًا دون توقيعات Windows Authenticode. وعند تفعيل التوقيع الإنتاجي سيشمل تطبيق Argus ومساعدات مدير المهام وبرنامج إلغاء التثبيت وبرنامج التثبيت المبنية من مصدر هذا المستودع عبر GitHub Actions. أما البرامج الخارجية المضمّنة فتحتفظ بتواقيعها الأصلية.

- **المُودِعون والمراجعون**: [@Ray-lea](https://github.com/Ray-lea)، المسؤول عن صيانة الشيفرة ومراجعة المساهمات الخارجية.
- **المعتمِدون**: [@Ray-lea](https://github.com/Ray-lea)، المسؤول عن الموافقة يدويًا على كل طلب توقيع إنتاجي.
- **سياسة الخصوصية**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). وتغطي فحوص التحديث المفعّلة افتراضيًا، والرجوع إلى الوكيل، وتنزيلات PawnIO عند الطلب، وملاحظات المستخدمين الطوعية، والتعامل مع بيانات الأطراف الخارجية.

تستخدم التحديثات داخل التطبيق مفتاح إصدار Minisign مستقلًا للتحقق من برامج التثبيت وأرقام الإصدارات؛ أما Windows Authenticode فيحدد هوية موقّع الملف التنفيذي.

## 🙏 شكر وتقدير

بُني Argus على المشاريع المفتوحة المصدر الآتية، ولها خالص الشكر:

| المشروع | الاستخدام |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | مكوّنات سطح المكتب الأصلية والنوافذ والجداول والرسوم البيانية |
| [windows-rs](https://github.com/microsoft/windows-rs) | ربط Rust بواجهات Windows البرمجية الأصلية |
| [Biome](https://biomejs.dev/)، [NSIS](https://nsis.sourceforge.io/) | فحوص التطوير وتحزيم Windows |
| [serde](https://serde.rs/)، [reqwest](https://github.com/seanmonstar/reqwest) وحزم Rust الأخرى | التسلسل والشبكات وسائر الوظائف الأساسية |
| [PawnIO](https://pawnio.eu/)، [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | المشغّل الموقّع ووحدات الجمع خلف مستشعرات النواة الاختيارية |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core)، [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)، [GNR-SMU](https://github.com/Kyworn/gnr-smu) | مراجع تخطيط سجلات المعالج مثل جداول AMD SMU |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)، [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | واجهات قياس وحدة معالجة الرسوميات |

جميع المكوّنات الخارجية وإشعارات تراخيصها مدرجة في [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt).

نشكر مجتمع [LINUX DO](https://linux.do/) على دعمه.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-ar-dark.svg"><img src="../docs/images/supporters/bronyaicu-ar-light.svg" width="720" alt="دعم المشروع وشكر خاص: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

## 📄 الترخيص

Argus برنامج حر، صادر بموجب [رخصة جنو العمومية العامة أفيرو (GNU AGPL)](../LICENSE) الإصدار 3 أو (بحسب اختيارك) أي إصدار أحدث (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>Argus · مدير مهام لنظام Windows · © 2026 مساهمو Argus</sub>
</div>
