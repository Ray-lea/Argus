# 參與貢獻

[简体中文](../CONTRIBUTING.md) · **繁體中文** · [English](CONTRIBUTING.en.md) · [Español](CONTRIBUTING.es.md) · [Deutsch](CONTRIBUTING.de.md) · [日本語](CONTRIBUTING.ja.md) · [한국어](CONTRIBUTING.ko.md) · [Français](CONTRIBUTING.fr.md) · [Русский](CONTRIBUTING.ru.md) · [Türkçe](CONTRIBUTING.tr.md) · [Português (Brasil)](CONTRIBUTING.pt-BR.md)

感謝關注 Argus。提交問題與提取要求之前，請先閱讀本頁。

## 回報問題

- Issue 範本分為缺陷回報、讀數異常、硬體支援、功能建議與翻譯問題；使用疑問請在[討論區](https://github.com/Ray-lea/Argus/discussions/categories/q-a)發問。每個 Issue 僅寫一個問題或需求。
- 提交功能建議前，請先查閱[不在計畫內的需求](../../docs/not-planned.md)（簡體中文）。
- 缺陷回報與讀數異常需要診斷資訊。在**關於**頁按一下**複製診斷資訊**後貼上，內容包括版本、執行狀態、硬體與顯示設定。Argus 無法啟動時，請填寫 Argus 完整版本、Windows 版本與安裝方式。
- 缺陷回報與讀數異常必須附上診斷記錄，未提供記錄的 Issue 將直接關閉。診斷記錄位於**關於 → 開啟記錄檔資料夾**；無法啟動時，可在檔案總管網址列輸入 `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics`。附上涵蓋問題時間的記錄檔，並註明發生時間與時區。整機凍結或藍畫面請使用既有記錄，不要為填寫表單再次觸發。
- Argus 提示硬體尚未支援時，請使用硬體支援範本：在**關於 → 硬體支援**按一下**檢視**，再按一下**複製報告**後貼上，無需附上記錄檔。報告內容與後續流程請見[硬體支援](../../docs/guide/hardware-support.md)（簡體中文），自行撰寫支援程式碼前請閱讀[支援新硬體](../../docs/development/hardware-support.md)（簡體中文）。
- 安全性漏洞請勿公開提交，請依[安全政策](../SECURITY.md)（簡體中文）私下回報。

## 貢獻翻譯

Argus 已達到 15 種內建介面語言的上限。如要新增語言，請將譯文製作成 `.argusplugin` 檔案，在 [Language Plugins 討論區](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins)分享。發布與更新方式請參閱[中英文置頂指南](https://github.com/Ray-lea/Argus/discussions/913)。

如要改善現有語言的譯文，可使用**翻譯問題**範本提交 Issue，或直接提交修改 `locales/` 的提取要求。

## 提取要求

- 較大的變更（新功能、架構調整、新增相依套件）請先對照[不在計畫內的需求](../../docs/not-planned.md)（簡體中文），再開啟 Issue 討論方向。
- 一個提取要求只處理一件事。
- 需要系統管理員權限或核心驅動程式才能實作的功能，請先在 Issue 中說明必要性與安全邊界。

> [!IMPORTANT]
> 涉及前端介面的提取要求須充分驗證並附上螢幕擷取畫面與錄影，較大規模的介面改版尤其需要完整提供。所有介面設計須符合現代 UI 標準，並與既有的應用程式內設計保持一致，原則見[設計原則](../../docs/design/README.md)（簡體中文）。不接受品質欠佳的前端設計貢獻，未達上述要求的提取要求將直接關閉。

### PR 說明

- 依 [PR 範本](../pull_request_template.md)填寫變更概述、原因、思路、明細、影響與驗證；參考資料、新增功能與最佳化概述依需求填寫。正文可使用中文或英文，簡單變更保持簡短。
- 新功能說明入口、使用步驟、預設狀態、作用範圍與操作結果，包含無資料、操作不可用或已達目標狀態的情況。涉及設定、歷史格式、IPC 或權限時說明相容性與升級影響；相依其他 PR 時列出合併順序，並提供獨立變更的比較連結。
- UI 變更必須附上變更後實際執行介面的螢幕擷取畫面，包含版面配置、樣式、文案、互動與顯示行為修正。既有介面調整建議附上變更前對照；互動、動畫、捲動變更或較大規模的介面改版須一併附上錄影或連續影格。圖片應上傳或嵌入 PR 正文，並說明頁面狀態、語言、佈景主題、視窗大小與縮放比例；使用模擬資料時請註明。擷取畫面僅包含相關視窗或區域，方法見[截圖與錄製](../../docs/development/gpui/verification.md#截图与录制)（簡體中文）。
- 驗證記錄包含提交或建置版本、環境、資料來源、操作步驟或命令、預期與實際結果，以及未涵蓋的情境與原因。主分支既有失敗須附上基線提交及相同環境、相同命令的對照結果。後續變更影響行為時，同步更新說明、擷取畫面與相關驗證結果。

### 開發環境

環境需求、常用命令與驗證方法見[開發指南](../../docs/development/README.md)（簡體中文），程式碼結構見[架構](../../docs/architecture/README.md)（簡體中文）。

### 提交前檢查

- 依影響範圍完成本機驗證：文件依[文件規範](../../docs/development/docs-style.md)（簡體中文）撰寫，執行 `pnpm docs:lint` 並核對差異與事實；註解核對差異與事實；文案檢查格式並執行 `pnpm i18n`；Rust 與指令碼變更執行相關測試及必要的編譯檢查；UI 變更核對實際畫面與互動。
- 正式發布前，或公用介面、資料格式、相依套件、建置鏈等廣泛變更難以透過局部驗證涵蓋時，執行完整的 `start.bat check`：Biome、文件檢查、文案檢查、產生程式碼檢查、指令碼測試、rustfmt、Clippy（`-D warnings`）與 Rust 測試。PR 的 GitHub Actions 仍會執行完整檢查，並額外檢查提交訊息、相依套件漏洞與第三方授權聲明。
- 取樣、繪製、動畫、快取或排程等影響持續開銷的變更，依[效能基線與測量](../../docs/development/performance.md)（簡體中文）提供對照資料與測量條件；靜態排版與文案變更核對相關畫面。卡頓與效能退化一律視為缺陷處理。
- 行為發生變化（快速鍵、設定項目、預設值、模組職責）時，同步更新相關文件與受影響的官網示範。相依套件變動後執行 `node scripts/notices.mjs` 並提交更新後的 `THIRD-PARTY-NOTICES.txt`。

### 提交訊息

提交訊息與提取要求標題皆須遵循 [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/)，格式為 `<type>(<scope>): <描述>`。提取要求中會自動檢查；本機可執行：

```bash
pnpm commitlint origin/main..HEAD
```

可用的 type、scope 與範例見[提交與發布](../../docs/development/release.md#提交信息)（簡體中文）。

### 程式碼約定

- 介面文案使用中文書面語，新增或修改文案須同步全部支援的語言，並遵循[多語言說明與術語表](../../docs/development/i18n.md)（簡體中文）；程式碼註解使用英文。
- 擷取層僅使用 NT 原生介面與 Win32 API，不引入 WMI；在標準使用者權限下必須可正常運作。
- 文字檔使用 LF 換行，`.bat` 檔案使用 CRLF。

## AI 輔助貢獻

使用 AI 輔助編寫的 Issue 與提取要求，須在正文中註明 AI 輔助編寫，並寫明所使用的模型型號與版本。無論是正文整理或程式碼與文件編寫，均須寫出具體的模型名稱與版本號，不要僅標註「AI」或工具名稱。

僅由 AI 生成、缺乏上下文、未經人工核對或未清晰說明具體情況的 Issue 將直接關閉。

## 授權條款

提交至本儲存庫的貢獻，依與專案相同的 [GNU Affero General Public License 第 3 版或任何更高版本](../../LICENSE)（AGPL-3.0-or-later）授權。
