<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Логотип Argus">

# Argus

**Швидкий, сучасний та інформативний диспетчер завдань для Windows**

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
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-active-dark.svg"><img src="../docs/images/languages/uk-active-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/uk/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/uk-dark.svg"><img src="../docs/images/website/uk-light.svg" alt="Офіційний сайт та інтерактивна демонстрація"></picture></a>

[![Остання версія](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases&sort=semver&label=версія&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![Завантаження](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=завантаження&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Платформа](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#system-requirements)
[![Ліцензія](https://img.shields.io/badge/ліцензія-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: Argus — проєкт дня в категорії Windows, 6 грудня 2026 року" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

<!-- sponsors:start · node scripts/sponsors.mjs -->
<p align="center">
  <b>Спонсори</b> · <a href="mailto:contact@argustask.com">Стати спонсором</a>
  <br>
  <a href="https://zhenapi.ai/p/argus" target="_blank" rel="sponsored noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/sponsors/zhenapi-en-dark.svg"><img src="../docs/images/sponsors/zhenapi-en-light.svg" width="332" height="84" alt="ZhenAPI — Real official LLM APIs, clear pricing."></picture></a>
</p>
<!-- sponsors:end -->

[Можливості](#features) · [Порівняння](#comparison) · [Завантаження](#download) · [Документація](#documentation) · [Спільнота](#community)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="Сторінка процесів Argus: застосунки впорядковано за назвою, угорі показано графіки використання ЦП, пам’яті, дисків, мережі та графічного процесора за останню хвилину.">
</picture>

<sub>На знімку показано англійський інтерфейс.</sub>

<br>

Argus безпосередньо звертається до нативних API Windows за допомогою Rust. Інтерфейс побудовано на нативних компонентах GPUI Kit, а графіки оновлюються плавно відповідно до частоти оновлення екрана. Назва проєкту походить від Аргуса Панопта — стоокого велетня з давньогрецької міфології.

<a id="comparison"></a>

## ⚡ Порівняння з Диспетчером завдань Windows

| | Argus | Диспетчер завдань Windows |
| --- | --- | --- |
| Перемикання сторінок і сортування | 28–52 мс | 127–871 мс |
| Холодний запуск | 739 мс | 2970 мс |
| Історія використання ресурсів | 30 днів за замовчуванням; показує найбільш завантажені процеси в будь-який минулий момент | Графіки продуктивності охоплюють останні 60 секунд |
| Показники обладнання | Температура ЦП (потрібні датчики ядра) й потужність, стан дисків та атрибути SMART | Немає температури ЦП і стану дисків |
| Діагностика | Зайняті файли, підключення та порти, сповіщення про витоки ресурсів | Немає; підключення й дескриптори файлів доступні лише через Монітор ресурсів |

Час є медіаною на незавантаженому ПК від клацання мишею (під час холодного запуску — від запуску програми) до повної появи цільового екрана у вікні. На завантаженому ПК різниця зростає: сортування в Диспетчері завдань Windows триває 2,5 секунди, тоді як Argus залишається в межах 100 мс. Повне порівняння й умови вимірювань наведено на сторінці [Порівняння з Диспетчером завдань Windows](../docs-en/start/comparison.md) (англійською).

<a id="features"></a>

## ✨ Можливості

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-en-dark.svg"><img src="../docs/images/features/processes-en-light.svg" width="390" alt="Сторінка процесів: перемикання між застосунками та деревом процесів, пошук процесів Visual Studio Code"></picture><br><b>Процеси</b>: перегляд за застосунками, деревом процесів, списком або розподілом. Пошук за кількома полями, сортування за іменем користувача та іншими стовпцями, завершення всього дерева. Групове завершення та зміна пріоритету, вибір ядер CPU, перевірка процесу (дескриптори, модулі, потоки). Позначки біля назви показують 32-бітні, непідписані програми й ті, що не відповідають, а також можливі витоки ресурсів.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-en-dark.svg"><img src="../docs/images/features/performance-en-light.svg" width="390" alt="Сторінка продуктивності: завантаження ЦП, частота, температура, енергоспоживання та графіки продуктивних і енергоефективних ядер"></picture><br><b>Продуктивність</b>: навантаження кожного ядра ЦП, частота, температура й енергоспоживання, мережевий обмін, завантаження NPU, а також дані про пам’ять, диски (SMART) і GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-en-dark.svg"><img src="../docs/images/features/history-en-light.svg" width="390" alt="Історія: вибір триденного проміжку й перегляд процесів, які найбільше використовували ресурси в обрані моменти"></picture><br><b>Історія</b>: після вибору часового проміжку клацання будь-якого моменту на графіку показує процеси, які тоді найбільше навантажували систему</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-en-dark.svg"><img src="../docs/images/features/files-en-light.svg" width="390" alt="Перетягнутий у вікно файл: Argus визначає, які процеси його використовують"></picture><br><b>Зайняті файли</b>: перетягніть файл або папку у вікно, щоб переглянути процеси, які їх використовують</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-en-dark.svg"><img src="../docs/images/features/rules-en-light.svg" width="390" alt="Контекстне меню процесу HandBrake: змінення пріоритету та ввімкнення режиму ефективності"></picture><br><b>Контекстне меню</b>: зміна пріоритету й увімкнення режиму ефективності. <a href="../docs-en/guide/settings/rules.md">Правила процесів</a> задають ядра ЦП і пріоритети ЦП, введення-виведення й пам’яті під час кожного запуску</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-en-dark.svg"><img src="../docs/images/features/ports-en-light.svg" width="390" alt="Пошук порту 8080 на сторінці підключень і завершення з’єднання"></picture><br><b>Підключення та порти</b>: пошук мережевих з’єднань і відповідних процесів за номером порту, можливість розірвати з’єднання.</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-en-dark.svg"><img src="../docs/images/features/ai-en-light.svg" width="806" alt="Клієнт ШІ аналізує уповільнення ПК за допомогою інструментів Argus через MCP та історії використання ресурсів"></picture><br><b>Доступ для ШІ</b>: локальні клієнти ШІ можуть через MCP читати дані про процеси, продуктивність, історію, служби та елементи автозапуску. Доступ лише для читання, типово вимкнений (<a href="../docs-en/guide/settings/ai-access.md">посібник англійською</a>).</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Служби й автозапуск</b><br>Запуск, зупинення та видалення служб, зміна типу запуску; увімкнення, вимкнення й видалення елементів автозапуску. До списку входять також несистемні заплановані завдання; доступний фільтр за стовпцем «Розташування».</td>
<td width="50%" valign="top"><b>Системний трей і монітори</b><br>Піктограма в системному треї показує завантаження ЦП, пам’яті, GPU, відеопам’яті чи NPU або час активності диска. У моніторах на робочому столі й панелі завдань показники групуються перетягуванням просто в попередньому перегляді; стиль, графіки, кольори та відступи можна змінити. <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> показує або приховує вікно.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Заміна Диспетчера завдань</b><br>Argus може <a href="../docs-en/architecture/task-manager.md">замінити стандартний Диспетчер завдань Windows</a> і відкриватися за <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>. Можна запускати нові завдання та перезапускати Провідник Windows; для запуску завдань доступні п’ять варіантів облікових даних.</td>
<td width="50%" valign="top"><b>Оформлення й мови</b><br>Фон Mica із системним кольором акценту та світлою чи темною темою. Доступні 15 вбудованих мов і <a href="../docs-en/guide/settings/language-plugins.md">мовні плагіни</a> з файлів.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Оновлення в застосунку</b><br>Стабільний і бета-канали, примітки до випуску та фонове завантаження з можливістю продовження. Джерело можна вибирати автоматично або обмежити офіційним дзеркалом.</td>
<td width="50%" valign="top"><b>Права доступу й конфіденційність</b><br>Звичайний користувач бачить усі процеси; служба з підвищеними привілеями та запуск від імені адміністратора необов’язкові. Без телеметрії використання та автоматичних звітів про збої (<a href="../PRIVACY.md#english">політика конфіденційності</a>, англійською)</td>
</tr>
</table>

<sub>Наведені вище демонстрації є ілюстративними анімаціями (англійською); випробувати інтерактивний інтерфейс можна на [офіційному сайті](https://argustask.com/uk/).</sub>

<a id="download"></a>

## 📦 Завантаження

> [!IMPORTANT]
> Якщо встановлено v0.7.0 або ранішу версію, спочатку вручну завантажте й запустіть [v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2), а тоді оновіть до останньої версії. Для інстальованої версії завершіть інсталяцію v0.9.2 і запустіть програму один раз.

Останню версію можна отримати в [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) або на [офіційній сторінці завантаження](https://argustask.com/uk/download/).

Офіційний вебсайт — лише [**argustask.com**](https://argustask.com/uk/). Інших доменів і дистриб’юторів немає.

Відмінності між установленою та портативною версіями, перевірку завантажень і оновлення описано на сторінці [Встановлення й оновлення](../docs-en/start/install.md) (англійською).

## 🔒 Політика конфіденційності

Argus локально обробляє дані про процеси, обладнання, мережеві підключення й використання ресурсів. Налаштування, історія та журнали діагностики зберігаються на пристрої. Argus не збирає телеметрію використання, не відстежує рекламу й не надсилає звіти про збої автоматично.

Про обробку даних під час оновлення, завантаження драйверів, роботи зі сторонніми сервісами й надсилання відгуків див. [політику конфіденційності](../PRIVACY.md#english) ([简体中文](../PRIVACY.md#简体中文)).

<a id="system-requirements"></a>

## 💻 Системні вимоги

- **Операційна система**: Windows 10 версії 22H2 (збірка 19045) або новіша, зокрема Windows 11 (архітектури x64 та ARM64).
- **Графіка**: відеопристрій і драйвер із підтримкою DirectX 11.

Відомості про перевірені версії Windows, відмінності у функціях і вимоги до прав доступу наведено в розділі [Сумісність](../docs-en/guide/hardware-data.md#system-compatibility) (англійською).

<a id="keyboard-shortcuts"></a>

## 🔑 Клавіатурні скорочення

| Дія | Клавіші |
| --- | --- |
| Перемикання сторінок | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Наступна / попередня сторінка | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Пошук | <kbd>Ctrl</kbd>+<kbd>F</kbd> або <kbd>/</kbd> |
| Запустити нове завдання | <kbd>Ctrl</kbd>+<kbd>N</kbd> (поза режимом введення тексту) |
| Тимчасове призупинення оновлення | Утримуйте <kbd>Ctrl</kbd> на сторінці «Процеси» або «Продуктивність». Коли ви відпустите клавішу, оновлення відновиться, якщо ви не призупинили його вручну. |
| Відкрити подробиці | <kbd>Enter</kbd> |
| Завершити завдання | На сторінці «Процеси» натисніть <kbd>Alt</kbd>+<kbd>E</kbd>. Якщо список у фокусі, можна також натиснути <kbd>Delete</kbd>. <kbd>Shift</kbd>+<kbd>Delete</kbd> пропускає підтвердження. |
| Показати або приховати вікно (глобально) | За замовчуванням <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd>. У налаштуваннях можна [змінити або вимкнути це скорочення](../docs-en/guide/settings/shortcuts.md#global-shortcut). |

Усі скорочення перелічено в **Налаштування → Клавіатурні скорочення → Переглянути скорочення**; додаткові пояснення є в [посібнику користувача](../docs-en/guide/README.md#keyboard-controls) (англійською).

<a id="documentation"></a>

## 📚 Документація

Офіційну документацію підготовлено англійською (`docs-en/`) та китайською (`docs/`). Доступна також [онлайн-документація](https://argustask.com/en/docs/) (англійською) для стабільної та розробницької версій.

| Документ | Зміст |
| --- | --- |
| [Початок роботи](../docs-en/start/quick-start.md) | Швидкий початок, знайомство з Argus, встановлення й оновлення, порівняння з Диспетчером завдань Windows |
| [Посібник користувача](../docs-en/guide/README.md) | Інтерфейс і керування, робота в системному треї, скорочення, налаштування, джерела та обмеження апаратних показників |
| [Посібник розробника](../docs-en/development/README.md) | Середовище розробки, команди, механізм збирання й кешування, оцінювання продуктивності |
| [Архітектура](../docs-en/architecture/README.md) | Рівні системи й потоки даних, вибір технологій, відповідальність модулів |
| [Дизайн](../docs-en/design/README.md) | Принципи оформлення, анімація графіків, зовнішній вигляд вікон і матеріали |
| [Відомі проблеми](../docs-en/known-issues.md) | Поточні відомі обмеження |
| [Функції поза планом розробки](../docs-en/not-planned.md) | Пропозиції, які команда розглянула й вирішила не включати до плану |
| [Журнал змін](../changelog/uk-UA.md) | Докладна історія змін у кожному випуску |

<a id="community"></a>

## 💬 Спільнота

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![Офіційний сервер Discord](https://img.shields.io/badge/Discord-Argus-5865F2?logo=discord&logoColor=white)](https://discord.gg/DUJzvrTNDq) [![Група QQ 1102367945](https://img.shields.io/badge/QQ-1102367945-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/vDZcqepGZU) [![Канал Telegram @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Запитання щодо використання можна поставити в [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). На [офіційному сервері Discord](https://discord.gg/DUJzvrTNDq) та в китайськомовній групі QQ можна повідомляти про проблеми, пропонувати функції й обговорювати використання програми. У Telegram-каналі публікують новини про випуски та проєкт. Усі три посилання також доступні в Argus у розділі **Про програму** (**Приєднатися до сервера**, **Приєднатися до групи QQ** та **Приєднатися до каналу**).

<a id="build-from-source"></a>

## 🔧 Збирання з вихідного коду

Вимоги для збирання:

- Інструментарій Rust `stable-x86_64-pc-windows-msvc` або `stable-aarch64-pc-windows-msvc` (версія 1.100.0 або новіша).
- Node.js 26.x від 26.15.0 (також підтримується Node.js 24.x LTS від 24.24.0) і pnpm 12.30.1.
- Visual Studio Build Tools із компонентом **Desktop development with C++** («Розробка класичних програм із C++»).

Виконайте в PowerShell із кореневої папки репозиторію:

```powershell
.\start.bat           # Режим розробки: зміни Rust і ресурсів запускають перебудову та перезапуск; у разі помилки поточний екземпляр продовжує роботу
.\start.bat build     # Збирання випуску: результат у target\release\argus.exe
```

Додаткові команди для перевірки коду, створення інсталятора й очищення кешів описано в [посібнику розробника](../docs-en/development/README.md) (англійською).

<a id="contributing"></a>

## 🤝 Участь у розробці

Повідомлення про проблеми (Issues) та запити на внесення змін (Pull Requests) вітаються. Перед участю ознайомтеся з [правилами внесення змін](../.github/contributing/CONTRIBUTING.en.md) (англійською). Про вразливості безпеки повідомляйте приватно відповідно до [політики безпеки](../.github/SECURITY.md) (китайською).

## 🧭 Плани розвитку

У [журналі змін](../changelog/uk-UA.md) наведено реалізовані можливості. [План розвитку](../docs-en/roadmap.md) і перелік [функцій поза планом розробки](../docs-en/not-planned.md) доступні англійською мовою. Зараз команда працює над двома завданнями.

- [ ] **Більше апаратних датчиків** — розширити підтримку споживчих пристроїв за допомогою офіційного драйвера PawnIO. Див. [перелік підтримуваного обладнання](../docs-en/guide/hardware-support/supported.md) англійською мовою.
- [ ] **Розширення клавіатурних скорочень**: розрізнення лівих і правих клавіш-модифікаторів, підтримка комбінацій лише з модифікаторів або двох звичайних клавіш.

## 🙏 Подяки

Argus створено на основі наведених нижче проєктів із відкритим кодом. Дякуємо їхнім розробникам!

| Проєкт | Призначення |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | Нативні компоненти інтерфейсу, вікна, таблиці та графіки |
| [windows-rs](https://github.com/microsoft/windows-rs) | Прив’язки Rust до нативних API Windows |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Перевірка коду й пакування Windows-інсталятора |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) та інші бібліотеки Rust | Серіалізація, мережеві запити й базові програмні компоненти |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Підписаний драйвер і модулі збирання даних для додаткових датчиків ядра |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Довідкові дані про регістри ЦП, зокрема таблиці AMD SMU |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Інтерфейси отримання телеметрії відеокарт |

Повний перелік сторонніх компонентів та їхні ліцензійні повідомлення містяться у файлі [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt).

Окрема подяка спільноті [LINUX DO](https://linux.do/) за підтримку.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-uk-dark.svg"><img src="../docs/images/supporters/bronyaicu-uk-light.svg" width="720" alt="Підтримка проєкту й особлива подяка: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

<a id="star-history"></a>

## ⭐ Історія зірок і визнання

Якщо Argus корисний у повсякденній роботі, зірочка (Star) на GitHub безпосередньо підтримає проєкт і допоможе більшій кількості користувачів дізнатися про програму.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Зміна кількості зірок репозиторію Argus у часі">
  </picture>
</a>

Застосунок представлено в [офіційній добірці GPUI Kit](https://gpui-kit.com/apps/) та у [випуску 422 щотижневика Жуань Іфена «Tech Enthusiast Weekly»](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html) (китайською).

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Активні учасники розробки Ray-lea/Argus за останні 28 днів" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<a id="license"></a>

## 📄 Ліцензія

Argus — вільне програмне забезпечення, що поширюється за ліцензією [GNU Affero General Public License](../LICENSE) версії 3 або (на вибір користувача) будь-якої новішої версії (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>Argus · Диспетчер завдань для Windows · © 2026 Учасники розробки Argus</sub>
</div>
