<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Argus 標誌">

# Argus

**快速、現代、資訊豐富的 Windows 工作管理員**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-active-dark.svg"><img src="../docs/images/languages/zh-TW-active-light.svg" alt="繁體中文" height="32"></picture></a>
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
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/zh-TW/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/zh-TW-dark.svg"><img src="../docs/images/website/zh-TW-light.svg" alt="官網與線上體驗"></picture></a>

[![最新版本](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases&sort=semver&label=Release&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![下載次數](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=Downloads&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![平台](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#system-requirements)
[![授權條款](https://img.shields.io/badge/License-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

<!-- sponsors:start · node scripts/sponsors.mjs -->
<p align="center">
  <b>贊助商</b> · <a href="mailto:contact@argustask.com">成為贊助商</a>
  <br>
  <a href="https://zhenapi.ai/p/argus" target="_blank" rel="sponsored noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/sponsors/zhenapi-en-dark.svg"><img src="../docs/images/sponsors/zhenapi-en-light.svg" width="332" height="84" alt="ZhenAPI — Real official LLM APIs, clear pricing."></picture></a>
</p>
<!-- sponsors:end -->

[功能](#features) · [比較](#comparison) · [下載](#download) · [文件](#documentation) · [交流與意見反應](#community)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-dark.png">
  <img src="../docs/images/screenshot-light.png" alt="Argus 處理程序頁，依名稱遞增排序的應用程式及其資源使用量。上方折線顯示最近一分鐘的 CPU、記憶體、磁碟、網路與 GPU 負載。">
</picture>

預覽圖為簡體中文介面。

Argus 以 Rust 直接呼叫 Windows 原生介面，使用 GPUI Kit 原生元件建構介面，圖表折線隨螢幕更新率連續移動。專案名稱取自希臘神話中的百眼巨人阿爾戈斯（Argus Panoptes）。

<a id="comparison"></a>

## ⚡ 與 Windows 工作管理員比較

| | Argus | Windows 工作管理員 |
| --- | --- | --- |
| 頁面切換與排序 | 28–52 ms | 127–871 ms |
| 冷啟動 | 739 ms | 2970 ms |
| 資源使用量歷程 | 預設保留 30 天，可回看任一時刻最忙碌的處理程序 | 效能頁折線顯示最近 60 秒 |
| 硬體讀數 | CPU 溫度（需開啟核心感測器）與功耗、磁碟健康狀態與 SMART 屬性 | 不顯示 CPU 溫度與磁碟健康狀態 |
| 疑難排解 | 檔案使用狀況、連接埠與連線、資源洩漏提示 | 無；連線與檔案控制代碼需藉助資源監視器 |

表中耗時為閒置電腦上從按一下（冷啟動從啟動程式）到視窗完整顯示目標畫面的中位數。電腦忙碌時差距更大：Windows 工作管理員排序要等 2.5 秒，Argus 仍在 100 ms 以內。完整比較與量測條件見[與 Windows 工作管理員比較](../docs/start/comparison.md)（簡體中文）。

<a id="features"></a>

## ✨ 功能

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-zh-TW-dark.svg"><img src="../docs/images/features/processes-zh-TW-light.svg" width="390" alt="處理程序頁從依應用程式檢視切換到處理程序樹，再搜尋 code，篩選出 Visual Studio Code 及其子處理程序"></picture><br><b>處理程序</b>：依應用程式、處理程序樹、清單或分佈檢視，支援組合多個欄位搜尋、依使用者名稱等欄位排序與結束處理程序樹；可多選批次結束或調整優先順序與 CPU 核心，支援處理程序檢查（控制代碼、模組、執行緒），並在名稱旁標出 32 位元、未簽署、沒有回應與疑似資源洩漏的程式。</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-zh-TW-dark.svg"><img src="../docs/images/features/performance-zh-TW-light.svg" width="390" alt="效能頁顯示 CPU 使用率、速度、溫度與功耗，以及每個效能核心與效率核心的折線"></picture><br><b>效能</b>：CPU 各核心負載、時脈、溫度與功耗，網路速率、NPU 使用率，以及記憶體、磁碟（SMART）與顯示卡詳細資料</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-zh-TW-dark.svg"><img src="../docs/images/features/history-zh-TW-light.svg" width="390" alt="在歷程記錄頁的時間範圍清單中選擇 3 天，再先後按一下折線上的兩個時段，下方列出各時段最忙碌的處理程序"></picture><br><b>歷程記錄</b>：選擇時間範圍後按一下折線上的任意時刻，檢視當時最忙碌的處理程序</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-zh-TW-dark.svg"><img src="../docs/images/features/files-zh-TW-light.svg" width="390" alt="將試算表檔案拖放至視窗後，對話方塊列出使用它的 Excel 與檔案總管，並結束其中一個處理程序"></picture><br><b>檔案使用狀況</b>：將檔案或資料夾拖放至視窗，列出使用它的處理程序</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-zh-TW-dark.svg"><img src="../docs/images/features/rules-zh-TW-light.svg" width="390" alt="以滑鼠右鍵按一下 HandBrake，將優先順序設為低，再開啟效率模式"></picture><br><b>快顯功能表</b>：設定優先順序或開啟效率模式。可用<a href="../docs/guide/settings/rules.md">處理程序規則</a>在每次啟動時自動設定 CPU 核心及 CPU、I/O 和記憶體優先順序</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-zh-TW-dark.svg"><img src="../docs/images/features/ports-zh-TW-light.svg" width="390" alt="在連線頁搜尋 8080，找到接聽與連線該連接埠的處理程序，並中斷連線"></picture><br><b>連線與連接埠</b>：依連接埠尋找連線及所屬處理程序，可直接中斷</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-zh-TW-dark.svg"><img src="../docs/images/features/ai-zh-TW-light.svg" width="806" alt="AI 用戶端詢問昨天下午電腦為何變慢，經 MCP 呼叫 Argus 的兩個工具後作答；旁邊的 Argus 歷程記錄頁標出 15:05–15:20，並列出這段時間最忙的處理程序"></picture><br><b>AI 存取</b>：本機的 AI 用戶端可透過 MCP 唯讀查詢處理程序、效能、歷程記錄、服務與啟動項目，預設關閉（<a href="../docs/guide/settings/ai-access.md">使用說明</a>，簡體中文）</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>服務與啟動項目</b><br>啟動、停止或刪除服務並修改啟動類型，啟用、停用或刪除啟動項目。啟動頁包含非系統排程工作，可依位置篩選。</td>
<td width="50%" valign="top"><b>系統匣與監控</b><br>系統匣圖示可顯示 CPU、記憶體、GPU、顯示記憶體、磁碟使用時間或 NPU。桌面監控與工作列監控可在預覽上拖曳讀數分組，並更換樣式、圖形、色彩與間距。<kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> 隨時顯示或隱藏視窗</td>
</tr>
<tr>
<td width="50%" valign="top"><b>取代工作管理員</b><br>可<a href="../docs/architecture/task-manager.md">取代 Windows 工作管理員</a>並回應 <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>（連結文件為簡體中文）；可執行新工作、重新啟動檔案總管。「執行新工作」提供五種執行身分。</td>
<td width="50%" valign="top"><b>外觀與語言</b><br>Mica 材質跟隨系統強調色與淺色、深色佈景主題。內建 15 種介面語言，支援從檔案載入<a href="../docs/guide/settings/language-plugins.md">語言外掛程式</a>。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>應用程式內更新</b><br>可選穩定版或測試版，檢視更新內容。背景下載支援自動選擇路線、僅使用官方鏡像與續傳。</td>
<td width="50%" valign="top"><b>權限與隱私</b><br>以標準權限即可檢視全部處理程序；特殊權限服務與系統管理員執行可依需要開啟。不含使用遙測與自動當機回報（<a href="../PRIVACY.md#简体中文">隱私權政策</a>，簡體中文）</td>
</tr>
</table>

<sub>以上為示意動畫，可在 [官方網站](https://argustask.com/zh-TW/) 直接互動體驗。</sub>

<a id="download"></a>

## 📦 下載

> [!IMPORTANT]
> 從 v0.7.0 或更早的版本升級時，請先手動下載並執行 [v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2)，再升級至最新版。使用安裝版時，請先完成 v0.9.2 的安裝並啟動一次。

從 [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) 或[官網下載頁](https://argustask.com/zh-TW/download/)取得最新版。

[**argustask.com**](https://argustask.com/zh-TW/) 是唯一官網，沒有其他網域，也未與任何第三方網站合作散布。

安裝版與免安裝版的差異、下載驗證與更新方式見[安裝與更新](../docs/start/install.md)（簡體中文）。

## 🔒 隱私權政策

Argus 在本機處理處理程序、硬體、網路連線與資源使用資料。設定、歷程記錄和診斷記錄都儲存在本機。Argus 不含使用行為遙測、廣告追蹤或自動當機回報。

自動更新、驅動程式下載、外部服務與意見回饋涉及的資料處理方式，請參閱[隱私權政策](../PRIVACY.md#简体中文)（[English](../PRIVACY.md#english)）。

<a id="system-requirements"></a>

## 💻 系統需求

- **作業系統**：Windows 10 22H2（組建 19045）及更新版本（含 Windows 11），支援 x64 與 ARM64 架構
- **圖形**：支援 DirectX 11 的圖形裝置與驅動程式

已驗證的系統版本、功能差異與權限需求詳見[相容範圍](../docs/guide/hardware-data.md#系统兼容范围)（簡體中文）。

<a id="keyboard-shortcuts"></a>

## 🔑 快速鍵

| 操作 | 按鍵 |
| --- | --- |
| 切換頁面 | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| 下一個 / 上一個頁面 | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| 搜尋 | <kbd>Ctrl</kbd>+<kbd>F</kbd> 或 <kbd>/</kbd> |
| 執行新工作 | <kbd>Ctrl</kbd>+<kbd>N</kbd>（輸入文字時無效） |
| 暫時停止重新整理 | 在處理程序頁或效能頁按住 <kbd>Ctrl</kbd>。放開後恢復重新整理，若已手動暫停則維持暫停。 |
| 開啟詳細資料 | <kbd>Enter</kbd> |
| 結束處理程序 | 在處理程序頁按 <kbd>Alt</kbd>+<kbd>E</kbd>，清單取得焦點時也可按 <kbd>Delete</kbd>。<kbd>Shift</kbd>+<kbd>Delete</kbd> 略過確認。 |
| 顯示或隱藏視窗（全域） | 預設為 <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd>，可在設定中[變更或停用](../docs/guide/settings/shortcuts.md#全局快捷键)。 |

完整按鍵清單可在「設定 → 快速鍵 → 檢視快速鍵」中查看；更多操作說明見[使用指南](../docs/guide/README.md#键盘操作)（簡體中文）。

<a id="documentation"></a>

## 📚 文件

詳細文件使用簡體中文，可瀏覽[線上文件](https://argustask.com/docs/)（含穩定版與開發版）。

| 文件 | 內容概覽 |
| --- | --- |
| [入門](../docs/start/quick-start.md) | 快速入門、Argus 簡介、安裝與更新、與 Windows 工作管理員的比較 |
| [使用指南](../docs/guide/README.md) | 介面與操作、背景常駐與快速鍵、設定說明、硬體資料的來源與限制 |
| [開發指南](../docs/development/README.md) | 開發環境與命令、建置與快取機制、效能基準與測量方法 |
| [架構](../docs/architecture/README.md) | 系統分層與資料流、技術選型、各模組職責 |
| [設計](../docs/design/README.md) | 設計原則、折線動畫、視窗外觀與材質 |
| [不在計畫內的需求](../docs/not-planned.md) | 已評估且不納入規劃的需求 |
| [已知問題](../docs/known-issues.md) | 目前版本的已知限制 |
| [更新記錄](../changelog/zh-TW.md) | 歷次版本的詳細變更 |

<a id="community"></a>

## 💬 交流與意見反應

[![GitHub 討論區](https://img.shields.io/badge/GitHub-%E8%A8%8E%E8%AB%96%E5%8D%80-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![官方 Discord 伺服器](https://img.shields.io/badge/Discord-Argus-5865F2?logo=discord&logoColor=white)](https://discord.gg/DUJzvrTNDq) [![QQ 群組 1102367945](https://img.shields.io/badge/QQ-1102367945-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/vDZcqepGZU) [![Telegram 頻道 @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

使用問題可在 [GitHub 討論區](https://github.com/Ray-lea/Argus/discussions/categories/q-a)提問。也歡迎加入[官方 Discord 伺服器](https://discord.gg/DUJzvrTNDq)或 QQ 群組回報問題、提出建議與交流使用心得，或加入 Telegram 頻道取得版本更新與專案動態。這三個入口也可在應用程式的「關於」頁（加入伺服器、加入 QQ 群、加入頻道）開啟。

<a id="build-from-source"></a>

## 🔧 從原始碼建置

建置前需準備以下環境：

- Rust `stable-x86_64-pc-windows-msvc` 或 `stable-aarch64-pc-windows-msvc` 工具鏈（1.100.0 及以上）
- Node.js 26.15.0 及以上的 26.x 版本（亦支援 24.24.0 及以上的 24.x LTS）與 pnpm 12.30.1
- Visual Studio Build Tools（選取「使用 C++ 的桌面開發」工作負載）

在存放庫根目錄使用 PowerShell 執行：

```powershell
.\start.bat           # 開發模式：修改 Rust 與資源檔案後自動編譯並重新啟動；編譯失敗時保留目前執行個體
.\start.bat build     # 發行建置：產生 target\release\argus.exe
```

程式碼檢查、安裝程式封裝與快取清理等命令，詳見[開發指南](../docs/development/README.md)（簡體中文）。

## 🤝 參與貢獻

歡迎提交問題與提取要求，參與前請先閱讀[貢獻指南](../.github/contributing/CONTRIBUTING.zh-TW.md)。安全漏洞請依[安全政策](../.github/SECURITY.md)（簡體中文）私下回報。

## 🧭 路線圖

已發布的變更見[更新記錄](../changelog/zh-TW.md)，後續計畫見[路線圖](../docs/roadmap.md)（簡體中文），不納入規劃的需求見[不在計畫內的需求](../docs/not-planned.md)（簡體中文）。目前的工作包括以下兩項。

- [ ] **硬體感測器擴充**：透過官方 PawnIO 驅動程式持續擴大消費級硬體的感測器涵蓋範圍；詳見[支援的硬體](../docs/guide/hardware-support/supported.md)（簡體中文）。
- [ ] **快速鍵擴充**：區分左右輔助按鍵，支援僅由輔助按鍵或兩個一般按鍵組成的組合。

## 🙏 致謝

Argus 建構於以下開放原始碼專案之上，謹致謝忱：

| 專案 | 用途 |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | 原生桌面元件、視窗、表格與折線 |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows 原生介面的 Rust 繫結 |
| [Biome](https://biomejs.dev/)、[NSIS](https://nsis.sourceforge.io/) | 開發檢查與 Windows 封裝 |
| [serde](https://serde.rs/)、[reqwest](https://github.com/seanmonstar/reqwest) 等 Rust crate | 序列化、網路請求等基礎功能 |
| [PawnIO](https://pawnio.eu/)、[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | 選用核心感測器所使用的簽署驅動程式與擷取模組 |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core)、[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)、[GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU 表等 CPU 暫存器配置參考 |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)、[AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | 顯示卡遙測介面 |

全部第三方元件及其授權條款聲明見 [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt)。

感謝 [LINUX DO](https://linux.do/) 社群的支持。

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-zh-TW-dark.svg"><img src="../docs/images/supporters/bronyaicu-zh-TW-light.svg" width="720" alt="專案支持 &amp; 特別致謝：bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

## ⭐ Star 趨勢與認可

若 Argus 對日常使用有所幫助，歡迎在 GitHub 上加上星標，支持專案並協助更多使用者發現 Argus。

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Argus 的 Star 數量變化">
  </picture>
</a>

入選 [GPUI Kit 官方精選應用](https://gpui-kit.com/zh-CN/apps/)，並收錄於阮一峰[《科技愛好者週刊》第 422 期](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html)。

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

## 📄 授權條款

Argus 為自由軟體，依據 [GNU Affero General Public License](../LICENSE) 第 3 版或任何更新版本（`AGPL-3.0-or-later`）發布。

<div align="center">
<br>
<sub>Argus · Windows 工作管理員 · © 2026 Argus contributors</sub>
</div>
