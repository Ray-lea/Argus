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

На [офіційному сайті](https://argustask.com/uk/) можна випробувати інтерактивний інтерфейс і ознайомитися з функціями без завантаження та встановлення програми. Сайт містить інтерактивну демонстрацію та відомості про можливості програми.

[![Остання версія](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases&sort=semver&label=версія&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![Завантаження](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=завантаження&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Платформа](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-системні-вимоги)
[![Ліцензія](https://img.shields.io/badge/ліцензія-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: Argus — проєкт дня в категорії Windows, 6 грудня 2026 року" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[Можливості](#-можливості) · [Завантаження](#-завантаження) · [Збирання з вихідного коду](#-збирання-з-вихідного-коду) · [Клавіатурні скорочення](#-клавіатурні-скорочення) · [Документація](#-документація) · [Спільнота](#-спільнота)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="Сторінка процесів Argus: застосунки впорядковано за назвою, угорі показано графіки використання ЦП, пам’яті, дисків, мережі та графічного процесора за останню хвилину.">
</picture>

<br>

Argus безпосередньо звертається до нативних API Windows за допомогою Rust. Інтерфейс побудовано на нативних компонентах GPUI Kit, а графіки оновлюються плавно відповідно до частоти оновлення екрана. Назва проєкту походить від Аргуса Панопта — стоокого велетня з давньогрецької міфології.

## ⭐ Історія зірок GitHub

Якщо Argus корисний тобі в повсякденній роботі, підтримай проєкт зірочкою (Star) на GitHub. Це простий спосіб подякувати розробникам і допомогти іншим користувачам дізнатися про програму.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Зміна кількості зірок репозиторію Argus у часі">
  </picture>
</a>

## ✨ Можливості

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-en-dark.svg"><img src="../docs/images/features/processes-en-light.svg" width="390" alt="Сторінка процесів: перемикання між застосунками та деревом процесів, пошук процесів Visual Studio Code"></picture><br><b>Процеси</b>: перегляд за застосунками, деревом процесів або списком; пошук, сортування й завершення дерева процесів. Можна вибрати кілька процесів, завершити їх або змінити пріоритет одночасно.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-en-dark.svg"><img src="../docs/images/features/performance-en-light.svg" width="390" alt="Сторінка продуктивності: завантаження ЦП, частота, температура, енергоспоживання та графіки продуктивних і енергоефективних ядер"></picture><br><b>Продуктивність</b>: завантаження кожного ядра ЦП, частота, температура, енергоспоживання, а також дані про пам’ять, диски, мережу та графічний процесор.</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-en-dark.svg"><img src="../docs/images/features/history-en-light.svg" width="390" alt="Історія: вибір триденного проміжку й перегляд процесів, які найбільше використовували ресурси в обрані моменти"></picture><br><b>Історія</b>: вибери часовий проміжок і клацни будь-який момент на графіку, щоб побачити процеси, які тоді найбільше навантажували систему.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-en-dark.svg"><img src="../docs/images/features/files-en-light.svg" width="390" alt="Перетягнутий у вікно файл: Argus визначає, які процеси його використовують"></picture><br><b>Зайняті файли</b>: перетягни файл або папку у вікно, щоб переглянути процеси, які їх використовують.</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-en-dark.svg"><img src="../docs/images/features/rules-en-light.svg" width="390" alt="Контекстне меню процесу HandBrake: змінення пріоритету та ввімкнення режиму ефективності"></picture><br><b>Контекстне меню</b>: зміна пріоритету, увімкнення режиму ефективності або створення правила, що застосовуватиметься під час кожного запуску процесу.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-en-dark.svg"><img src="../docs/images/features/ports-en-light.svg" width="390" alt="Пошук порту 8080 на сторінці підключень і завершення з’єднання"></picture><br><b>Підключення та порти</b>: пошук мережевих з’єднань і відповідних процесів за номером порту, можливість розірвати з’єднання.</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-en-dark.svg"><img src="../docs/images/features/ai-en-light.svg" width="806" alt="Клієнт ШІ аналізує уповільнення ПК за допомогою інструментів Argus через MCP та історії використання ресурсів"></picture><br><b>Доступ для ШІ</b>: локальні клієнти ШІ можуть через MCP читати дані про процеси, продуктивність, історію, служби та елементи автозапуску. Доступ лише для читання, типово вимкнений (<a href="../docs-en/guide/settings/ai-access.md">посібник англійською</a>).</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Служби й автозапуск</b><br>Запуск, зупинення та видалення служб, зміна типу запуску; увімкнення, вимкнення й видалення елементів автозапуску. До списку входять також несистемні заплановані завдання; доступний фільтр за стовпцем «Розташування».</td>
<td width="50%" valign="top"><b>Системний трей і монітори</b><br>Піктограма в системному треї показує поточне завантаження ЦП, а монітори на робочому столі й панелі завдань постійно відображають показники. <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> показує або приховує вікно.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Заміна Диспетчера завдань</b><br>Argus може <a href="../docs-en/architecture/task-manager.md">замінити стандартний Диспетчер завдань Windows</a> і відкриватися за <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>. Можна запускати нові завдання та перезапускати Провідник Windows; для запуску завдань доступні п’ять варіантів облікових даних.</td>
<td width="50%" valign="top"><b>Оформлення й мови</b><br>Ефект Mica, використання системного кольору акценту та світлої чи темної теми; підтримка багатьох мов інтерфейсу, зокрема української.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Оновлення в застосунку</b><br>Стабільний і бета-канали, фонове завантаження оновлень та перегляд приміток до випуску в програмі.</td>
<td width="50%" valign="top"><b>Права доступу</b><br>Звичайний користувач бачить усі процеси; служба з підвищеними привілеями та запуск від імені адміністратора необов’язкові.</td>
</tr>
</table>

<details>
<summary><b>Як підключити Argus до клієнта ШІ</b></summary>

У розділі налаштувань **Доступ для ШІ** увімкни параметр **Дозволити клієнтам ШІ**, після чого вибери один зі способів:

- **Автоматичне налаштування клієнтом ШІ**: натисни **Копіювати інструкцію** на картці **Дозволити клієнту ШІ налаштувати підключення** та надішли скопійований текст клієнту, який уміє виконувати команди або редагувати файли (наприклад, помічнику для програмування). Він сам додасть Argus до своєї конфігурації MCP.
- **Ручне налаштування**: натисни **Копіювати конфігурацію** на картці **Налаштування клієнта** та об’єднай її з конфігураційним файлом MCP клієнта ШІ. Приклад наведено нижче; фактичний шлях до програми дивись на картці.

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

Клієнти ШІ мають лише доступ до читання: вони не можуть завершувати процеси або змінювати налаштування. Їм не передаються командні рядки процесів, заголовки вікон, імена облікових записів, мережеві з’єднання та адреси. Водночас клієнт ШІ може передавати результати запитів зовнішньому постачальнику моделі, тому перед увімкненням функції перевір його умови конфіденційності. Докладніше — у [посібнику з доступу для ШІ](../docs-en/guide/settings/ai-access.md) (англійською).

</details>

<sub>Через обмеження формату README і форматів зображень наведені демонстрації є спрощеними відтвореннями інтерфейсу Argus із прикладами процесів і показників. Вони мають довідковий характер; фактичний вигляд і робота програми можуть відрізнятися. Поки немає українських ілюстрацій, використано англійські.</sub>

## 📦 Завантаження

Завантаж останню стабільну версію та контрольні суми SHA-256 на [офіційній сторінці завантаження](https://argustask.com/uk/download/). Усі випуски доступні в [GitHub Releases](https://github.com/Ray-lea/Argus/releases).

| Файл | Опис |
| --- | --- |
| `Argus_<version>_x64-setup.exe` / `Argus_<version>_arm64-setup.exe` | **Версія зі встановленням (рекомендовано).** Встановлюється для всіх користувачів до `Program Files`; встановлення й оновлення потребують дозволу адміністратора. Підтримує оновлення безпосередньо з програми. |
| `Argus_<version>_x64.exe` / `Argus_<version>_arm64.exe` | **Портативна версія.** Запускається як окремий виконуваний файл, використовує спільні налаштування та історію з установленою версією; автоматичне оновлення не підтримується. |
| `SHA256SUMS.txt` | Контрольні суми SHA-256 перелічених файлів випуску. |

[Політика підписування коду](#code-signing-policy) · [Політика конфіденційності](../PRIVACY.md#english) (англійською)

## 💻 Системні вимоги

- **Операційна система**: Windows 10 версії 22H2 (збірка 19045) або новіша, зокрема Windows 11 (архітектури x64 та ARM64).
- **Графіка**: відеопристрій і драйвер із підтримкою DirectX 11.

Відомості про перевірені версії Windows, відмінності у функціях і вимоги до прав доступу наведено в розділі [Сумісність](../docs-en/guide/hardware-data.md#system-compatibility) (англійською).

## 🔧 Збирання з вихідного коду

Перед збиранням підготуй:

- Інструментарій Rust `stable-x86_64-pc-windows-msvc` або `stable-aarch64-pc-windows-msvc` (версія 1.100.0 або новіша).
- Node.js 26.x від 26.13.1 (також підтримується Node.js 24.x LTS від 24.22.3) і pnpm 12.26.0.
- Visual Studio Build Tools із компонентом **Desktop development with C++** («Розробка класичних програм із C++»).

Виконай у PowerShell із кореневої папки репозиторію:

```powershell
.\start.bat           # Режим розробки: зміни Rust і ресурсів запускають перебудову та перезапуск;
                      # якщо збирання завершиться з помилкою, поточний екземпляр залишиться працювати
.\start.bat build     # Збирання випуску: результат у target\release\argus.exe
```

Додаткові команди для перевірки коду, створення інсталятора й очищення кешів описано в [посібнику розробника](../docs-en/development/README.md) (англійською).

## 🔑 Клавіатурні скорочення

| Дія | Клавіші |
| --- | --- |
| Перемикання сторінок | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Наступна / попередня сторінка | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Пошук процесів | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Тимчасове призупинення оновлення | Утримуй <kbd>Ctrl</kbd>; відпусти, щоб відновити (на сторінках «Процеси» й «Продуктивність») |
| Відкрити подробиці | <kbd>Enter</kbd> |
| Завершити завдання | <kbd>Alt</kbd>+<kbd>E</kbd> або <kbd>Delete</kbd> (<kbd>Shift</kbd>+<kbd>Delete</kbd> — без підтвердження) |
| Показати або приховати вікно (глобально) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

Усі скорочення перелічено в **Налаштування → Клавіатурні скорочення → Переглянути скорочення**; додаткові пояснення є в [посібнику користувача](../docs-en/guide/README.md) (англійською).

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
| [Журнал змін](../changelog/uk-UA.md) | Докладна історія випусків: новіші записи українською, давніші — англійською |

## 💬 Спільнота

[![Група QQ 453803497](https://img.shields.io/badge/QQ-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Канал Telegram @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Долучайся до китайськомовної групи QQ, щоб повідомляти про проблеми, пропонувати нові функції й обговорювати використання програми. У Telegram-каналі публікують новини про випуски та проєкт. Обидва посилання також доступні в Argus у розділі **Про програму**.

## 🤝 Участь у розробці

Розробники приймають повідомлення про проблеми (Issues) та запити на внесення змін (Pull Requests). Перед участю ознайомся з [правилами внесення змін](../.github/contributing/CONTRIBUTING.en.md) (англійською). Про вразливості безпеки повідомляй приватно відповідно до [політики безпеки](../.github/SECURITY.md) (китайською).

## 🧭 Плани розвитку

У [журналі змін](../changelog/uk-UA.md) наведено реалізовані можливості, а в [плані розвитку](../docs-en/roadmap.md) — заплановані. Серед поточних пріоритетів:

- [ ] **Розширення підтримки апаратних датчиків**: подальше збільшення переліку підтримуваних датчиків споживчого обладнання за допомогою офіційного драйвера PawnIO (див. [підтримуване обладнання](../docs-en/guide/hardware-data.md)).
- [ ] **Розширення клавіатурних скорочень**: розрізнення лівих і правих клавіш-модифікаторів, підтримка комбінацій лише з модифікаторів або двох звичайних клавіш.

<a id="code-signing-policy"></a>

## 🔐 Політика підписування коду

Безкоштовне підписування коду забезпечує [SignPath.io](https://about.signpath.io/), а сертифікат надає [SignPath Foundation](https://signpath.org/).

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Наразі налаштовано тестове підписування; офіційні випуски ще поширюються без підпису Windows Authenticode. Після впровадження підписування випусків воно охоплюватиме застосунок Argus, допоміжні компоненти заміни Диспетчера завдань, деінсталятор та інсталятор, зібрані через GitHub Actions із вихідного коду цього репозиторію. Сторонні програми, які входять до комплекту, зберігатимуть власні підписи.

- **Автор комітів і рецензент (Committers and reviewers)**: [@Ray-lea](https://github.com/Ray-lea), супроводжує код і перевіряє зовнішні внески.
- **Особа, що затверджує підписування (Approvers)**: [@Ray-lea](https://github.com/Ray-lea), вручну підтверджує кожне підписування офіційного випуску.
- **Політика конфіденційності**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). Описує перевірку оновлень, увімкнену типово, резервні проксі-сервери, завантаження PawnIO за потреби, добровільне надсилання відгуків та обробку даних сторонніми службами.

Для оновлень усередині програми застосовується окремий ключ випусків Minisign, що перевіряє інсталятори й номери версій. Windows Authenticode використовується для підтвердження видавця виконуваних файлів.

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

## 📄 Ліцензія

Argus — вільне програмне забезпечення, що поширюється за ліцензією [GNU Affero General Public License](../LICENSE) версії 3 або (на твій вибір) будь-якої новішої версії (`AGPL-3.0-or-later`).

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Активні учасники розробки Ray-lea/Argus за останні 28 днів" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<div align="center">
<br>
<sub>Argus · Диспетчер завдань для Windows · © 2026 Учасники розробки Argus</sub>
</div>
