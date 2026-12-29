# 更新記錄

[简体中文](zh-CN.md) · **繁體中文** · [English](en-US.md) · [Español](es-ES.md) · [Deutsch](de-DE.md) · [日本語](ja-JP.md) · [한국어](ko-KR.md) · [Français](fr-FR.md) · [Русский](ru-RU.md) · [Türkçe](tr-TR.md) · [Português (Brasil)](pt-BR.md) · [Italiano](it-IT.md) · [עברית](he-IL.md) · [Українська](uk-UA.md) · [العربية](ar-SA.md)

Argus 各版本的使用者可見變更。版本編號遵循[語意化版本](https://semver.org/lang/zh-TW/)。本檔案譯自[簡體中文更新記錄](zh-CN.md)，與原文逐項對應。

## [0.10.1](https://github.com/Ray-lea/Argus/compare/v0.10.0...v0.10.1) - 2026-12-29

v0.10.1 可以直接在預覽上編排桌面監控和工作列監控：拖曳讀數自由分組，單獨變更圖形、色彩與間距，並儲存自己的樣式。更多處理器、主機板、記憶體和固態硬碟可檢視風扇轉速、溫度、時序與健康讀數。

本版修正了首次啟動引導的下拉式清單無法選擇、通知被對話方塊擋住，以及部分電腦無法安裝或解除安裝特殊權限服務的問題。檢視新增的硬體讀數前，請先閱讀「升級提示」。

### 新功能

- **在預覽上編輯監控**：在監控編輯視窗中按一下預覽裡的讀數，即可改名、調整順序或移除。設定分為六頁，可用上方的索引標籤直接切換。「復原」和「取消復原」（Ctrl+Z、Ctrl+Y）可收回或還原最近 60 步變更，「常用組合」可一次換成一組讀數。
- **讀數分組**：拖曳讀數可將其放入其他組或單獨成組，不同裝置的讀數也可同組。磁碟的讀寫與網路的收發可拆成兩項，分別排序。在「順序與分組」頁按一下「依裝置」或「依用途」，可重新排列全部讀數。
- **圖形、色彩與我的樣式**：圖形、背景、對齊與色彩可以單獨變更，也可以只為一組或一項讀數設定。桌面監控的磚格新增「側邊曲線」和「圓環」。調整後的外觀可存為「我的樣式」，兩個監控各最多 12 個。（[#1056](https://github.com/Ray-lea/Argus/issues/1056)）
- **字型與數值格式**：桌面監控也可更換字型與數值格式。兩個監控的數值格式均新增「等寬」，以三位有效數字顯示速率，減少寬度變化。
- **間距與分隔**：兩個監控的間距均可選擇「緊湊」、「標準」或「寬鬆」，也可逐項調整。工作列監控的組之間可顯示細線或圓點。（[#986](https://github.com/Ray-lea/Argus/issues/986)、[#993](https://github.com/Ray-lea/Argus/issues/993)、[#1074](https://github.com/Ray-lea/Argus/issues/1074)）
- **監控名稱**：清空名稱後，監控上不再顯示該名稱，按一下「還原預設」可改回。工作列監控中，網路的接收與傳送、磁碟的讀取與寫入可分別命名。（[#1054](https://github.com/Ray-lea/Argus/issues/1054)）
- **回報讀數異常**：某項硬體讀數有誤或缺少時，在「關於 → 硬體支援」中按一下「回報讀數異常」，可為該項讀數產生報告。硬體支援報告可選擇「主要問題」，按一下「複製並開啟表單」即可前往 GitHub 貼上提交。

### 裝置支援

- **雙路 Xeon**：Xeon E5-2600 v3、v4 和 Gold 6242R 等雙路平台可依插槽檢視封裝溫度和每核讀數，還可檢視兩顆處理器的合計封裝功耗。（[#953](https://github.com/Ray-lea/Argus/issues/953)、[#1003](https://github.com/Ray-lea/Argus/issues/1003)、[#1120](https://github.com/Ray-lea/Argus/issues/1120)）
- **Ryzen 行動處理器**：部分 Ryzen 7045HX、8040HX 系列處理器可檢視功耗限制、供電、記憶體頻率，以及每核溫度、功耗和 C 狀態駐留率。（[#1023](https://github.com/Ray-lea/Argus/issues/1023)、[#1033](https://github.com/Ray-lea/Argus/issues/1033)、[#1077](https://github.com/Ray-lea/Argus/issues/1077)、[#1086](https://github.com/Ray-lea/Argus/issues/1086)）
- **Ryzen AI 9 HX 470**：部分韌體支援檢視 PPT、TDC、EDC 的上限和使用率。PPT 目前值與同期封裝功耗相符時，才顯示該值及使用率。（[#1073](https://github.com/Ray-lea/Argus/issues/1073)）
- **記憶體時序**：Ryzen 7 6800HS 和 Ryzen AI 9 HX 370 可檢視 LPDDR5 即時時序，Core i7-8550U、i7-10710U 等行動處理器可檢視 LPDDR3 即時時序。（[#1037](https://github.com/Ray-lea/Argus/issues/1037)、[#1045](https://github.com/Ray-lea/Argus/issues/1045)、[#1052](https://github.com/Ray-lea/Argus/issues/1052)、[#1062](https://github.com/Ray-lea/Argus/issues/1062)、[#1113](https://github.com/Ray-lea/Argus/issues/1113)）
- **微星主機板風扇**：使用 NCT6687D、NCT6687D-R 晶片的部分微星主機板可檢視風扇轉速，依韌體啟用的通道讀取，最多 16 路。（[#866](https://github.com/Ray-lea/Argus/issues/866)、[#976](https://github.com/Ray-lea/Argus/issues/976)）
- **其他主機板風扇**：使用 NCT6701D、IT8613E、IT8638E、IT8689E 或 IT8696E 晶片的主機板可檢視風扇轉速，風扇依硬體通道編號顯示。（[#1015](https://github.com/Ray-lea/Argus/issues/1015)、[#1017](https://github.com/Ray-lea/Argus/issues/1017)、[#1018](https://github.com/Ray-lea/Argus/issues/1018)、[#1022](https://github.com/Ray-lea/Argus/issues/1022)、[#1052](https://github.com/Ray-lea/Argus/issues/1052)）
- **三星和 SanDisk 固態硬碟**：三星 PM851a mSATA 1 TB，以及部分 SanDisk SSD PLUS 240 GB、Ultra Plus 128 GB 和 CloudSpeed Gen II 可檢視剩餘壽命和累計讀寫量。（[#979](https://github.com/Ray-lea/Argus/issues/979)、[#1010](https://github.com/Ray-lea/Argus/issues/1010)、[#1064](https://github.com/Ray-lea/Argus/issues/1064)、[#1093](https://github.com/Ray-lea/Argus/issues/1093)）
- **慧榮主控固態硬碟**：金泰克 tigo SSD 120GB、ROMSIA A400128G 及部分標為「SSD 1TB」或「SATA SSD」的硬碟可檢視剩餘壽命和累計讀寫量，具體讀數取決於韌體版本。（[#974](https://github.com/Ray-lea/Argus/issues/974)、[#1007](https://github.com/Ray-lea/Argus/issues/1007)、[#1020](https://github.com/Ray-lea/Argus/issues/1020)、[#1094](https://github.com/Ray-lea/Argus/issues/1094)）
- **其他 SATA 固態硬碟**：致態 SC001 XT 2 TB、HPE MK0800GCTZB、群聯 SSO512GTLC9-SBC-4 和長城 GW500 240GB 的部分韌體可檢視剩餘壽命、溫度和通電時間。群聯這款硬碟還可檢視累計寫入量，長城這款硬碟還可檢視累計讀寫量。（[#1063](https://github.com/Ray-lea/Argus/issues/1063)、[#1099](https://github.com/Ray-lea/Argus/issues/1099)、[#1100](https://github.com/Ray-lea/Argus/issues/1100)、[#1121](https://github.com/Ray-lea/Argus/issues/1121)）

### 修正

- **下拉式清單**：首次啟動引導和「執行新工作」中的下拉式清單可正常展開和選擇。（[@purusfons](https://github.com/purusfons) [#1006](https://github.com/Ray-lea/Argus/pull/1006)、[#1025](https://github.com/Ray-lea/Argus/issues/1025)）
- **通知**：對話方塊開啟時，通知顯示在對話方塊上方，通知中的按鈕可正常按下。（[@BassemZouari](https://github.com/BassemZouari) [#1026](https://github.com/Ray-lea/Argus/pull/1026)、[#1024](https://github.com/Ray-lea/Argus/issues/1024)）
- **清單按鍵**：按一下處理程序、服務、啟動或連線頁的一列後，方向鍵、Home、End 和翻頁鍵不再失靈，也不再誤摺疊分類。（[@qetqet910](https://github.com/qetqet910) [#1083](https://github.com/Ray-lea/Argus/pull/1083)、[#995](https://github.com/Ray-lea/Argus/issues/995)）
- **特殊權限服務與解除安裝**：曾在 0.5 或更早版本中開啟工作管理員取代的電腦，可正常安裝、更新特殊權限服務和開啟系統管理員啟動。其他程式占用上層資料夾時，解除安裝不再因此失敗。（[#1030](https://github.com/Ray-lea/Argus/issues/1030)）
- **設定檔**：啟動時設定檔無法剖析且備份失敗的情況下，保留原檔案，不再用預設設定覆寫。（[@kiko-love](https://github.com/kiko-love) [#997](https://github.com/Ray-lea/Argus/pull/997)）
- **歷程記錄的磁碟讀寫量**：修正處理程序中途結束時，歷程記錄中的磁碟讀寫量偏高的問題。（[@kiko-love](https://github.com/kiko-love) [#1001](https://github.com/Ray-lea/Argus/pull/1001)）
- **歷程記錄的 NPU 使用率**：較早的歷程記錄合併為每分鐘一筆時，保留 NPU 使用率高的處理程序。同時使用多張顯示卡的處理程序也不再缺少 NPU 使用率。（[@thejesh23](https://github.com/thejesh23) [#1091](https://github.com/Ray-lea/Argus/pull/1091)）
- **啟動頁欄寬**：啟動頁出現水平捲軸後，仍可拖曳分隔線拉寬欄。（[@LDH1103](https://github.com/LDH1103) [#1065](https://github.com/Ray-lea/Argus/pull/1065)、[#1058](https://github.com/Ray-lea/Argus/issues/1058)）
- **連線頁**：同一處理程序在同一端點上有多個連線時，可逐列選取。（[@Plastic-time](https://github.com/Plastic-time) [#888](https://github.com/Ray-lea/Argus/pull/888)）
- **殘留處理程序提醒**：Git 的背景檔案監視器不再被誤報為殘留處理程序。（[@MTamas831](https://github.com/MTamas831) [#1105](https://github.com/Ray-lea/Argus/pull/1105)、[#1080](https://github.com/Ray-lea/Argus/issues/1080)）
- **記憶體磁碟**：效能頁將 Romex 記憶體磁碟的類型顯示為「記憶體磁碟」。（[@Renakoni](https://github.com/Renakoni) [#961](https://github.com/Ray-lea/Argus/pull/961)、[#955](https://github.com/Ray-lea/Argus/issues/955)）
- **俄文介面**：搜尋設定和元件時，輸入 е 也能找到含 ё 的項目。桌面監控中「Выкл.」等縮寫詞的句點不再與單字分開。（[@hayxe1](https://github.com/hayxe1) [#932](https://github.com/Ray-lea/Argus/pull/932)）
- **工作列監控**：同一裝置的相鄰讀數從新的一欄開始，GPU 使用率與溫度等讀數上下對齊，監控的寬度可能隨之變化。「大數字」樣式的名稱在數值上方置中顯示，速率的箭頭緊靠數值，曲線不再超出卡片的圓角。（[@DearVa](https://github.com/DearVa) [#1048](https://github.com/Ray-lea/Argus/pull/1048)）
- **桌面監控**：「矩陣」樣式中，每組首項之後的讀數逐欄靠右對齊。「磚格」中的讀數依編輯視窗中的順序排列，不再把溫度提到最前。對調讀寫或收發的先後後，所有樣式均依新的順序顯示。

### 其他

- **從系統匣開啟**：設定說明補充，按一下工作列監控開啟已隱藏的視窗時，同樣依「從系統匣開啟」選擇頁面。（[@Renakoni](https://github.com/Renakoni) [#963](https://github.com/Ray-lea/Argus/pull/963)、[#690](https://github.com/Ray-lea/Argus/issues/690)）

### 升級提示

- **特殊權限服務**：處理器、主機板與記憶體的新增讀數由特殊權限服務提供，請將其一併更新到本版，並開啟「設定 → 權限 → 核心感測器」。安裝版升級時會更新已安裝的服務。使用免安裝版，或服務未隨安裝版更新時，在「設定 → 權限 → 特殊權限服務」中按一下「更新服務」。
- **監控設定**：升級後沿用原有的樣式、讀數與順序，已開啟的「緊湊版面配置」改為「間距」中的「緊湊」。降級到 0.10.0 或更早版本後，分組、單獨設定與「我的樣式」等新增設定不再生效，在舊版中變更任何設定後都會遺失。

## [0.10.0](https://github.com/Ray-lea/Argus/compare/v0.9.2...v0.10.0) - 2026-12-27

v0.10.0 可在核心圖上為處理程序選擇 CPU 核心，也可透過規則在程式啟動時自動套用。處理程序、服務、啟動與連線頁新增依欄位搜尋。桌面監控新增「磚格」與「矩陣」樣式，工作列監控新增緊湊版面配置，兩種監控都可在獨立視窗中一邊編輯一邊預覽。

本版也支援查看處理程序的 NPU 使用率、試用社群語言外掛程式和續傳更新安裝程式。使用特殊權限服務或從舊版升級時，請先閱讀「破壞性變更」和「升級提示」。

### 破壞性變更

- **舊版升級**：v0.8.0 及之後的版本可直接升級。使用 v0.7.0 或更早版本時，即使收到新版提示，也請先手動下載並執行 [v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2)。使用安裝版時，先安裝並啟動一次 v0.9.2，再升級至本版。
- **特殊權限服務通訊協定**：通訊協定從第 14 版升至第 15 版。服務會同時核對授權帳戶和程式檔案。更新服務前，依賴服務的讀數暫時無法顯示，手動操作與規則依 Argus 本身的權限執行。

### 新功能

- **處理程序分組**：「設定 → 語言與外觀 → 依類型將處理程序分組」新增「一律分組」與「不分組」。在「依應用程式」和「清單」檢視中選擇「一律分組」後，即使依 CPU、記憶體等欄位排序，仍保留「應用程式」「背景處理程序」與「Windows 處理程序」三組，在各組內分別排序。「依應用程式」檢視的表頭和分類標題同時顯示處理程序數與項目數。（[@huxc573](https://github.com/huxc573) [#828](https://github.com/Ray-lea/Argus/pull/828)、[#437](https://github.com/Ray-lea/Argus/issues/437)）
- **依欄位搜尋**：處理程序、服務、啟動與連線頁的搜尋方塊會自動完成欄位名稱與可選值。用空格組合條件，用 `|` 匹配任一組條件。例如，在處理程序頁輸入 `user:system name:svchost`，可查看以 SYSTEM 帳戶執行的 svchost 處理程序。（[@kkkklooooo](https://github.com/kkkklooooo) [#862](https://github.com/Ray-lea/Argus/pull/862)）
- **處理程序資料欄與資源值**：在「選取資料欄」中可顯示「使用者名稱」「CPU 核心」及合計讀寫速率的「磁碟」欄。以滑鼠右鍵按一下欄標題，開啟「資源值」，可為各項資源分別選擇「百分比」或「數值」。（[#282](https://github.com/Ray-lea/Argus/issues/282)、[#286](https://github.com/Ray-lea/Argus/issues/286)）
- **複製處理程序資訊**：在處理程序詳細資料面板頂端，可選取並複製視窗標題、處理程序名稱與公司名稱。（[@Xiasts](https://github.com/Xiasts) [#923](https://github.com/Ray-lea/Argus/pull/923)、[#892](https://github.com/Ray-lea/Argus/issues/892)）
- **取消選取**：在服務、啟動、連線和歷程記錄頁，再按一下已選取的列即可取消選取。
- **CPU 核心與處理程序規則**：在處理程序快顯功能表的「優先順序與核心」中，可在核心圖上逐一選取邏輯處理器，以 CPU 集合指定優先使用的核心，或以 CPU 同質性限制可用核心。「更多動作 → 處理程序規則」會開啟獨立視窗，可在程式啟動時自動設定核心、I/O 優先順序與記憶體優先順序。
- **本機回送流量**：處理程序的網路速率不再計入本機程式之間的通訊。在「選取資料欄」中勾選「本機回送」即可單獨查看這部分流量。
- **NPU 使用率**：處理程序頁可查看各處理程序的 NPU 使用率與最忙碌的 NPU 引擎。歷程記錄頁可回顧 NPU 使用率，桌面監控和工作列監控也可新增這項讀數。
- **導覽列與概覽列**：側邊導覽列可以拖得更窄，繼續拖曳邊緣可收合為圖示，再向外拖曳可重新展開。拖曳處理程序概覽列下緣可調整高度或隱藏。按一下狀態列中的讀數可查看對應的資源詳細資料。
- **監控編輯視窗**：在「元件」頁編輯桌面監控或工作列監控時，預覽固定在獨立視窗上方。可逐一拖曳磁碟調整順序，也可關閉游標停留時彈出的讀數卡片。
- **桌面監控與工作列監控**：桌面監控新增「磚格」和「矩陣」樣式，可調整寬度、縮放與背景不透明度，並為裝置和讀數命名。工作列監控的「外觀 → 配置」新增「緊湊版面配置」，可縮小間距和內距，保留原有字型大小。
- **系統匣圖示**：在首次啟動引導或「元件 → 系統匣 → 顯示指標」中，除了 CPU 還可選擇記憶體、GPU、顯示記憶體、磁碟活動時間或 NPU。選擇「走勢」「佔比」「數字」或「奔跑」後，圖示會隨所選指標變化。
- **分頁檔用量**：效能頁的記憶體檢視在「已認可」下方顯示分頁檔用量。游標停在「已認可」上時，可查看認可上限的組成與尖峰值。（[@kamilmirza](https://github.com/kamilmirza) [#613](https://github.com/Ray-lea/Argus/pull/613)、[#594](https://github.com/Ray-lea/Argus/issues/594)）
- **多核心檢視**：以滑鼠右鍵按一下 CPU 圖表，取消勾選「顯示各核心指標」，可隱藏各邏輯處理器的編號、頻率與使用率。修正首次開啟多核心檢視時圖表過窄的問題。（[#890](https://github.com/Ray-lea/Argus/issues/890)）
- **硬體支援**：部分處理器、主機板、記憶體、固態硬碟與 USB 硬碟外接盒缺少讀數時，可在對應位置查看原因並產生支援報告。更多 SATA 固態硬碟可顯示剩餘壽命與累計讀寫量。（[#622](https://github.com/Ray-lea/Argus/issues/622)、[#739](https://github.com/Ray-lea/Argus/issues/739)）
- **義大利文與語言外掛程式**：介面、安裝程式和更新記錄新增義大利文。在「設定 → 語言與外觀 → 語言外掛程式」中可新增社群提供的 `.argusplugin` 檔案，試用新語言或取代內建譯文。15 秒內未按一下「保留」時自動恢復原來的語言。（[@Andreito08](https://github.com/Andreito08) [#650](https://github.com/Ray-lea/Argus/pull/650)、[#519](https://github.com/Ray-lea/Argus/issues/519)）
- **AI 存取**：唯讀 MCP 新增 `get_process_history` 工具，可查詢單一處理程序在一段時間內的 CPU、記憶體、磁碟、網路、GPU 與 NPU 讀數。（[@santoshtanugula](https://github.com/santoshtanugula) [#845](https://github.com/Ray-lea/Argus/pull/845)、[#773](https://github.com/Ray-lea/Argus/issues/773)）
- **更新下載**：「設定 → 更新 → 下載線路」預設自動選擇線路，也可選擇「僅使用官方鏡像」。安裝程式下載中斷後，重新檢查更新即可續傳。每次安裝前同時驗證 Minisign 與 ML-DSA-65 兩份簽章。
- **官方來源**：首次啟動引導的第一步說明 Argus 開源免費，並列出 argustask.com 與 GitHub 儲存庫兩處官方下載來源。「關於」頁的 QQ 群入口改用新群。

### 效能

- **歷程記錄頁與記憶體用量**：連續縮放歷程曲線時更流暢，切換頁面後會釋放閒置記憶體。開發組建的 90 分鐘混合使用比較中，私人工作集的中位數從 96.5 MiB 降至 88.8 MiB。
- **程式體積**：x64 免安裝版的程式檔案從 63.7 MB 減至約 42.7 MB，安裝檔從 16.0 MB 減至約 13.8 MB，主要來自修正 0.9.0 起程式體積的異常增長。

### 修正

- **依應用程式分組**：修正保留隱藏主視窗的獨立程式被併入啟動器的問題，並修正封裝應用程式與終端機處理程序的分組。WebView2 等輔助處理程序仍隨所屬應用程式顯示。（[@YrFnS](https://github.com/YrFnS) [#904](https://github.com/Ray-lea/Argus/pull/904)、[#875](https://github.com/Ray-lea/Argus/issues/875)、[#840](https://github.com/Ray-lea/Argus/issues/840)、[#909](https://github.com/Ray-lea/Argus/issues/909)）
- **延伸選取處理程序**：最後一組收合時，按 Shift+↓ 延伸選取會停在最後一個可見項目，避免誤選整份清單。（[@hayxe1](https://github.com/hayxe1) [#934](https://github.com/Ray-lea/Argus/pull/934)）
- **文字與圖示**：修正局部重新整理後靜止的文字與圖示逐漸模糊的問題，補齊應用程式和服務主機圖示。（[#842](https://github.com/Ray-lea/Argus/issues/842)）
- **詳細資料窗格與動畫**：選取、切換或取消選取處理程序時，詳細資料窗格在原位淡入淡出，清單不再左右移動或留下空白。按兩下分隔列時平滑恢復窗格寬度和 GPU 圖表比例，切換到歷程記錄頁後曲線不再跳動。
- **效能頁與表格**：效能頁中過長的裝置名稱自動換行，窄視窗中的 CPU 詳細資料表格可橫向捲動。提高表格主要文字的對比度。在阿拉伯文和希伯來文介面中，儲存格內容與表頭對齊到同一側。
- **鎖定螢幕與遠端桌面**：桌面視窗管理員結束期間不再持續流失控制代碼。鎖定或關閉螢幕時暫停繪製，遠端桌面工作階段在本機螢幕關閉後仍可繼續取樣。（[@SuzumiyaHaruhi719](https://github.com/SuzumiyaHaruhi719) [#825](https://github.com/Ray-lea/Argus/pull/825)、[#674](https://github.com/Ray-lea/Argus/issues/674)、[#786](https://github.com/Ray-lea/Argus/issues/786)）
- **工作管理員與檔案總管**：從工作管理員入口可直接喚醒常駐的 Argus。重新啟動檔案總管時，等工作列就緒後再提示成功。（[#929](https://github.com/Ray-lea/Argus/issues/929)）
- **桌面監控**：修正變更解析度或縮放比例後桌面監控顯示不全的問題。磁碟讀寫與網路收發讀數的位置保持固定，不再隨速率變化移動。（[#846](https://github.com/Ray-lea/Argus/issues/846)）
- **工作列監控**：檔案總管沒有回應時重新開啟監控，監控不再缺失或狀態錯亂。讀數卡片不再隨應用程式數量變化而移動。「膠囊」和「大數字」樣式的數值改為靠右對齊。
- **系統匣與快速面板**：「從系統匣開啟」設為「開啟預設頁面」時，從快速面板、讀數卡片或監控選單開啟的頁面不再被預設頁面覆蓋。快速面板完整顯示已用記憶體和記憶體總量。
- **處理程序網路流量**：持續遺失網路事件且沒有流量讀數時自動重試，多個系統管理員工作階段不再互相中斷取樣。以系統管理員身分執行時，歷程記錄頁會說明事件追蹤名額不足的情況。（[@Renakoni](https://github.com/Renakoni) [#907](https://github.com/Ray-lea/Argus/pull/907)、[#867](https://github.com/Ray-lea/Argus/issues/867)）
- **歷程記錄**：關閉螢幕期間暫停取樣的時段標示為「無記錄」。修正日光節約時間切換當天輸入的時間相差一小時的問題。（[@Renakoni](https://github.com/Renakoni) [#910](https://github.com/Ray-lea/Argus/pull/910)、[#870](https://github.com/Ray-lea/Argus/issues/870)）
- **歷程記錄頁處理程序清單**：游標停在即時處理程序清單上時暫停排序，方便選取目標處理程序。（[@santoshtanugula](https://github.com/santoshtanugula) [#830](https://github.com/Ray-lea/Argus/pull/830)、[#816](https://github.com/Ray-lea/Argus/issues/816)）
- **CPU 頻率**：修正啟用 Hyper-V 或 VBS 的 x64 電腦上頻率的換算偏差，以及背景重新整理間隔較長時各核心讀數缺失的問題。
- **顯示卡與 NPU**：修正部分 AMD NPU 缺少讀數和部分 Radeon PRO W 顯示卡型號顯示不全的問題。顯示卡風扇停轉時顯示 0 RPM。（[@luoshuijs](https://github.com/luoshuijs) [#811](https://github.com/Ray-lea/Argus/pull/811)、[#752](https://github.com/Ray-lea/Argus/issues/752)、[#524](https://github.com/Ray-lea/Argus/issues/524)、[@Kiwi0-0iwiK](https://github.com/Kiwi0-0iwiK) [#798](https://github.com/Ray-lea/Argus/pull/798)、[#797](https://github.com/Ray-lea/Argus/issues/797)）
- **NVIDIA 驅動程式**：使用 32.0.15.6624 版驅動程式時，略過可能在喚醒時造成當機的 NVML 查詢。更新驅動程式並重新啟動 Argus 後，可恢復板卡功耗等讀數。（[#765](https://github.com/Ray-lea/Argus/issues/765)）
- **硬碟壽命與感測器**：修正部分韌體版本的 ADATA SU650 剩餘壽命讀數，以及 12 種 AMD SMU 感測器表格的讀取範圍。（[@YrFnS](https://github.com/YrFnS) [#694](https://github.com/Ray-lea/Argus/pull/694)、[#666](https://github.com/Ray-lea/Argus/issues/666)）
- **啟動項目**：過長的啟動命令不再妨礙後續項目顯示。目標程式已不存在時，仍保留包含檔名的完整路徑。（[@clemensjl](https://github.com/clemensjl) [#770](https://github.com/Ray-lea/Argus/pull/770)、[#760](https://github.com/Ray-lea/Argus/issues/760)）
- **啟動頁與服務頁**：啟動頁依狀態排序時，切換開關後該項目留在原位，指標移開清單後再重新排序。變更服務的啟動類型後，清單不再偶爾顯示舊值。
- **檔案對話方塊與檔案佔用**：修正檔案對話方塊偶爾未顯示、主視窗卻無法操作的問題。結束佔用檔案的處理程序後立即重新檢查檔案。（[#868](https://github.com/Ray-lea/Argus/issues/868)、[#903](https://github.com/Ray-lea/Argus/issues/903)）
- **設定定位**：從處理程序頁或歷程記錄頁開啟指定設定時，自動捲動至目標卡片並醒目提示。（[@Plastic-time](https://github.com/Plastic-time) [#886](https://github.com/Ray-lea/Argus/pull/886)、[#747](https://github.com/Ray-lea/Argus/issues/747)）
- **文字輸入與設定儲存**：取消輸入法組字時恢復原來選取的文字。修正設定檔中的匯出時間無效時匯入會使程式結束，以及設定檔短暫遭佔用時儲存失敗的問題。
- **清理免安裝版**：選擇刪除資料後，結束 Argus 時不再重新建立設定資料夾。
- **應用程式內更新**：切換介面語言後，已下載的安裝檔不再偶爾需要重新下載，更新狀態與實際進度保持一致。移除已失效的加速代理 ghfast.top，原先使用它的設定改用 gh-proxy.com。
- **重新啟動與結束**：重新啟動 Argus 時不再偶爾多等約 20 秒。結束期間開始的磁碟讀取不再被誤認為異常，下次啟動後仍會自動讀取該磁碟。
- **AI 存取的處理程序讀數**：尚未取得的讀數傳回空值。依程式合併處理程序時，僅大小寫不同的非英文名稱不再分成多組。（[@La2o](https://github.com/La2o) [#775](https://github.com/Ray-lea/Argus/pull/775) [#776](https://github.com/Ray-lea/Argus/pull/776)）

### 其他

- **介面框架與編譯工具**：GPUI Kit 元件升級至 1.1.0，Rust 升級至 1.101.0。無需額外操作。
- **Star 提醒**：移除設定中的「Star 提醒」開關。在提醒卡片上選擇「不再提醒」，即可停止提醒。

### 升級提示

- **特殊權限服務**：升級安裝版時會一併更新已安裝的服務。更換免安裝版或服務未隨安裝版更新時，請從本機磁碟執行新版，在「設定 → 權限 → 特殊權限服務」中按一下「更新服務」並完成系統管理員授權。結束仍在執行的舊副本，改用與服務相符的新版。
- **工作列監控位置**：Windows 11 工作列按鈕置中時，監控預設顯示在工作列左側。舊版設定無法區分手動選擇的「系統匣旁」與預設值，升級後也會移到左側。要移回系統匣旁，請在工作列監控編輯視窗的「位置」頁中選擇「系統匣旁」。
- **歷史資料**：升級前記錄的網路流量仍包含本機回送。降級前請備份設定檔與歷程記錄資料夾，舊版可能無法讀取新版寫入的歷程記錄與處理程序觀察記錄。
- **AI 存取**：Argus 與 AI 用戶端所啟動的 `argus.exe --mcp` 之間的通訊協定已更新。升級後如提示版本不一致，請重新啟動 Argus，並確認 AI 用戶端設定中的程式路徑指向正在使用的版本。尚未採集的處理程序讀數現在傳回 `null`，按數值處理結果的指令碼需要相容空值。

## [0.9.2](https://github.com/Ray-lea/Argus/compare/v0.9.1...v0.9.2) - 2026-12-21

v0.9.2 新增處理程序名稱旁的標記、數位簽章驗證、處理程序頁的「分佈」檢視與工作列監控的「雙排曲線」樣式，並改善了滑鼠滾輪與觸控板的捲動手感。本版還降低了部分主機板開啟核心感測器後系統凍結的風險，並修正了多種工作列配置下工作列監控的位置。使用特殊權限服務或 AI 存取時，請先閱讀「升級提示」。

### 新功能

- **處理程序名稱旁的標記**：處理程序頁在名稱後標出「32 位元」、「沒有回應」、「未簽署」與「簽章無效」，並以盾牌標出使用者工作階段中以系統管理員身分執行的非系統處理程序；群組內任一處理程序符合時，整個群組顯示對應標記，指標停留時可查看原因。可在「設定 → 語言與外觀 → 名稱旁的標記」中展開四個開關逐項關閉，預設全部開啟，兩種簽章標記共用「數位簽章」開關。
- **歷程記錄與處理程序觀察中的標記**：歷程記錄頁與處理程序觀察頁也顯示 32 位元與數位簽章標記。查看過去的記錄或觀察的程式未執行時，標記取自 Argus 上次看到同名程式時的狀態。
- **數位簽章驗證**：Argus 在背景離線驗證程式檔案的數位簽章，不查詢憑證撤銷狀態；需要讀取整個檔案時，若處理器忙碌則延後驗證。驗證結果在本機最多快取 30 天。處理程序頁新增可選的「數位簽章」欄，詳細資料窗格的「版本與簽章」一節與 AI 存取的 `get_process` 可查看簽章狀態與經驗證的簽署者。
- **分佈檢視**：處理程序頁新增「分佈」檢視，以矩形面積比較各程式的 CPU 或記憶體使用量，也可左右或上下並列查看兩項。分組、名稱、搜尋與篩選沿用「依應用程式」檢視，較小的區塊合併為「其他」。按一下程式所在的區塊即選取對應的列，指標停留時可查看名稱、數值與處理程序數。（[@Dynesshely](https://github.com/Dynesshely) [#467](https://github.com/Ray-lea/Argus/pull/467)）
- **捲動與觸控板手勢**：連續轉動滾輪時捲動速度更均勻，停止轉動後更快停穩。以觸控板或觸控螢幕滑過處理程序、服務等清單以及設定頁、元件頁與關於頁的兩端時，內容會回彈；歷程記錄圖表支援雙指捏合縮放與左右滑動平移。關閉「介面動畫」後，滾輪與翻頁鍵直接捲動到目標位置，不再滑行。（[#582](https://github.com/Ray-lea/Argus/issues/582)）
- **歷程記錄頁的鍵盤操作**：歷程記錄頁的處理程序表支援以 ↑ ↓ 選取處理程序，按 Enter 與連按兩下效果相同；螢幕閱讀程式可跟隨目前的選取項目。
- **雙排曲線樣式**：工作列監控新增「雙排曲線」樣式：名稱與數值排成兩行，文字後方繪出各項讀數最近 40 次取樣的曲線。曲線隨閾值變色；工作列較矮時依「標籤」樣式顯示，垂直工作列上依「曲線」樣式顯示。（[@Nnnnn-xx](https://github.com/Nnnnn-xx) [#506](https://github.com/Ray-lea/Argus/pull/506)、[#505](https://github.com/Ray-lea/Argus/issues/505)）
- **關閉視窗與背景執行**：「關閉視窗時保留在系統匣」更名為「關閉視窗後繼續在背景執行」，兩種背景重新整理間隔分別註明何時生效。此項關閉且工作列監控或桌面監控正在顯示時，關閉視窗前會先詢問：選擇「繼續執行」會開啟此項並將視窗關閉到背景；勾選「不再詢問」並選擇「仍要結束」後，之後關閉視窗會直接結束。（[#701](https://github.com/Ray-lea/Argus/issues/701)、[#731](https://github.com/Ray-lea/Argus/issues/731)）
- **檢查更新**：關於頁新增「檢查更新」按鈕，發現新版本時直接開啟更新對話方塊。更新對話方塊與更新內容的末尾新增「前往官網查看全部更新記錄」。關閉自動檢查更新後，「有新版本時傳送通知」會變淡，並註明只在按一下「檢查更新」後才提示新版本。（[#729](https://github.com/Ray-lea/Argus/issues/729)）
- **工作管理員入口淡入**：「設定 → 動畫」新增「工作管理員入口淡入」，預設關閉。開啟後，透過 Ctrl+Shift+Esc、工作列右鍵選單等工作管理員入口開啟視窗時也會淡入；此項從屬於「視窗轉場動畫」，後者關閉時隨之收合。
- **免安裝版的系統元件**：免安裝版在啟用特殊權限服務、系統管理員執行、核心感測器或工作管理員取代前會提示相關風險，並提供「改用安裝版」入口。「設定 → 權限」與關於頁新增「移除免安裝版」：按一下「清理系統元件」，可還原 Windows 工作管理員、解除安裝特殊權限服務，並移除目前帳戶的系統管理員執行與開機自啟，只需一次系統管理員授權，還可選擇同時刪除應用程式資料。
- **定時排程工作**：啟動頁新增「觸發程序」欄，除登入與開機時觸發的工作外，還列出依「定時」、「每天」、「每週」或「每月」觸發的非系統排程工作。AI 存取傳回的啟動項目也包含觸發程序。（[@nako-ruru](https://github.com/nako-ruru) [#705](https://github.com/Ray-lea/Argus/pull/705)、[#489](https://github.com/Ray-lea/Argus/issues/489)）
- **處理程序搜尋與欄合計**：處理程序頁的搜尋同時比對完整命令列，便於區分多個 node、python 等同名處理程序；僅由數字組成的關鍵字不比對命令列。「網路接收」與「網路傳送」欄的欄標題顯示全部處理程序的合計。（[@std-external](https://github.com/std-external) [#605](https://github.com/Ray-lea/Argus/pull/605)、[@Kiwi0-0iwiK](https://github.com/Kiwi0-0iwiK) [#734](https://github.com/Ray-lea/Argus/pull/734)、[#603](https://github.com/Ray-lea/Argus/issues/603)、[#733](https://github.com/Ray-lea/Argus/issues/733)）
- **依網路介面卡查詢歷程**：AI 存取的 MCP 工具 `get_history_series` 新增 `adapter` 參數，可依網路介面卡的完整名稱查詢其接收與傳送速率的歷程。多張網路介面卡同名時，可改用 `list_history_metrics` 傳回的指標鍵查詢。（[@Majkey25](https://github.com/Majkey25) [#636](https://github.com/Ray-lea/Argus/pull/636)）
- **一次性操作提示**：詳細資料窗格中「本機規格」上方的操作提示改為一次性提示，按一下關閉按鈕後不再顯示。先前收合過這些提示者，升級後不再顯示。
- **解除安裝時的 PawnIO 說明**：本機裝有 PawnIO 驅動程式時，解除安裝完成頁會說明該驅動程式可能由其他硬體監控軟體共用，未隨 Argus 解除安裝；不再需要時，可在 Windows 的「設定 → 應用程式」中單獨解除安裝。（[#617](https://github.com/Ray-lea/Argus/issues/617)）

### 修正

- **核心感測器的硬體偵測**：調整部分主機板的感測器偵測方式，降低開啟「核心感測器」後系統凍結的風險（已知 Intel X99 平台曾發生）。偵測 ITE Super I/O 晶片時保留其既有的組態模式，Intel X99、X299、W790 等平台不再掃描晶片組匯流排上的記憶體溫度感測器。首次偵測後 3 分鐘內特殊權限服務意外中斷時，同一版本此後會略過該偵測，更新 Argus 或重新安裝服務後再試。
- **現代待命與意外斷電**：現代待命裝置關閉螢幕或系統擱置期間，暫停取樣、核心感測器輪詢、系統匣更新與工作列監控，恢復後重新取樣。隱藏至系統匣啟動後系統當機或斷電時，下次啟動不再誤用軟體轉譯。（[#562](https://github.com/Ray-lea/Argus/issues/562)）
- **Windhawk 與工作列監控**：在 Windows 11 上以 Windhawk 等工具將開始按鈕固定在左側、工作按鈕仍置中時，工作列監控不再因開始按鈕或小工具按鈕的位置而消失。選擇「工作列左側」時，監控優先顯示在兩組按鈕之間，空間不足時改放在系統匣旁。（[#656](https://github.com/Ray-lea/Argus/issues/656)）
- **工作列監控的位置**：修正部分 Windows 11 系統上監控與系統匣間距過大、無法朝系統匣方向調整位置的問題。在 Windows 10 上，次要顯示器工作列上的監控緊貼時鐘，監控也不再與停駐在工作列上的語言列重疊。在傳統工作列上與 TrafficMonitor 等程式同時使用時，反覆開關監控不再使雙方逐次左移。（[#655](https://github.com/Ray-lea/Argus/issues/655)、[#672](https://github.com/Ray-lea/Argus/issues/672)、[#673](https://github.com/Ray-lea/Argus/issues/673)、[#708](https://github.com/Ray-lea/Argus/issues/708)）
- **工作列監控的讀數**：在系統匣中執行時，記憶體溫度不再在讀數與「不支援」之間來回切換；讀不到記憶體溫度時，依記憶體感測器本身的狀態顯示「不支援」、「無法使用」或「—」。指標停在 GPU 記憶體讀數上時，開啟依 GPU 記憶體排列的卡片。拔除外接顯示卡盒後殘留的 GPU 讀數可在元件頁取消，磁碟與網路介面卡同樣適用。（[#698](https://github.com/Ray-lea/Argus/issues/698)、[#703](https://github.com/Ray-lea/Argus/issues/703)）
- **匯流排爭用時的溫度**：其他監控軟體短暫佔用匯流排時，記憶體溫度沿用 10 秒內的上次有效讀數，不再消失；在系統匣中執行或視窗最小化期間，AMD 處理器溫度單次讀取失敗時也沿用上次有效讀數。背景重新整理間隔為 30 秒時，特殊權限服務不再每次都重新載入模組並掃描記憶體匯流排。（[@JustGripex](https://github.com/JustGripex) [#652](https://github.com/Ray-lea/Argus/pull/652)）
- **磁碟讀數**：使用 Windows 內建 NVMe 驅動程式的 Kingston KC3000 等固態硬碟拒絕溫度查詢時，改從健康記錄讀取溫度，也不再因反覆查詢而在磁碟內的錯誤記錄中增加項目。SMART 資料修訂版本為 0 且總和檢查碼正確的 SATA 硬碟也能顯示屬性表與溫度，iSCSI 磁碟顯示正確的介面與類型。（[@ashishdhillon](https://github.com/ashishdhillon) [#689](https://github.com/Ray-lea/Argus/pull/689)、[@0x8A63F77D](https://github.com/0x8A63F77D) [#518](https://github.com/Ray-lea/Argus/pull/518)、[#627](https://github.com/Ray-lea/Argus/issues/627)、[#738](https://github.com/Ray-lea/Argus/issues/738)）
- **CPU 與 GPU 讀數**：顯示器關閉或透過遠端桌面連線時，AMD 顯示卡恢復顯示板卡功耗等廠商讀數。部分 GeForce 顯示卡的「限頻時長」不再隨執行時間無限增長。開啟核心感測器後，Intel 混合架構處理器閒置時的效率核心頻率不再偏高。（[#436](https://github.com/Ray-lea/Argus/issues/436)、[#681](https://github.com/Ray-lea/Argus/issues/681)）
- **依應用程式檢視與名稱排序**：「依應用程式」檢視對齊 Windows 11 26H2 的工作管理員，將沒有獨立工作列視窗、名稱不同的輔助處理程序併入所屬程式，部分未封裝的程式顯示開始功能表中的名稱。名稱排序改用 Windows 的規則：拉丁字母排在漢字之前，簡體中文依拼音排序。開啟「隱藏系統處理程序」後，Registry 與 Memory Compression 也一併隱藏。（[@Kiwi0-0iwiK](https://github.com/Kiwi0-0iwiK) [#737](https://github.com/Ray-lea/Argus/pull/737)、[#420](https://github.com/Ray-lea/Argus/issues/420)、[#736](https://github.com/Ray-lea/Argus/issues/736)）
- **處理程序清單的顯示**：處理程序清單的固定群組標題、群組色標與群組名稱不再錯位或延遲。指標從清單快速移出視窗後，「游標停留時暫停排序」隨即結束。展開列或開始捲動時，畫面上不再閃現切換前的列與側邊欄畫面。（[#728](https://github.com/Ray-lea/Argus/issues/728)）
- **選取樣式與螢幕閱讀程式**：清單的選取列改用淡強調色底色與列首直條，開關、分段標籤與讀數列中的狀態標記也更醒目。以螢幕閱讀程式瀏覽處理程序等清單時，會朗讀每列的名稱以及各欄的欄名與讀數。（[#713](https://github.com/Ray-lea/Argus/issues/713)）
- **Mica 視窗的文字**：Mica 視窗的文字依系統設定使用 ClearType，筆畫邊緣不再模糊。曲線上方的文字仍使用灰階反鋸齒。
- **視窗圖示、焦點與檔案對話方塊**：Windows 11 26H2 的工作列按鈕不再顯示空白圖示。開啟系統管理員執行後直接開啟 Argus 時，新視窗可取得前景焦點。主視窗最大化時，檔案對話方塊不再被遮住；選擇歷程記錄位置的對話方塊顯示正確的標題。（[@anganing](https://github.com/anganing) [#664](https://github.com/Ray-lea/Argus/pull/664)、[@dddd-zdf](https://github.com/dddd-zdf) [#742](https://github.com/Ray-lea/Argus/pull/742)、[#142](https://github.com/Ray-lea/Argus/issues/142)、[#637](https://github.com/Ray-lea/Argus/issues/637)、[#658](https://github.com/Ray-lea/Argus/issues/658)）
- **更新與安裝**：本機沒有安裝版時，透過工作管理員取代入口開啟的免安裝版只提供新版下載入口，不再另外安裝一份安裝版。從本版再次更新時，會自動重新連線的 AI 用戶端不再佔用正在替換的 `argus.exe`。安裝程式可關閉以短檔名啟動的 Argus，不再反覆提示程式檔案被佔用。（[#685](https://github.com/Ray-lea/Argus/issues/685)、[#699](https://github.com/Ray-lea/Argus/issues/699)）
- **首次使用時的更新檢查**：完成或略過首次啟動導覽之前，Argus 不會自動檢查更新；關閉自動檢查後，切換更新通道也不再連線網路。（[@hippi345](https://github.com/hippi345) [#618](https://github.com/Ray-lea/Argus/pull/618)、[#616](https://github.com/Ray-lea/Argus/issues/616)）
- **設定與提示**：取消勾選閾值後保留已填的數值，重新勾選時恢復。錄製快速鍵時按一下卡片下方的空白處，不再中斷錄製。準備 PawnIO 驅動程式期間仍可按一下「PawnIO 官網」，「修復驅動程式」變暗表示暫時無法使用。（[@kkkklooooo](https://github.com/kkkklooooo) [#465](https://github.com/Ray-lea/Argus/pull/465)）
- **CPU 多核心檢視**：效能頁的多核心檢視不再顯示核心感測器提示列，將高度留給各邏輯處理器的小圖，減少捲動。
- **歷程記錄的分鐘合併**：缺少處理程序明細檔案的歷程日檔案也能依分鐘合併。因記錄損毀而無法合併的檔案，在檔案未變更且 Argus 未重新啟動時，不再每小時重複嘗試。
- **巴西葡萄牙文譯文**：潤飾巴西葡萄牙文介面譯文。（[@letsukki](https://github.com/letsukki) [#536](https://github.com/Ray-lea/Argus/pull/536)）

### 其他

- **介面框架**：介面框架升級至 GPUI Kit 1.0.0 與官方 GPUI 0.3.0。對話方塊的陰影比先前更深、更寬，無需其他操作。
- **Windows 程式碼簽署**：正式發行的安裝程式與免安裝版帶有 Windows 數位簽章（Authenticode），可在檔案內容的「數位簽章」索引標籤中查看簽署者。

### 升級提示

- **特殊權限服務**：本版的核心感測器偵測、記憶體溫度與 AMD 處理器溫度等修正需要更新特殊權限服務，安裝版升級時會一併更新已安裝的服務。使用免安裝版且已安裝特殊權限服務時，替換程式檔案後直接執行新版 `argus.exe`，再於「設定 → 權限 → 特殊權限服務」中按一下「更新服務」並完成系統管理員授權；這一步也會更新工作管理員取代所用的程式。
- **AI 存取**：Argus 與 AI 用戶端所啟動的 `argus.exe --mcp` 之間的通訊協定已更新。升級後如提示版本不一致，請重新啟動 Argus，並確認 AI 用戶端設定中的程式路徑指向正在使用的版本。

## [0.9.1](https://github.com/Ray-lea/Argus/compare/v0.9.0...v0.9.1) - 2026-12-17

### 修正

- **工作列監控與新版工作列**：較新的 Windows 11 把通知圖示與時鐘放進了工作列按鈕所在的區域。v0.9.0 因此誤判「系統匣旁」沒有空間：按鈕置中時退到「工作列左側」，按鈕靠左或在垂直工作列上時不顯示。現在工作列監控可正常顯示在系統匣旁。（[#639](https://github.com/Ray-lea/Argus/issues/639)、[#640](https://github.com/Ray-lea/Argus/issues/640)、[#641](https://github.com/Ray-lea/Argus/issues/641)）
- **工作列監控時有時無**：嘗試修正 Windows 11 工作列按鈕置中時（例如在次要顯示器上），工作列監控反覆消失又出現、使用截圖工具後消失的問題。開始按鈕的位置改為以實際讀到的按鈕為準。
- **系統管理員執行與免安裝版**：開啟「允許以系統管理員身分執行」後，以一般權限執行另外放置的免安裝版，開啟的是該免安裝版本身，不再轉而開啟已授權的安裝版。需要系統管理員權限時，以系統管理員身分執行它即可。
- **介面偏好儲存**：修正兩次儲存重疊時介面偏好檔案結尾殘留舊內容，此後每次儲存都失敗、偏好回到預設值的問題。這樣損壞的檔案會在下次儲存時自動修復，保留原有偏好與視窗位置，原檔案另存為 `preferences.json.bad`。

## [0.9.0](https://github.com/Ray-lea/Argus/compare/v0.8.0...v0.9.0) - 2026-12-17

v0.9.0 在效能頁新增記憶體與 GPU 詳細資料，可依插槽比較記憶體參數、查看即時記憶體時序與溫度，以及顯示卡感測器、功耗曲線、限頻時長與 PCIe 連結。磁碟詳細資料支援讀取 USB 連線模式與部分 USB 外接盒中 NVMe 硬碟的健康資訊。處理程序頁新增處理程序檢查視窗、混合架構處理器的 CPU 核心（CPU 集）設定、關注的處理程序、瀏覽器子處理程序工作描述，並在「依應用程式」檢視中列出工作列視窗。

本版還支援設定頁與元件頁搜尋、設定檔匯入與匯出、隱藏系統匣圖示、工作列監控偏移與拖曳調整位置、監控字重與自訂配色，新增更多監控讀數與閾值，並加入土耳其文、巴西葡萄牙文、希伯來文、烏克蘭文與阿拉伯文介面（希伯來文與阿拉伯文採用由右至左鏡像配置）。歷程記錄與處理程序觀察改用新的欄式壓縮格式，磁碟與記憶體使用量大幅降低，查詢更快。

使用特殊權限服務或需與舊版共用歷程資料夾時，請先閱讀「升級提示」。各項功能的詳細用法可前往[文件網站](https://argustask.com/docs/)（簡體中文）查看。

### 破壞性變更

- **特殊權限服務通訊協定**：通訊協定由第 13 版升至第 14 版。讀取服務資料及執行特殊權限操作時，雙方須使用相同版本：本版須先更新 0.8.0 及更早版本安裝的特殊權限服務，更新後的服務也不再為舊版 Argus 執行這些要求。
- **歷程記錄與處理程序觀察檔案**：新建的歷程日檔案改用第 5 版格式，依分鐘合併的記錄改用第 6 版格式，處理程序觀察檔案升至第 2 版。本版仍可直接讀取 0.6.0 及之後版本的歷程檔案，並在首次開啟 0.8.0 的處理程序觀察檔案時自動升級；0.8.0 及更早版本無法讀取新版寫入的歷程與觀察檔案。

### 新功能

- **記憶體詳細資料**：效能頁的記憶體檢視新增「詳細資料」切換，依插槽比較容量、「已設定速率」、「最高支援速率」、「Rank 數」、「資料 / 總位元寬度」與「設定電壓」，按一下「全部」可一併查看空插槽。開啟「核心感測器」後，支援的平台還會持續讀取記憶體控制器的「即時記憶體時序」及 DDR4、DDR5 記憶體模組的「記憶體溫度」。
- **GPU 詳細資料**：效能頁的 GPU 檢視新增「詳細資料」切換，持續顯示驅動程式提供的顯示卡感測器、功耗曲線與「PCIe 連結」，涵蓋 AMD 與 Intel 的多點溫度、供電溫度、「顯示記憶體活動率」、「有效頻率」及顯示記憶體讀寫頻寬。NVIDIA 顯示卡支援對照「1 秒平均功耗」與「瞬時功耗」曲線，查看「頻率策略」、「距溫度上限」與本次執行期間各項原因的「限頻時長」，以及 PCIe 目前世代、寬度、收發速率與「重播次數」。
- **USB 與外接磁碟詳細資料**：磁碟詳細資料的「裝置資訊」為 USB 磁碟顯示「USB 連線」的協商速率及 USB 3.2 模式（如 Gen 1、Gen 2、Gen 2×2），連線速率低於裝置規格時提示改用高速連接埠或線材。透過 Thunderbolt 或 USB4 連接的 NVMe 硬碟標示「外部連線」並說明外接盒內的 PCIe 連結。啟用特殊權限服務後，採用 Realtek、JMicron 或 ASMedia 已支援橋接晶片的 USB 外接盒還可讀取 NVMe 硬碟的「NVMe 健康記錄」與「SMART 屬性」。
- **Intel 與主機板感測器**：開啟「核心感測器」後，Skylake 至 Raptor Lake 用戶端 Intel 處理器的 CPU 詳細資料區分「長時功耗限制（PL1）」、「短時功耗限制（PL2）」、「睿頻倍率上限」與「供電溫度告警」等限頻原因，並在主機板感測器中新增「晶片組溫度」。主機板感測器還新增支援讀取 ITE IT8728F 晶片的風扇轉速。（[#232](https://github.com/Ray-lea/Argus/issues/232)）
- **效能頁裝置名稱**：效能頁左側裝置清單預設為全部裝置在標題下顯示名稱，其中 CPU、磁碟、網路介面卡、GPU、NPU 與電池顯示型號，記憶體顯示容量與類型。右鍵選單新增「顯示的裝置名稱」子選單，可依裝置逐項隱藏或恢復顯示。（[#374](https://github.com/Ray-lea/Argus/issues/374)、[#480](https://github.com/Ray-lea/Argus/issues/480)）
- **處理程序檢查**：單一處理程序的右鍵選單「進階 → 處理程序檢查」與「詳細資料窗格」標題區新增檢查入口，可在唯讀視窗中分「控制代碼」、「檔案」、「DLL / 模組」與「執行緒」四個分頁查看系統控制代碼、開啟的磁碟檔案與目錄、已載入模組及執行緒狀態。各分頁支援隨選重新整理、調整欄寬與一鍵複製全部結果。（[@sssooonnnggg](https://github.com/sssooonnnggg) [#388](https://github.com/Ray-lea/Argus/pull/388)）
- **CPU 核心與處理程序選單**：在混合架構處理器上，處理程序右鍵選單的「優先順序與核心」新增「CPU 核心」分頁，可透過 Windows CPU 集為單一處理程序、應用程式群組或多選處理程序指定預設執行於「全部核心」、「僅效能核心」或「僅效率核心」，不修改處理程序可見的親和性遮罩。處理程序、I/O 與記憶體優先順序整合至同一多分頁面板（同質核心處理器上顯示為「優先順序」），「處理程序檢查」、「新增規則」、「建立記憶體傾印檔案」與「偵錯」收納至「進階」子選單。（[@digital-bombyx](https://github.com/digital-bombyx) [#158](https://github.com/Ray-lea/Argus/pull/158)、[#49](https://github.com/Ray-lea/Argus/issues/49)）
- **關注的處理程序與多關鍵字搜尋**：處理程序頁可透過右鍵選單「加入關注」或「更多動作 → 管理關注處理程序…」維護最多 100 項關注程式名單，按一下頁面工具列星形按鈕即可切換「僅顯示關注的處理程序」。處理程序、服務、啟動、連線頁及歷程處理程序表的搜尋框均支援以 `|` 分隔多個關鍵字，同時列出符合任一關鍵字的項目。（[@huacnlee](https://github.com/huacnlee) [#466](https://github.com/Ray-lea/Argus/pull/466)）
- **瀏覽器子處理程序描述**：處理程序清單與詳細資料窗格支援讀取 Windows Work Unit 計數器，為 Microsoft Edge、WebView2 等子處理程序顯示分頁、擴充功能與公用程式名稱，並支援依工作名稱搜尋。未發布此計數器的 Chromium 與 Firefox 系瀏覽器則依命令列參數辨識擴充功能、媒體等子處理程序角色。（[#130](https://github.com/Ray-lea/Argus/issues/130)）
- **應用程式視窗列與類型欄**：「依應用程式」檢視中擁有工作列視窗的應用程式展開後先列出各視窗標題，連按兩下或按右鍵可將視窗移至前景、還原、最小化、最大化、關閉視窗或複製標題；搜尋框同樣比對視窗標題。三種檢視均在應用程式圖示下方以短線標示應用程式，並新增可選的「類型」欄以顯示及排序「應用程式」、「背景處理程序」與「Windows 處理程序」。
- **結束處理程序確認與按鍵操作**：「設定 → 語言與外觀」新增「結束處理程序前確認」開關（預設開啟），關閉後從選單、面板、快速鍵或讀數卡片結束處理程序與處理程序樹時立即執行。主視窗處於作用中狀態且沒有可關閉的選單、搜尋或選取項目時，按 Esc 將視窗最小化至工作列；服務頁清單取得焦點時，按字母或數字鍵可依名稱或中文拼音首字母定位服務。（[#250](https://github.com/Ray-lea/Argus/issues/250)、[#414](https://github.com/Ray-lea/Argus/issues/414)、[#452](https://github.com/Ray-lea/Argus/issues/452)）
- **設定搜尋與群組收合**：設定頁與元件頁左側群組欄頂端新增「搜尋設定」方塊（支援按 Ctrl+F 聚焦），可依群組名稱、標題、說明與常用選項即時篩選卡片。關閉 AI 存取、硬體加速、記錄歷程、監控或隱藏系統匣圖示時，僅在開啟後生效的從屬設定自動收合，搜尋時仍可列出。
- **設定匯入與匯出**：設定頁新增「匯入與匯出」群組，可將變更過的設定、監控與系統匣選項、處理程序規則及欄寬、排序、字型等介面偏好匯出為 `.json` 設定檔，並在其他電腦或重新安裝後透過「匯入並重新啟動」還原。歷程資料夾、登入啟動、權限、AI 存取、轉譯 GPU 及視窗位置等本機專屬項目不匯出，匯入時保留本機現有設定。（[#424](https://github.com/Ray-lea/Argus/issues/424)）
- **隱藏系統匣圖示**：元件頁新增「顯示系統匣圖示」開關（預設開啟），關閉後隱藏系統匣圖示並收合相關設定，背景取樣、歷程記錄與規則繼續執行，新版本改為開啟視窗後提示。已啟用全域快速鍵、工作列監控或桌面監控時直接切換並提示；三者均未啟用時，關閉前會彈出對話方塊確認：關閉視窗後，只能再次啟動 Argus 才能開啟視窗。（[#375](https://github.com/Ray-lea/Argus/issues/375)）
- **工作列監控位置與偏移**：Windows 10 及 StartIsBack、StartAllBack 等傳統工作列現也支援將工作列監控放在「工作列左側」。元件頁新增「偏移」設定（「系統匣旁」與「工作列左側」分別儲存），也可在工作列監控右鍵面板按一下「調整位置」，直接在工作列上拖曳或以方向鍵微調留白，為其他工作列小工具讓位。（[#273](https://github.com/Ray-lea/Argus/issues/273)、[#319](https://github.com/Ray-lea/Argus/issues/319)、[#396](https://github.com/Ray-lea/Argus/issues/396)、[#405](https://github.com/Ray-lea/Argus/issues/405)）
- **監控字重與自訂配色**：元件頁「工作列監控」新增「字重」（可選「標準」或「粗體」）與獨立的「標籤顏色」設定，「標籤顏色」和「數值顏色」均可選「單色」、「彩色」或「自訂」。桌面監控同步新增「數值顏色」自訂選項，兩種監控達到「偏高」或「嚴重」閾值時仍依警示色顯示。（[@starrynight168](https://github.com/starrynight168) [#318](https://github.com/Ray-lea/Argus/pull/318)、[#268](https://github.com/Ray-lea/Argus/issues/268)、[#273](https://github.com/Ray-lea/Argus/issues/273)）
- **監控讀數與顯示記憶體排行**：桌面監控與工作列監控新增「電池功率」（充電為正、放電為負），並在硬體支援時可選「GPU 熱點溫度」、「GPU 記憶體溫度」、「記憶體溫度」與「主機板風扇」；歷程記錄與 AI 存取同步納入這三項溫度讀數。指標停在監控中的 GPU 記憶體讀數或歷程記錄頁的「專用 GPU 記憶體」曲線上時，卡片與提示均依專用 GPU 記憶體列出使用量最高的應用程式。（[@reflyable](https://github.com/reflyable) [#200](https://github.com/Ray-lea/Argus/pull/200)、[#194](https://github.com/Ray-lea/Argus/issues/194)、[#525](https://github.com/Ray-lea/Argus/issues/525)）
- **監控閾值擴充**：「元件 → 閾值」擴充至最多 20 項讀數（依硬體支援顯示），新增 CPU 與 GPU 的時脈和功耗、GPU 風扇轉速與「主機板風扇」、磁碟讀寫速率，以及「記憶體溫度」、「GPU 熱點溫度」和「GPU 記憶體溫度」。時脈、功耗、風扇轉速與磁碟讀寫速率預設不設閾值，「記憶體溫度」預設自 80 °C 起標示為「偏高」，熱點溫度與 GPU 記憶體溫度自 95 °C 起標示為「偏高」。（[@starrynight168](https://github.com/starrynight168) [#314](https://github.com/Ray-lea/Argus/pull/314)）
- **感測器狀態與權限疑難排解**：未開啟核心感測器或讀取失敗時，效能頁、監控與讀數卡片在 CPU 溫度等相依項目處顯示「未開啟」、「無法使用」或「不支援」，並提供「前往開啟」或「前往修復」入口；驅動程式無法使用時，設定頁卡片直接提供「修復驅動程式」按鈕。特殊權限服務、以系統管理員身分執行、核心感測器與工作管理員取代的錯誤訊息下方均新增「查看解決方法」，直達使用指南對應章節。（[#448](https://github.com/Ray-lea/Argus/issues/448)、[#598](https://github.com/Ray-lea/Argus/issues/598)）
- **取代第三方 PawnIO 服務**：其他軟體自行登錄的 PawnIO 服務指向官方安裝目錄之外的驅動程式時，開啟「核心感測器」可經確認取代為官方簽署的 PawnIO 版本並保留原驅動程式檔案，無須手動清理服務登錄。（[#212](https://github.com/Ray-lea/Argus/issues/212)）
- **AI 存取視窗標題**：開啟「允許 AI 用戶端存取」後，MCP 工具 `get_process` 回傳的處理程序資訊新增該處理程序工作列視窗的非空白標題清單，依視窗由前至後的順序排列。處理程序的命令列、執行帳戶、網路連線與硬體序號仍不提供。
- **介面語言與由右至左版面配置**：介面、安裝程式與更新記錄新增土耳其文、巴西葡萄牙文、希伯來文、烏克蘭文與阿拉伯文，支援語言增至 14 種。選擇希伯來文或阿拉伯文時，視窗版面、導覽、表格、捲軸與選單整體依由右至左鏡像排布，圖表時間軸與數值單位保持由左至右顯示。（[@HakanYilmazzz](https://github.com/HakanYilmazzz) [#275](https://github.com/Ray-lea/Argus/pull/275)、[@uddx7](https://github.com/uddx7) [#277](https://github.com/Ray-lea/Argus/pull/277) [#430](https://github.com/Ray-lea/Argus/pull/430)、[@yosef-chai](https://github.com/yosef-chai) [#279](https://github.com/Ray-lea/Argus/pull/279)、[@JustGripex](https://github.com/JustGripex) [#345](https://github.com/Ray-lea/Argus/pull/345)、[@bigvovan](https://github.com/bigvovan) [#370](https://github.com/Ray-lea/Argus/pull/370)、[@Enigma-38](https://github.com/Enigma-38) [#549](https://github.com/Ray-lea/Argus/pull/549)、[#240](https://github.com/Ray-lea/Argus/issues/240)）
- **官方 Discord 社群**：「關於 → 交流與意見反應」新增「官方 Discord 伺服器」，與「QQ 群」和「Telegram 頻道」集中顯示，可一鍵加入或複製邀請連結。

### 效能

- **歷程記錄與處理程序觀察儲存**：歷程記錄與處理程序觀察改用依欄壓縮儲存，並在背景執行緒寫入磁碟。在 1 小時真實取樣對照中，預設範圍的日檔案體積降至約五分之一（612 KB 降至 121 KB），記錄全部作用中處理程序時降至約十六分之一（10.7 MB 降至 0.67 MB），分鐘合併與 1 小時曲線查詢均快約一倍。滿載 131,072 筆記錄的處理程序觀察檔案由 19.9 MB 降至 1.5 MB，記憶體使用量由 35.6 MB 降至 1.7 MB，7 天與 1 小時磁碟查詢分別快約 4.7 倍與 22 倍。
- **背景監控與工作列繪製**：主視窗隱藏且開啟桌面或工作列監控期間，視窗還原前不再逐次重建處理程序清單；發行組建對照中私人工作集降至約 28.6–28.8 MiB（減少約 3.5–5.2 MiB）。工作列監控重複使用文字字形覆蓋率後，四種樣式繪製執行緒的 CPU 週期減少約 68%–90%；硬體加速下開啟工作列監控面板時的本機 GPU 記憶體由 75.0 MiB 降至 51.2 MiB。
- **軟體轉譯與頁面切換**：關閉「硬體加速」時，4K 解析度下將指標停在即時更新的 CPU 曲線上查看，介面 CPU 時間由 5,822 ms/s 降至 896 ms/s（1080p 下減少約 83%，私人工作集增加約 16–25 MiB），畫面播放速率由 56.1 FPS 升至 151.6 FPS。4K 軟體轉譯下連續切換頁面與捲動清單的畫面播放速率也分別提升至 73.3 FPS 與 158 FPS。
- **實色視窗與歷程曲線合成**：在實色背景視窗（含 Windows 10 與 Windows 11 21H2）中，處理程序頁與效能頁的曲線恢復由系統合成器平移；顯示指標提示、選單或圖表讀數時仍維持合成平移，快速組建對照中 CPU 時間減少約 22%–40%，最忙碌 GPU 引擎使用率降至約四分之一。歷程記錄頁即時推進且視窗內存在無記錄區間時，不再每畫面重新合成整個視窗，額外 CPU 時間由約 50–60 ms/s 降至 5–15 ms/s。
- **處理程序取樣與頁面重入**：720 個模擬處理程序的名冊比對中位耗時由 269 微秒降至 90 微秒，處理程序表格每個已排版儲存格的記憶體記錄由 368 位元組縮至 72 位元組（x64）。暫存近期單列文字排版並修正設定頁輪詢比較後，快速組建中再次進入設定頁與元件頁的首畫面耗時分別由約 47 毫秒和 25 毫秒降至 14 毫秒，停留在設定頁時不再每 2 秒整頁重繪。
- **啟動與工作管理員喚起**：啟動時將顯示卡 DirectX 版本查詢延後至首份取樣之後，開發組建對照中首份資料提前約 0.2 秒，並避免喚醒持續休眠的獨立顯示卡。透過工作管理員取代入口冷啟動時，不再等待較慢的計數器完成初始化即可先顯示視窗與已有讀數。（[#309](https://github.com/Ray-lea/Argus/issues/309)）

### 修正

- **啟動、結束與顯示卡相容**：在 Session 0 等非互動式工作階段中啟動或主視窗建立失敗時正常傳回錯誤並結束，不再觸發當機；結束程式時同步銷毀視窗並釋放輸入內容，使用第三方輸入法時不再停在「沒有回應」。偵測到 NVIDIA Smooth Motion（AI 補幀）生效時先在獨立處理程序中測試呈現，失敗或上次啟動於繪製期間異常中斷時自動回退其他顯示卡或暫時使用軟體轉譯，避免空白視窗與閃退。（[#281](https://github.com/Ray-lea/Argus/issues/281)、[#357](https://github.com/Ray-lea/Argus/issues/357)、[#532](https://github.com/Ray-lea/Argus/issues/532)）
- **視窗層級、多顯示器與檔案對話方塊**：修正未開啟置頂顯示時按一下桌面空白處後主視窗消失在桌面後方，以及背景執行時透過 Ctrl+Shift+Esc 或工作列入口喚起視窗後曲線動畫降至約每秒一畫面的問題。主副顯示器縮放比例不同時，在副顯示器上重新開啟主視窗不再逐次縮小；無顯示輸出的顯示卡在最大化與還原視窗時合併緩衝區調整以減少停頓，以系統管理員身分匯出 CSV 或選取檔案期間主視窗保持可操作。（[#288](https://github.com/Ray-lea/Argus/issues/288)、[#323](https://github.com/Ray-lea/Argus/issues/323)、[#402](https://github.com/Ray-lea/Argus/issues/402)、[#496](https://github.com/Ray-lea/Argus/issues/496)、[#588](https://github.com/Ray-lea/Argus/issues/588)）
- **高負載與異常裝置隔離**：磁碟、磁碟區、電池與每處理程序 GPU 計數器查詢移入有界背景執行緒，單一磁碟回應逾時、高 CPU／GPU 負載、顯示卡重設或磁碟空間耗盡時不再阻塞取樣與介面恢復，Windows 安全模式下工作管理員入口直接放行系統工作管理員。超大處理程序與連線清單、64–256 邏輯核心格線及 TB／Tbps 級數值顯示同步完成有界化強化。
- **裝置休眠與待命查詢**：啟動或重新列舉磁碟時，若磁碟處於休眠狀態則暫緩讀取容量，避免喚醒已停轉硬碟；系統擱置與現代待命關閉螢幕期間暫停 Windows 能源計量查詢。對連續拒絕溫度查詢的 NVMe 磁碟停止重複傳送要求，避免其錯誤記錄項目隨常駐時間增加，並將磁碟詳細資料中的「錯誤記錄項目」移至「使用狀況」群組。磁碟詳細資料的 NVMe SMART 各群組分欄顯示時維持依群組並排，同群組的相關項目（如可用備用空間與其臨界值）不再被拆到不同欄。（[#562](https://github.com/Ray-lea/Argus/issues/562)、[#566](https://github.com/Ray-lea/Argus/issues/566)、[#593](https://github.com/Ray-lea/Argus/issues/593)、[#595](https://github.com/Ray-lea/Argus/issues/595)）
- **特殊權限服務與工作管理員取代**：特殊權限服務登錄失敗復原動作，意外結束後自動重新啟動，連續失敗三次後停止重試；工作管理員啟動器與還原程式的檔案內容現完整顯示名稱、版本與發行者。工作管理員取代的自我檢查完成後立即正常結束，不再於 15 秒後誤報逾時；喚起視窗時待重繪可見後再確認交接，冷啟動逾時更快回退系統工作管理員。（[@1-dcjiang](https://github.com/1-dcjiang) [#306](https://github.com/Ray-lea/Argus/pull/306)、[@Traible](https://github.com/Traible) [#432](https://github.com/Ray-lea/Argus/pull/432)、[#304](https://github.com/Ray-lea/Argus/issues/304)、[#305](https://github.com/Ray-lea/Argus/issues/305)、[#450](https://github.com/Ray-lea/Argus/issues/450)）
- **系統管理員執行與目錄權限提示**：開啟或修復以系統管理員身分執行時最多等待安全軟體釋放新寫入程式 10 秒，支援取代執行中的啟動器，並修正從受保護副本關閉授權後再次啟用時提示存取遭拒的問題；帳戶名稱無法解析時改依使用者 SID 驗證排程工作，失敗時不再殘留暫存檔。受保護目錄或驅動程式路徑未通過安全檢查時，提示指明具體目錄與原因，並引導還原預設權限。（[#315](https://github.com/Ray-lea/Argus/issues/315)、[#371](https://github.com/Ray-lea/Argus/issues/371)、[#416](https://github.com/Ray-lea/Argus/issues/416)、[#540](https://github.com/Ray-lea/Argus/issues/540)）
- **核心感測器與 PawnIO 修復**：其他軟體刪除或改回 PawnIO 服務、或服務登記的驅動程式檔案遺失時，開啟「核心感測器」會自動透過官方安裝程式重新安裝修復；驅動程式升級因待重新啟動中斷後，下次開啟主視窗時提醒繼續開啟。同時細化了異常 PawnIO 服務類型、路徑、版本標識、驅動程式存放區套件缺檔及載入失敗（代碼 39）的錯誤提示。與其他硬體監控軟體同時執行時，雙方均可正常開啟硬體匯流排互斥物件，不再因權限不足導致感測器讀取失敗或存取衝突。（[@Henglie](https://github.com/Henglie) [#264](https://github.com/Ray-lea/Argus/pull/264)、[#212](https://github.com/Ray-lea/Argus/issues/212)、[#386](https://github.com/Ray-lea/Argus/issues/386)、[#475](https://github.com/Ray-lea/Argus/issues/475)）
- **CPU 與 GPU 讀數**：Intel 內顯改由 RAPL PP1 讀取功耗，不再將整顆處理器的封裝功耗誤作內顯功耗；AMD Granite Ridge 與 Raphael 內顯保留 TDP 百分比，不再於未經驗證的瓦數與百分比間跳動，並修正 AMD 獨顯類型查詢偶發失敗及閒置顯示卡首份廠商功耗讀數被誤捨棄的問題。開啟核心感測器且資料完整時，依有效頻率與 C0 作用中比例校正 Intel 混合架構處理器的每核心頻率。（[#406](https://github.com/Ray-lea/Argus/issues/406)、[#436](https://github.com/Ray-lea/Argus/issues/436)、[#483](https://github.com/Ray-lea/Argus/issues/483)）
- **Wi-Fi 速率、SSD 壽命與單位進位**：效能頁為 Wi-Fi 介面卡分別顯示「接收連結速度」與「傳送連結速度」，不再只顯示較高的一項；磁碟詳細資料正確辨識 ADATA SU800 特定韌體回報的剩餘壽命。記憶體、容量、傳輸速率與監控速率在四捨五入後達到下一單位時自動進位，不再出現 `1024.0 MB`、`10.00 GB` 或 `1000.0 Kbps`。（[@nmnhut0208](https://github.com/nmnhut0208) [#395](https://github.com/Ray-lea/Argus/pull/395) [#397](https://github.com/Ray-lea/Argus/pull/397)、[@JohnsonRan](https://github.com/JohnsonRan) [#457](https://github.com/Ray-lea/Argus/pull/457)、[#324](https://github.com/Ray-lea/Argus/issues/324)、[#422](https://github.com/Ray-lea/Argus/issues/422)）
- **依應用程式檢視與處理程序歸屬**：「依應用程式」檢視的合併與「應用程式」、「背景處理程序」、「Windows 處理程序」分類對齊 Windows 11 工作管理員規則：應用程式套件內建的服務歸入所屬應用程式且整組以主處理程序命名，未封裝程式依同名父子啟動關係合併，獨立啟動的 WebView2 依執行階段執行個體分列，擱置的開始功能表應用程式仍留在「應用程式」群組。PID 重複使用時，不再將舊處理程序的 GPU 使用率與 GPU 記憶體計入新處理程序。（[#274](https://github.com/Ray-lea/Argus/issues/274)、[#420](https://github.com/Ray-lea/Argus/issues/420)）
- **處理程序清單與詳細資料窗格**：隱藏資料欄或水平捲動後，處理程序欄標題右鍵選單不再誤中已隱藏或移出檢視範圍的資料欄。「詳細資料窗格」設為「隱藏」時，按 Enter 或從選單檢視詳細資料僅暫時展開，不再改寫為「一律顯示」；取消選取可展開處理程序時窗格隨即收合，連按兩下展開時保持穩定。（[#418](https://github.com/Ray-lea/Argus/issues/418)、[#551](https://github.com/Ray-lea/Argus/issues/551)）
- **每處理程序網路與排程工作路徑**：Windows 事件追蹤工作階段名額釋放後，每處理程序網路流量自動恢復，「選取資料欄」對話方塊同步說明名額已滿的原因。排程工作的程式路徑含多層引號，或僅寫檔案名稱並指定起始目錄時，啟動頁不再誤標「檔案不存在」。啟動項目與排程工作只寫檔案名稱時，尋找程式會略過 PATH 中的空白路徑段，不再因 Argus 工作目錄中恰有同名檔案而漏報遺失的程式。（[#361](https://github.com/Ray-lea/Argus/issues/361)、[#413](https://github.com/Ray-lea/Argus/issues/413)、[#417](https://github.com/Ray-lea/Argus/issues/417)）
- **檔案總管重新啟動與第三方檔案管理員**：舊檔案總管執行個體結束較慢且暫時拒絕強制結束時，重新啟動操作最多等待 30 秒並在其結束後立即接上新執行個體，不再留下缺少桌面與工作列的工作階段。以標準權限呼叫第三方預設檔案管理員執行「開啟檔案位置」失敗時，介面顯示錯誤提示並寫入診斷記錄。（[#444](https://github.com/Ray-lea/Argus/issues/444)、[#470](https://github.com/Ray-lea/Argus/issues/470)）
- **歷程記錄頁讀數與編號**：補齊歷程記錄的「CPU 核心電壓」來源，使僅提供核心 VID 或 SMU 平均電壓的 Intel 與 AMD 處理器正常顯示電壓曲線。雙顯示卡電腦上歷程記錄頁的顯示卡編號與效能頁一致，已移除的顯示卡顯示記錄中的型號；已壓縮記憶體、溫度、單一磁碟與單一網路介面卡等軌道不再誤顯其他指標的處理程序排名。（[#516](https://github.com/Ray-lea/Argus/issues/516)）
- **歷程儲存與背景取樣狀態**：以系統管理員身分變更歷程儲存位置時驗證標準權限也可寫入，連續寫入失敗或移轉後原位置殘留檔案時明確顯示提示。背景依 10 秒或 30 秒低頻取樣時不再被歷程記錄頁與 MCP 誤標為未執行，開啟監控而沿用前景頻率時也不再誤報重新整理間隔放寬。（[#327](https://github.com/Ray-lea/Argus/issues/327)、[#399](https://github.com/Ray-lea/Argus/issues/399)、[#546](https://github.com/Ray-lea/Argus/issues/546)）
- **Windows 11 工作列監控**：修正工作列監控遮擋帶標籤的工作按鈕、小工具按鈕與開機陸續加入的系統匣圖示，以及在副顯示器上未緊貼時鐘的問題。工作列自動隱藏時，指標移至監控所在的螢幕邊緣也能喚出工作列。以系統管理員身分執行時變更工作列對齊方式立即生效，且不再阻斷滑鼠手勢或按鍵工具發向工作列的輸入。（[#267](https://github.com/Ray-lea/Argus/issues/267)、[#299](https://github.com/Ray-lea/Argus/issues/299)、[#312](https://github.com/Ray-lea/Argus/issues/312)、[#316](https://github.com/Ray-lea/Argus/issues/316)、[#320](https://github.com/Ray-lea/Argus/issues/320)、[#398](https://github.com/Ray-lea/Argus/issues/398)、[#445](https://github.com/Ray-lea/Argus/issues/445)、[#497](https://github.com/Ray-lea/Argus/issues/497)）
- **傳統工作列監控**：在 Windows 10 與 StartAllBack 傳統工作列上，修正工作按鈕被逐步擠出、監控與「新聞與興趣」或置中開始按鈕左側天氣重疊的問題。與 TrafficMonitor 同時使用時工作按鈕不再來回跳動，檔案總管重新啟動後監控也不再一直隱藏。（[#176](https://github.com/Ray-lea/Argus/issues/176)、[#298](https://github.com/Ray-lea/Argus/issues/298)、[#359](https://github.com/Ray-lea/Argus/issues/359)、[#366](https://github.com/Ray-lea/Argus/issues/366)）
- **監控面板、編號與多顯示器**：桌面監控所在的顯示器中斷連線並重新連接後自動移回儲存的位置；工作列監控的多顯示卡編號統一從 `GPU0` 開始，名稱方塊的預覽與預設名稱依讀數在工作列上的實際位置顯示。工作列監控右鍵面板限制在螢幕工作區高度內並可捲動，修正多語言與大字級下底部按鈕越界、類別名稱截斷及指標停留卡片讀數擠壓名稱的問題。（[#469](https://github.com/Ray-lea/Argus/issues/469)、[#487](https://github.com/Ray-lea/Argus/issues/487)、[#553](https://github.com/Ray-lea/Argus/issues/553)）
- **搜尋、表格捲動與拖曳互動**：在服務、啟動、連線頁及歷程記錄頁「系統歷程」按 Ctrl+F 或 `/` 直接聚焦目前頁搜尋框，不再跳至處理程序頁；在搜尋框中切換頁面後快速鍵不再失效，土耳其文的 `İ`、`ı` 與 `i` 搜尋時視為同一字母。歷程處理程序表與服務、啟動、連線頁表格新增底部水平捲軸，空白清單調整視窗大小時捲軸不再懸在中間；效能頁與「選取資料欄」拖曳項目時滾輪不再使列偏離指標，截圖工具搶走焦點後自動取消拖曳。（[#385](https://github.com/Ray-lea/Argus/issues/385)、[#419](https://github.com/Ray-lea/Argus/issues/419)、[#490](https://github.com/Ray-lea/Argus/issues/490)、[#512](https://github.com/Ray-lea/Argus/issues/512)）
- **窄視窗與大字級排版**：視窗最小用戶端區域調整為 640 × 480 邏輯像素。修正窄視窗、多語言與大字級下狀態列、搜尋框、概況帶記憶體卡片、頁面工具列、子選單、效能頁標題、歷程記錄頁欄標題與標題列、元件頁、桌面監控儀表及關於頁簡介的文字裁切與溢位問題。
- **圖表、動畫與操作提示**：修正按鈕停留播放圖示動畫時邊緣閃現白線，以及系統縮放輸出下處理程序概況觸頂曲線呈梳齒狀直線的問題。處理程序頁顯示詳細資料窗格時，操作提示不再遮擋窗格底部的按鈕，成功提示停留時間縮短為 3 秒。（[#296](https://github.com/Ray-lea/Argus/issues/296)、[#358](https://github.com/Ray-lea/Argus/issues/358)、[#495](https://github.com/Ray-lea/Argus/issues/495)）
- **介面說明與安裝程式提示**：修正安裝程式偵測到已安裝較高版本時的降級提示，明確說明不支援降級、須先解除安裝目前版本。將背景重新整理間隔短於 5 秒等可逆調整的對話方塊確認改為內嵌提示，消除首次啟動導覽與視窗提示的重複顯示，並精簡統一 14 種語言的權限與錯誤說明。

### 升級提示

- **特殊權限服務**：安裝版透過安裝程式或應用程式內更新升級時會一併更新特殊權限服務及工作管理員取代副本。免安裝版替換主程式後，或安裝程式未能更新服務時，須在「設定 → 權限 → 特殊權限服務」中按一下「更新服務」並完成系統管理員授權；更新前，依賴特殊權限服務的操作與感測器、USB 橋接磁碟健康等資料暫不可用。
- **歷程記錄與降級備份**：本版可直接讀取 0.6.0 及之後版本的歷程檔案，當天已依舊格式開始記錄的日檔案繼續附加，並在首次開啟 0.8.0 的處理程序觀察檔案時自動升級。如需退回 0.8.0 或更早版本，降級前請先備份 `%APPDATA%\dev.argus.taskmanager\settings.json` 與歷程資料夾：舊版無法讀取新版寫入的歷程與觀察檔案，且儲存設定時會捨棄新版新增的設定項目。
- **視窗最小尺寸**：主視窗用戶端區域最小尺寸由 0.8.0 的 309 × 312 提高至 640 × 480 邏輯像素（仍適配 1080p 螢幕 150% 縮放下的半螢幕及 100% 縮放下的三分之一螢幕貼齊），先前儲存的更小視窗尺寸在升級啟動後自動依 640 × 480 開啟。

## [0.8.0](https://github.com/Ray-lea/Argus/compare/v0.7.0...v0.8.0) - 2026-12-07

v0.8.0 新增 AI 存取，預設關閉。開啟後，本機的 AI 用戶端可透過 MCP 以唯讀方式查詢 Argus 收集的處理程序、效能、歷程記錄、服務與啟動項目，協助分析執行不順、資源使用率過高與發熱的原因。應用程式內更新除了 Ed25519 簽章，也新增 ML-DSA-65 後量子簽章，用於驗證安裝套件與更新說明的來源及完整性。本版是否安裝更新仍取決於 Ed25519 簽章，後量子簽章的驗證結果會寫入診斷記錄。後續版本將要求兩種簽章都通過驗證，屆時即使量子電腦破解 Ed25519，也無法單憑此簽章偽造更新。

本版還新增執行新工作時可選的多種身分、處理程序多選與批次操作、啟動頁的排程工作、讀數閾值、監控的讀數卡片、工作列監控的數值格式、自訂字型與韓文介面。重構資料收集層與介面後，單次取樣耗時約減半，主視窗隱藏至系統匣後使用的專用 GPU 記憶體也約減半。使用特殊權限服務或從 0.5.0 及更早版本升級時，請先閱讀「升級提示」。

AI 存取的設定方式與可查詢的資料請參閱[使用指南](https://github.com/Ray-lea/Argus/blob/main/docs/guide/settings/ai-access.md)（簡體中文），其他功能的詳細用法請參閱[文件網站](https://argustask.com/docs/)（簡體中文）。

### 破壞性變更

- **特殊權限服務通訊協定**：通訊協定由第 12 版升至第 13 版。讀取服務資料及執行特殊權限操作時，雙方須使用相同版本。本版須先更新 0.7.0 及更早版本安裝的特殊權限服務，更新後的服務也不再為舊版 Argus 執行這些要求。
- **0.5 以前版本的資料**：本版仍可讀取 0.5 以前的版本寫入的設定，但有兩種舊格式不再轉換。僅以空值停用的全域快速鍵會依預設組合啟用；若只設定過「介面動畫」，「視窗轉場動畫」會改為跟隨 Windows。這些版本留下的 WebView2 快取與工作管理員取代自我檢查的登錄項目不再清除，不影響使用。指向舊程式副本的登入啟動項目也不再自動改寫，處理方式請參閱「升級提示」。

### 新功能

- **AI 存取**：設定新增「AI 存取」群組，「允許 AI 用戶端存取」預設關閉。開啟後，同一 Windows 使用者的 AI 用戶端以 stdio 方式啟動 `argus.exe --mcp`，透過 10 個唯讀工具查詢系統概況、處理程序、歷程讀數與事件、服務及啟動項目。處理程序與效能讀數來自最近一次取樣，查詢不會觸發額外取樣。回覆不含處理程序的命令列、視窗標題與執行帳戶，也不含網路連線、IP 與 MAC 位址及硬體序號。路徑中的使用者資料夾以環境變數或預留位置代替，網路共用路徑中的伺服器名稱也以預留位置代替。可從「用戶端設定」複製設定，或從「交給 AI 設定」複製指示，交由可修改自身設定的 AI 用戶端完成新增。（[#233](https://github.com/Ray-lea/Argus/issues/233)）
- **後量子簽章**：x64 與 ARM64 安裝套件及更新說明除了 Minisign（Ed25519）簽章，另附 ML-DSA-65（FIPS 204）簽章。簽章涵蓋檔案種類（特定架構的安裝套件或更新說明）、版本號碼與 SHA-512 摘要，無法沿用於其他版本、架構或種類的檔案。本版的應用程式內更新會驗證此簽章並將結果寫入診斷記錄；簽章缺少或驗證失敗暫不阻止更新。
- **執行新工作**：「執行身分」可選擇「目前使用者（一般權限）」、「目前使用者（系統管理員）」、「其他使用者…」、SYSTEM 或 TrustedInstaller，亦可勾選「啟用全部特權」。以 SYSTEM、TrustedInstaller 執行或啟用全部特權時，按一下「執行」後須在風險提示中確認。文件與連結依所選身分的檔案關聯開啟，啟動失敗時顯示原因。以一般權限執行 Argus 時，也可選擇「其他使用者…」開啟文件與連結。（[#207](https://github.com/Ray-lea/Argus/issues/207)）
- **處理程序多選與批次操作**：按住 Ctrl 並按一下可增減選取項目，按住 Shift 並按一下或按 Shift 加方向鍵可選取連續項目，按 Ctrl+A 可選取目前清單中顯示的所有項目。在選取項目上按右鍵，可批次結束、暫停或繼續處理程序，設定優先順序、I/O 優先順序、記憶體優先順序或效率模式，也可複製選取的資料列。詳細資料面板顯示選取的處理程序數量與資源使用量總計。（[#90](https://github.com/Ray-lea/Argus/issues/90)）
- **視窗操作與處理程序定位**：在擁有工作列視窗的前景處理程序上按右鍵，透過「視窗」子選單可將其視窗移至前景、還原、最小化、最大化或關閉。按住頁面工具列的「選取視窗定位處理程序」按鈕，拖曳至目標視窗後放開，即可在處理程序頁選取該視窗所屬的處理程序。（[#110](https://github.com/Ray-lea/Argus/issues/110)）
- **啟動頁的排程工作**：啟動頁列出登入或開機時觸發且會執行程式的非系統排程工作。可透過「位置」欄標題依登錄、啟動資料夾、應用程式套件或排程工作篩選。目前使用者可直接啟用、停用或刪除自己的標準權限登入工作。若要修改以最高權限執行或屬於其他帳戶、所有使用者或 SYSTEM 的工作，須以系統管理員身分執行 Argus。（[#132](https://github.com/Ray-lea/Argus/issues/132)）
- **讀數閾值**：在「元件 → 閾值」可為 CPU 與 GPU 使用率和溫度、記憶體及 GPU 記憶體使用比例、磁碟使用時間與溫度、電池電量及網路接收與傳送速率設定閾值。「偏高」顯示琥珀色，「嚴重」顯示紅色，「持續」可選擇立即或 3、5、10 秒。桌面監控與工作列監控共用設定，系統匣圖示的「走勢」、「佔比」、「數字」樣式依 CPU 使用率的閾值變色。
- **讀數卡片**：將指標停在工作列監控或桌面監控的 CPU、記憶體、GPU、磁碟或網路讀數上，卡片會顯示裝置資訊與最近 60 次取樣的曲線。工作列上同一裝置相鄰的讀數共用一張卡片。卡片列出使用該裝置最多的 5 個應用程式。GPU 卡片僅計入該 GPU 的引擎，磁碟與網路介面卡卡片上的應用程式速率則分別加總所有磁碟或網路介面卡。按一下應用程式可定位處理程序，右鍵選單可開啟檔案位置或結束處理程序，卡片底部可前往效能頁或歷程記錄頁。
- **工作列監控外觀**：在「元件 → 工作列監控」中可調整字型大小與不透明度。水平工作列的標籤樣式可選擇「一列」或「兩列」，標籤的「數值顏色」可選擇「單色」或「彩色」。（[@hansugao](https://github.com/hansugao) [#195](https://github.com/Ray-lea/Argus/pull/195)、[#170](https://github.com/Ray-lea/Argus/issues/170)）
- **工作列數值格式**：「數值格式」可選擇「標準」、「緊湊」或「平穩」，預設為「標準」。展開「調整各項」可分別設定速率寫法、速率的最小單位、小數位數、百分比符號與數值平滑。
- **工作列讀數名稱與順序**：在「顯示的讀數」中可為每項讀數設定最多 12 個字元的名稱，也可對調磁碟讀取與寫入或網路接收與傳送的順序，單列與雙列配置皆會套用。空間不足時僅顯示完整的讀數，其餘項目以「+N」標示數量，將指標停在「+N」上可查看這些讀數。（[#174](https://github.com/Ray-lea/Argus/issues/174)）
- **系統匣奔跑動畫**：「元件 → 系統匣」的「系統匣圖示」新增「奔跑」樣式，貓的奔跑速度隨 CPU 使用率變化，顏色隨記憶體使用率變化。（[@hansugao](https://github.com/hansugao) [#196](https://github.com/Ray-lea/Argus/pull/196)、[#170](https://github.com/Ray-lea/Argus/issues/170)）
- **字型**：在「設定 → 語言與外觀」可選擇「介面字型」與「等寬字型」，後者用於路徑、命令列、網路位址與連接埠。「元件 → 工作列監控」可另外選擇字型。（[#242](https://github.com/Ray-lea/Argus/issues/242)）
- **轉譯 GPU**：「設定 → 動畫」新增「轉譯 GPU」，預設為「自動」。使用混合顯示卡的筆記型電腦可指定硬體加速使用的顯示卡，從休眠喚醒或連接顯示器後仍優先使用所選顯示卡；若無法使用，則自動改用其他可用的顯示卡。重新開啟顯示卡清單時，可選取執行期間接上的顯示卡，已移除的所選顯示卡會標示為無法使用。（[#201](https://github.com/Ray-lea/Argus/issues/201)）
- **小型視窗**：視窗用戶端區域最小可縮至 309 × 312 邏輯像素，可放入 Windows 貼齊版面的窄欄。寬度不足時導覽列會縮窄或移至頂端，效能頁可透過「切換裝置」選擇收合的裝置。處理程序頁高度不足時，部分工具列控制項會移入「更多動作」。（[@shteudguy](https://github.com/shteudguy) [#225](https://github.com/Ray-lea/Argus/pull/225)）
- **首次啟動導覽**：第一步新增佈景主題選擇。新增的「系統匣與監控」步驟可選擇系統匣圖示樣式，並開啟工作列監控與桌面監控。「保持最新」步驟可開啟或關閉「有新版本時傳送通知」，最後一步列出以 Ctrl+1–9 切換頁面等常用操作。
- **韓文**：介面、安裝程式與更新記錄新增韓文。（[@jinhyeok694](https://github.com/jinhyeok694) [#181](https://github.com/Ray-lea/Argus/pull/181)、[#117](https://github.com/Ray-lea/Argus/issues/117)）
- **複製網路位址**：效能頁在網路介面卡的每個 IPv4 位址、IPv6 位址與實體位址旁提供複製按鈕，展開清單後顯示的位址也可複製。（[#208](https://github.com/Ray-lea/Argus/issues/208)）
- **特殊權限服務狀態**：透過特殊權限服務讀取核心感測器時，若 Windows 服務控制管理員確認服務意外停止，Argus 會在本次執行期間提示一次。按一下「檢視」可開啟設定中的特殊權限服務卡片。若所選時段沒有 CPU 核心電壓等核心感測器讀數，歷程記錄頁的軌道會註明感測器已關閉或無法使用，並提供設定入口。

### 效能

- **取樣與資料重新整理**：處理程序查詢與硬體資料收集平行執行，介面直接讀取取樣結果。在約 610 個處理程序的發行組建對照中，單次取樣耗時中位數由 27.3 毫秒降至 12.4 毫秒，處理程序頁與效能頁的私人認可記憶體減少約 10%–14%。
- **清單捲動與歷程圖表**：在 165 Hz 顯示器上快速捲動服務清單時，每幀繪製耗時減少約 38%；平移歷程曲線與捲動歷程處理程序表時，每幀繪製耗時減少約 34%。在歷程曲線上移動指標或捲動處理程序詳細資料時，GPU 負擔也有所降低。
- **折線動畫與軟體轉譯**：「折線動畫」設為「均衡」或「省電」時，減少畫面無須更新時喚醒視窗的次數。關閉「硬體加速」後，平移歷程曲線與捲動歷程處理程序表時，每幀所需的 CPU 週期數減少約 73%。
- **背景執行**：在發行組建對照中，主視窗隱藏至系統匣後的專用 GPU 記憶體由約 90–99 MiB 降至 47–48 MiB，私人認可記憶體減少約 15%–27%。大量處理程序集中結束後，Argus 會回收閒置的取樣記憶體。
- **GPU 記憶體與常駐記憶體**：單色曲線、高解析度處理程序概況圖與 4K 視窗中的圖表使用較少的 GPU 記憶體。在 1720 × 1063 用戶端區域的曲線更新對照中，處理程序頁的專用 GPU 記憶體減少約 6 MiB，CPU 多核心檢視減少約 13 MiB。介面只載入使用中語言的文字。使用 NVIDIA 顯示卡時，讀取感測器後的常駐記憶體另減少約 20 MiB（RTX 4060 Laptop 實測）。
- **處理程序觀察**：開啟含有 131,072 筆記錄的處理程序觀察檔案時，觀察資料使用的堆積記憶體由約 29 MiB 降至約 17 MiB。
- **高縮放比例下的清單捲動**：在有效縮放 150%、含 62 個長命令啟動項目的發行組建對照中，捲動幀率由每秒約 29–30 幀升至 100 幀，介面執行緒每秒使用的 CPU 時間減少約 57%–58%。同期最忙碌 GPU 引擎的使用率由約 1.0% 升至 1.6%。

### 修正

- **CPU 溫度與頻率限制**：Argus 停止讀取 ACPI 熱區溫度，避免此查詢觸發部分筆記型電腦的韌體限制 CPU 頻率。CPU 溫度取自處理器內部感測器，優先使用封裝溫度，無此讀數時採用最高核心溫度。（[#218](https://github.com/Ray-lea/Argus/issues/218)、[#226](https://github.com/Ray-lea/Argus/issues/226)）
- **啟動與重新整理**：部分電腦讀取 Windows 能耗或處理器計數器時會等候數秒。Argus 現在於背景讀取這些計數器，啟動與重新整理無須等候慢速查詢完成。能耗計數器在 Argus 啟動後才就緒時，CPU 耗電量隨後恢復顯示，不再缺測到重新啟動 Argus。建立視窗時，若顯示卡無法初始化轉譯器，Argus 會嘗試其他顯示卡或軟體轉譯以開啟視窗。（[#246](https://github.com/Ray-lea/Argus/issues/246)、[#253](https://github.com/Ray-lea/Argus/issues/253)、[#266](https://github.com/Ray-lea/Argus/issues/266)）
- **工作管理員取代**：檔案總管當機後以受限權限重新啟動時，工作管理員入口仍可開啟 Argus，也可重新啟用取代功能。在 Windows 10 上以標準權限開啟系統工作管理員時，Argus 會視需要要求系統管理員授權。開啟取代功能時，若安全軟體短暫佔用啟動器，Argus 最多等候 10 秒並重試。（[#257](https://github.com/Ray-lea/Argus/issues/257)、[#253](https://github.com/Ray-lea/Argus/issues/253)）
- **特殊權限服務與安全軟體**：Windows 拒絕啟動特殊權限服務時，Argus 會在 30 秒內重試。若仍遭拒絕，會提示可將服務目錄加入安全軟體的信任清單。寫入系統管理員啟動器與授權記錄時，Argus 也會等候短暫的檔案佔用結束。受保護目錄未通過檢查時，提示會指出目錄與原因。（[#217](https://github.com/Ray-lea/Argus/issues/217)）
- **特殊權限服務維護**：其他程式已接管工作管理員入口時，Argus 仍可更新或修復特殊權限服務，並保留現有入口與復原檔案。偵測到執行中的服務使用較舊的通訊協定後，Argus 會記住結果，讀取感測器、磁碟或網路資料時不再重複檢查服務。低完整性處理程序的連線不再占用處理要求的名額，感測器讀取與服務操作可繼續進行。
- **解除安裝特殊權限服務**：工作管理員取代已還原，且入口未被其他程式接管時，解除安裝服務會一併刪除取代所用的啟動器、還原程式與還原記錄，不再將這些檔案留在 `Argus Privileged` 資料夾中。解除安裝確認對話方塊會說明是否還原 Windows 工作管理員，或保留其他程式的設定。
- **安裝**：修正部分電腦安裝或更新時，版本檢查程式因找不到系統函式 GetWindowSubclass 而顯示「找不到進入點」的問題。在受保護的安裝資料夾中覆蓋安裝時，即使複製中斷，原程式仍可啟動。清理舊檔案時，若可寫入的資料夾中途變成目錄連接點，Argus 會保留連接目標中的檔案。若無法移開舊安裝資料夾，也無法刪除舊檔案，安裝程式會提示重試。舊檔案使用中時，可在解除占用後重試，也可取消升級並保留原程式與解除安裝程式。
- **應用程式內更新**：檢查更新與下載僅接受 HTTPS 重新導向，直接連線 GitHub 時僅向 GitHub 要求安裝程式，下載上限為 512 MiB。穩定版通道會濾除誤送的發行前版本。Argus 偵測到已下載的版本遭撤回後，立即停止提供，即使替代版本下載失敗也不例外。安裝時使用已驗證簽章的檔案，快取路徑中的目錄連接點無法將它替換。啟動安裝程式後，Argus 會移除系統匣圖示並關閉工作列監控。
- **AMD Ryzen 感測器**：支援 Ryzen 5 7500F 等單 CCD Raphael 處理器的感測器表 0x00540104。支援的 Ryzen APU 與 Raphael 處理器可在 CPU 概觀中查看「溫度上限」。PCI 匯流排短暫忙碌時，封裝與 CCD 溫度各自沿用最近 3 秒內的有效值。部分 APU 的感測器暫時拒絕讀取時會重試一次。（[#219](https://github.com/Ray-lea/Argus/issues/219)、[#234](https://github.com/Ray-lea/Argus/issues/234)、[#235](https://github.com/Ray-lea/Argus/issues/235)）
- **CPU 與 GPU 讀數**：Intel 混合架構與行動處理器優先採用 Windows 回報的基準速度。雙顯示卡筆記型電腦的 GPU 編號依系統工作管理員的順序排列，獨立顯示卡喚醒後會立即嘗試讀取感測器。未接線的風扇不再顯示 65,535 RPM，部分 AMD 顯示卡的「最高溫度」恢復顯示正確的攝氏溫度。獨立顯示卡在兩次取樣之間短暫運作後已休眠時，Argus 會略過可能將其喚醒的驅動程式查詢。（[#219](https://github.com/Ray-lea/Argus/issues/219)）
- **多顯示卡的歷程記錄**：對於已按顯示卡記錄的資料，歷程記錄頁各 GPU 使用率軌道的指標提示會依處理程序在該 GPU 上的使用率排序。所選時段含有未區分顯示卡的記錄時，提示會註明排名採計所有 GPU 的使用率。（[#213](https://github.com/Ray-lea/Argus/issues/213)）
- **NVMe 健康記錄**：切換原始值的進位時，讀寫命令數、通電時間等項目的數值仍以十進位顯示。
- **歷程處理程序表**：按一下「磁碟」、「電源使用量」、「記錄時長」等欄標題可依該欄排序。跟隨最新讀數時，新處理程序尚未取得的資源計數會留白。若在上一次讀取完成前變更所選時間點、時段或趨勢讀數，表格會顯示最後一次選取的結果。歷程記錄頁的日期、時間與時間範圍依介面語言的慣例顯示。
- **儲存設定**：切換佈景主題、語言或快速鍵時，介面在設定寫入磁碟期間仍可操作。接連變更多項設定或在儲存期間結束 Argus 時，Argus 會儲存後續的變更。若已切換佈景主題或語言但儲存失敗，通知會說明下次啟動時可能還原原設定。偏好設定移轉儲存失敗後，重新選取並儲存的歷程時間範圍在下次啟動時仍會保留。
- **設定檔遭占用**：啟動時設定檔持續遭其他程式占用，Argus 本次以預設設定執行，不會覆寫原檔。本次執行期間暫停歷程記錄、快速鍵與更新檢查，設定頁會註明原因；關閉占用該檔案的程式後重新啟動 Argus，即可還原原有設定。
- **設定與歷程中的時間**：「上次檢查」與歷程記錄的「最早記錄於」依該時間點適用的日光節約時間偏移顯示，修正相差一小時的問題。歷程區間跨越日光節約時間切換時，處理程序表標題與提示會分別標示起訖時刻的 UTC 位移。
- **處理程序操作的目標**：Argus 在結束處理程序等操作前會核對處理程序身分。即使目標記錄的建立時間為零，也會核對目前的處理程序，避免對重複使用同一 PID 的其他處理程序執行操作。處理程序結束後，即使新處理程序重複使用其 PID，舊列也不會顯示新處理程序的路徑、描述或圖示。
- **處理程序清單**：指標停留而暫停排序時，開啟右鍵選單會維持資料列順序。檔案總管有多個處理程序時，重新啟動桌面殼層後仍可從選單再次重新啟動。從詳細資料面板中的父處理程序、歷程記錄頁或檔案使用狀況檢查前往處理程序時，清單會捲動至目標列。暫停排序期間，新處理程序依所屬應用程式或處理程序樹分支插入。處理程序改換類別或清單改依使用者分組時，各列仍顯示在所屬標題下。（[#228](https://github.com/Ray-lea/Argus/issues/228)、[#248](https://github.com/Ray-lea/Argus/issues/248)）
- **空白清單的鍵盤導覽**：清單的搜尋或篩選結果為空時，按 ↑、Page Up 或 End 鍵不再造成 Argus 當機。
- **處理程序頁的檢視與排序**：無法辨識已儲存的處理程序檢視名稱時，以預設的「依應用程式」檢視開啟。無法辨識已儲存的排序欄時，改依 CPU 排序，仍會套用已儲存的遞增或遞減順序。
- **前往服務**：服務頁只顯示已停止的服務時，從處理程序前往執行中的服務會清除篩選並選取該服務。搜尋或篩選隱藏了選取的服務時，頁面列上的啟動、停止與重新啟動按鈕會停用。
- **啟動頁**：依「位置」排序時會採用介面顯示的名稱。若命令以定位字元分隔引數，或僅提供程式名稱而須在 PATH 中查找，啟動頁能找到對應的程式檔案，不再誤標「檔案不存在」。
- **檔案使用狀況**：在前一次查詢完成前拖入另一組檔案時，對話方塊會顯示使用後一組檔案的程式。
- **開啟檔案位置**：將 Directory Opus 等檔案管理員設為開啟資料夾的預設程式後，「開啟檔案位置」會使用該程式。若該程式已向 Windows 登錄視窗，還會選取目標檔案。（[#210](https://github.com/Ray-lea/Argus/issues/210)）
- **StartAllBack 傳統工作列**：工作列監控依按鈕區可讓出的空間排列讀數，避免遮住工作按鈕。關閉監控時會歸還佔用的空間。（[@youxiaohou](https://github.com/youxiaohou) [#224](https://github.com/Ray-lea/Argus/pull/224)）
- **監控的顯示位置與文字**：使用 Win+P 切換投影模式後，還原延伸顯示時，工作列監控會移回所選的顯示器。在 125% 等縮放比例下，桌面監控的清單面板可完整顯示「記憶體」、「電池」等名稱。工作列監控使用兩列標籤、放不下全部讀數時，依設定順序顯示前面的讀數。（[#241](https://github.com/Ray-lea/Argus/issues/241)）
- **監控讀數取整**：溫度顯示為整數時，半度向遠離零的方向取整，與整數閾值的變色判定一致。系統匣提示中的 CPU 與記憶體百分比也採用相同規則。
- **圖表與對話方塊**：圖表填色的明暗漸層更平滑，指標停在處理程序概況帶上時不再出現閃爍條紋。切換對話方塊時，背景遮罩的亮度會平順過渡。
- **時間範圍與導覽的版面配置**：寬度不足時，「自訂時間範圍」的日曆與事件改為上下排列，採用非整數縮放比例時，同一週的日期維持在同一列。首次啟動導覽的按鈕會換列，放大介面後仍可操作。
- **曲線更新**：啟用硬體加速時，曲線不再偶爾沿用舊影像而漏顯新的取樣。指標停在 CPU 核心卡片上時，提示中的溫度、頻率、使用率與核心時間會隨取樣更新。
- **下拉式清單**：以鍵盤移動醒目提示的項目時，清單會隨之捲動，使該項目保持可見。開啟清單時會捲動至目前的選項。
- **滾輪捲動**：快速捲動清單時反向轉動滾輪，清單會從上一個畫面顯示的位置折返。Windows 設為每格捲動一個畫面時，清單每格翻一頁。啟用視窗化可變更新率時，靜態頁面捲動不再先停頓再跳動。（[#256](https://github.com/Ray-lea/Argus/issues/256)、[#269](https://github.com/Ray-lea/Argus/issues/269)）
- **記憶體與 GPU 記憶體**：修正部分 NVIDIA 驅動程式在曲線持續捲動時造成的記憶體用量增長。捲動處理程序清單後，Argus 會及時釋放已停用的曲線圖層所佔用的 GPU 記憶體。關閉最後一個對話方塊後，也會立即釋放對話方塊圖層的 GPU 記憶體。移除磁碟、網路介面卡或電池後，效能頁會釋放對應的預覽曲線，反覆插拔裝置不再累積這些曲線占用的記憶體。
- **錯誤提示**：結束處理程序、調整優先順序、操作服務或中斷連線失敗時，通知會說明目標、操作與原因。系統錯誤訊息優先使用介面語言，錯誤碼以十六進位顯示。更新、檔案讀寫與選取對話方塊的常見錯誤也有對應說明。若已具備系統管理員權限或透過特殊權限服務執行處理程序操作仍遭 Windows 拒絕，提示會說明處理程序可能受到保護。
- **譯文**：繁體中文的歷程記錄頁與操作提示統一使用「特殊權限服務」，西班牙文的處理程序與服務操作提示統一使用敬稱。簡體中文與繁體中文安裝程式統一了提示關閉執行中 Argus 時的用詞。

### 其他

- **介面框架**：GPUI Kit 升級至 0.12.0，GPUI 升級至 0.3.15。視窗位於其他虛擬桌面時暫停繪製，切回後在下一次螢幕更新時重繪。以鍵盤在表格內移動選取項目時，目標列或欄會捲入可見範圍。單獨比較框架升級前後的發行組建，快速平移與捲動歷程記錄頁時的 CPU 時間減少約 20%。
- **相依套件**：Windows 介面程式庫 `windows` 升級至 0.101.0。`heapless` 升級至 0.9.4，修正 RUSTSEC-2026-0574 至 RUSTSEC-2026-0582 共九項記憶體安全公告所列的問題。JSON 解析程式庫 `serde_json` 升級至 1.0.157，修正 RUSTSEC-2026-0649 與 RUSTSEC-2026-0650 兩項安全公告所列的問題。這些更新隨 Argus 安裝，無須另外操作。

### 升級提示

- **特殊權限服務**：安裝版升級時會嘗試更新已安裝的特殊權限服務。若免安裝版仍使用舊服務，或安裝程式未能更新服務，請在「設定 → 權限 → 特殊權限服務」中按一下「更新服務」並完成系統管理員授權。服務更新前，依賴服務的讀數暫缺，手動操作與規則以 Argus 自身的權限執行。
- **CPU 溫度**：從本版起，關閉核心感測器後不再收集新的 CPU 溫度，先前的歷程記錄仍可查看。在支援的 x64 電腦上，可在「設定 → 權限」開啟「核心感測器」，繼續顯示與記錄 CPU 溫度。
- **從 0.5.0 升級**：無法檢視 v0.5.0 寫入的歷程檔案，升級後若在當天繼續記錄，還會覆寫當天的舊檔案。若需保留這些檔案，請在升級前結束 Argus 並備份歷程記錄資料夾，詳見[舊版升級與資料](https://github.com/Ray-lea/Argus/blob/main/docs/guide/settings/updates.md#旧版升级与数据)（簡體中文）。
- **從 0.4.x 或更早版本升級**：僅以空值停用的全域快速鍵會依預設組合 Ctrl+Alt+Esc 重新啟用，可在「設定 → 快速鍵」再次關閉。若只設定過「介面動畫」，「視窗轉場動畫」會改為跟隨 Windows，可在「設定 → 動畫」重新選擇。若登入 Windows 後未能啟動 Argus，請在「設定 → 啟動與背景」關閉再重新開啟「登入 Windows 時啟動」。
- **使用舊版查看多顯示卡歷程記錄**：0.8.0 可讀取 0.7.0 的歷程記錄。退回 0.7.0 後，包含新增的各顯示卡資料的取樣幀或彙總時段不會顯示處理程序清單，系統讀數仍可查看。

## [0.7.0](https://github.com/Ray-lea/Argus/compare/v0.6.0...v0.7.0) - 2026-11-27

v0.7.0 開始提供 Windows ARM64 安裝版與免安裝版，主程式、特殊權限服務與工作管理員取代均在 ARM64 上原生執行。處理程序頁新增 27 個可選資料欄與「建立記憶體傾印檔案」「偵錯」兩項操作；新增位元組單位設定，工作列監控支援垂直工作列，有新版本時可傳送 Windows 通知。本版還減少了介面靜止時的重繪，並修正 Ryzen 9000 感測器、工作列監控遮住開始按鈕、特殊權限服務登錄被刪除後無法重新安裝等問題。

本版完整重寫了文件網站，各項功能的詳細用法可前往[文件網站](https://argustask.com/docs/)（簡體中文）查看。

### 破壞性變更

- **資料欄選單**：處理程序清單的欄標題右鍵選單不再按分類顯示或隱藏資料欄。按一下選單中的「選取資料欄…」，在對話方塊中選擇要顯示的資料欄。

### 新功能

- **Windows ARM64**：提供 ARM64 安裝版與免安裝版，主程式、特殊權限服務、以系統管理員身分執行與工作管理員取代均原生執行，應用程式內更新按 ARM64 版進行。效能頁顯示 ARM64 處理器的廠商、型號、指令集與虛擬化狀態，CPU 功耗取自 Windows 能源計量；暫不提供核心感測器。（[#172](https://github.com/Ray-lea/Argus/issues/172)）
- **處理程序資料欄**：「選取資料欄」對話方塊新增 27 個可選資料欄，包括執行時長、核心與使用者 CPU、內容切換、共用工作集、分頁集區與非分頁集區、硬性分頁錯誤，以及磁碟與 I/O 的讀寫次數和累計值。未選取這些資料欄時，取樣負擔不變。
- **詳細資料窗格**：列出處理程序清單全部可選資料欄的讀數，資源與累計兩節增加內容切換、硬性分頁錯誤與每秒要求次數，工作集、認可大小等讀數後附峰值。「複製詳細資料」同樣包含這些項目。
- **記憶體傾印與偵錯**：單一處理程序的右鍵選單新增「建立記憶體傾印檔案」與「偵錯」。傾印檔案寫入暫存資料夾，完成後以通知提供路徑；系統登錄了 Just-In-Time 偵錯工具時，「偵錯」會啟動該偵錯工具並附加到處理程序。（[#169](https://github.com/Ray-lea/Argus/issues/169)、[#197](https://github.com/Ray-lea/Argus/issues/197)）
- **位元組單位**：「設定 → 資料與歷程」新增「位元組單位」，可選傳統風格（預設）、二進位 IEC 或十進位 SI。記憶體、儲存容量、傳輸速率、圖表刻度與各監控的讀數隨之切換。（[#156](https://github.com/Ray-lea/Argus/issues/156)）
- **垂直工作列**：工作列位於螢幕左側或右側時，工作列監控沿工作列直向排列讀數，四種樣式均有直向版面，只顯示放得下的幾項。（[#177](https://github.com/Ray-lea/Argus/issues/177)）
- **新版本通知**：視窗隱藏在系統匣或不在前景時，安裝版在新版本下載並通過驗證後、免安裝版在發現新版本時傳送 Windows 通知，按一下通知即開啟更新對話方塊。在「設定 → 更新」中關閉「有新版本時傳送通知」後，改為在視窗顯示時於右下角提示。
- **切換頁面**：Ctrl+Tab 與 Ctrl+Shift+Tab 切換到下一個或上一個頁面，到最後一頁後從另一端繼續。（[#185](https://github.com/Ray-lea/Argus/issues/185)）
- **頂部導覽**：頁面列空間不足時，頂部導覽的標籤先收合為圖示，指標停留時顯示頁面名稱與快速鍵；仍放不下時，頁面控制項才移到下一列。（[#87](https://github.com/Ray-lea/Argus/issues/87)）
- **文件網站**：完整重寫全部文件。新增「入門」一節，包括快速入門、什麼是 Argus、安裝與更新，以及與系統工作管理員的比較；使用指南按介面拆分為處理程序、效能、服務與啟動項目、連線、歷程記錄等頁面，並依程式碼核對、補全了說明。

### 效能

- **介面重繪**：內容不變的可見視窗不再隨每次螢幕重新整理而重繪。在 160 Hz 顯示器上，Argus 設定頁靜止時每秒的 CPU 週期約減半；動畫與捲動的呈現影格速率不變。

### 修正

- **系統匣圖示**：預設樣式改為「應用程式圖示」，避免「走勢」在深色工作列上難以辨認；「元件」頁改用下拉式清單選擇系統匣圖示的樣式。（[#178](https://github.com/Ray-lea/Argus/issues/178)）
- **工作列監控**：工作列按鈕置中時，讀數不再遮住開始按鈕與工作按鈕，只顯示放得下的幾項。群組原則停用小工具時，不再為小工具按鈕預留空白。
- **桌面監控**：開機或重新啟動 Argus 後，已開啟的桌面監控直接顯示，無需重新開關。
- **Ryzen 9000**：CCD 內有停用核心的型號（如 Ryzen 9 9900X3D）不再顯示「未識別的感測器表」，可讀取 PPT、TDC 的目前值與上限。核心對應校驗通過後，還會顯示每核心溫度、電壓與 C0／C1／CC6 駐留比例。（[#203](https://github.com/Ray-lea/Argus/issues/203)）
- **GPU 與 CPU 讀數**：獨立顯示卡休眠時，GPU 頁保留最近讀到的「最高核心時脈」。開啟核心感測器、背景重新整理間隔為 30 秒時，CPU 功耗與有效時脈不再時有時無，背景期間的歷程記錄也不再缺少這幾項。
- **特殊權限服務與核心感測器**：服務的登錄被安全軟體或清理工具刪除後，可在 Argus 中直接重新安裝，無需先重新啟動 Windows。PawnIO 被解除安裝或裝置被刪除後，已安裝的驅動程式不高於 2.2.0 時，重新開啟核心感測器即可自動重裝驅動程式。
- **以系統管理員身分執行**：工作排程器殘留同名登錄時，仍可開啟以系統管理員身分執行；登錄被拒絕時，提示可能受到 360 等安全軟體的攔截。錯誤提示中的錯誤碼只顯示一次，HRESULT 以十六進位顯示。
- **工作管理員取代**：開啟取代後，系統管理員帳戶按一下「暫時開啟系統工作管理員」不再沒有反應。Argus 沒有回應時，工作管理員入口改開系統工作管理員，不再多等一輪逾時。
- **由右至左的文字**：處理程序名稱、描述與搜尋方塊中的阿拉伯文、希伯來文等由右至左書寫的文字不再倒序顯示。（[#155](https://github.com/Ray-lea/Argus/issues/155)）
- **選單與窗格**：靠近視窗底部展開的長子選單，最後一項不再被視窗底邊截去。詳細資料窗格按最長的名稱調整名稱欄寬度，「專用 GPU 記憶體」等名稱不再換成兩行。Mica 視窗關閉對話方塊時，卡片不再閃白。
- **更新後的圖示**：安裝或更新後，桌面捷徑與釘選到工作列的 Argus 立即顯示新圖示，無需重新啟動電腦。

### 升級提示

- **特殊權限服務**：通訊協定仍為第 12 版。Ryzen 9000 讀數、背景的核心感測器功耗、工作管理員取代的修正，以及 Windows 11 24H2 之前以標準權限執行時的磁碟讀寫次數，均在服務更新後生效。安裝版升級時會更新已安裝的服務；免安裝版須於「設定 → 權限 → 特殊權限服務」中按一下「更新服務」。
- **ARM64 電腦上的安裝版**：0.6.0 在 ARM64 電腦上仍下載 x64 安裝套件，x64 安裝程式會提示改用 ARM64 版並結束。須從官網下載 `Argus_0.7.0_arm64-setup.exe`，覆蓋安裝到原位置，設定與歷程資料保留；此後可在應用程式內更新 ARM64 版。
- **ARM64 電腦上的免安裝版**：結束 Argus，改用 `Argus_0.7.0_arm64.exe` 替換原程式。已開啟「允許以系統管理員身分執行」時，先關閉該選項，替換後從新版重新開啟。
- **系統匣圖示**：先前未變更樣式的系統匣圖示，升級後顯示應用程式圖示。需要即時顯示 CPU 使用率時，在「元件」頁的「系統匣圖示」中選擇「走勢」「佔比」或「數字」。

## [0.6.0](https://github.com/Ray-lea/Argus/compare/v0.5.0...v0.6.0) - 2026-11-23

v0.6.0 換用全新的點陣效能圖應用程式圖示，重新設計主視窗介面，精簡標題列、重排頁面列與狀態列，並新增置頂顯示按鈕。新增「元件」頁，可在系統匣、桌面與工作列即時顯示系統讀數；重構歷程記錄頁，支援多軌曲線、資源事件與跨次執行的處理程序觀察。處理程序頁新增資源洩漏提示與電源使用量欄，處理程序、服務、啟動與連線頁均支援內容複製與 CSV 匯出，服務與啟動項目支援刪除；效能頁新增 NPU 監控，同時加入觸控操作與硬體加速開關。本版也大幅降低清單捲動與介面重繪負擔，修正部分 Intel RST VMD 系統開啟磁碟詳細資料時觸發藍色畫面的問題，並避免喚醒已斷電的獨立顯示卡與停轉硬碟。

### 破壞性變更

- **歷程記錄**：本版改用新的儲存格式，歷程記錄頁僅顯示 0.6.0 及之後記錄的資料。升級後首次寫入當日記錄時，會取代當天的舊格式檔案；舊版 Argus 也無法讀取新版記錄。
- **特殊權限服務通訊協定**：通訊協定從第 11 版升至第 12 版。透過特殊權限服務執行結束處理程序、調整 I/O 或記憶體優先順序等操作前，須先更新舊版服務。

### 新功能

- **應用程式圖示**：換用全新的點陣效能圖圖示，針對不同尺寸單獨排布點陣，在工作列、標題列與更新後的捷徑中皆保持清晰。關於頁與首次啟動導覽先由點陣拼出標誌，再轉為最近 10 次 CPU 使用率的動態點陣圖；關閉「介面動畫」時直接顯示點陣圖。
- **標題列**：精簡為僅保留應用程式標誌、寬度自適應的搜尋框與 Windows 標準尺寸視窗按鈕，其餘空白處皆可拖曳視窗。新增圖釘按鈕以切換「置頂顯示」，狀態於重新啟動後保留。（[#121](https://github.com/Ray-lea/Argus/issues/121)）
- **頁面列與狀態列**：頁面控制項與「更多動作」移至導覽標籤旁，處理程序檢視切換按鈕改用圖示。「更多動作」收納「執行新工作…」（Ctrl+N）、「查詢使用檔案的處理程序…」與快速鍵說明，服務頁亦可直接開啟 Windows 服務管理員。狀態列提供暫停重新整理與重新整理頻率按鈕，版本號碼兼作更新進度與安裝入口。（[#87](https://github.com/Ray-lea/Argus/issues/87)）
- **元件頁**：新增「元件」頁，集中管理系統匣與背景執行選項，並可開啟桌面監控與工作列監控（兩者預設關閉）。從系統匣或監控開啟設定時，側邊欄自動定位到對應群組。
- **即時系統匣圖示**：系統匣圖示預設以「走勢」即時顯示 CPU 使用率，也可切換為「佔比」「數字」或「應用程式圖示」；前三種即時樣式於使用率達到 80% 時以琥珀色提示。游標停留時顯示即時讀數卡片，按右鍵開啟快速面板，列出 CPU 使用率最高的三個處理程序與常用操作。
- **系統匣卡片與快速面板**：暫留卡片依目前語言與字型大小自適應排版，關閉卡片後改用系統提示。按一下快速面板中的讀數可直達效能頁對應裝置；從隱藏圖示區開啟面板時，該區域維持展開。（[@digital-bombyx](https://github.com/digital-bombyx) [#113](https://github.com/Ray-lea/Argus/pull/113) [#153](https://github.com/Ray-lea/Argus/pull/153)）
- **桌面監控**：以桌面小視窗常駐顯示即時讀數，支援「橫條」與「面板」兩種顯示方式，其中面板提供「清單」「曲線」「儀表」三種樣式。拖曳時自動限制在目前顯示器工作區內，支援置頂顯示、鎖定位置、滑鼠穿透與不透明度調整。
- **工作列監控**：在工作列常駐顯示即時讀數，提供「標籤」「曲線」「膠囊」與「大數字」四種樣式。可在元件頁或右鍵面板即時預覽並切換樣式；右鍵面板亦支援選取顯示器、勾選讀數與拖曳排序，調整立即生效。（[#28](https://github.com/Ray-lea/Argus/issues/28)、[#123](https://github.com/Ray-lea/Argus/issues/123)）
- **多顯示器與視窗切換**：所選顯示器中斷連線時，工作列監控暫移至主顯示器，重新連線後自動移回。按一下工作列監控或系統匣圖示，可在視窗未被遮擋時隱藏主視窗，或在視窗隱藏、最小化、被遮擋時將其移至最前方；按兩下桌面監控可開啟主視窗。
- **監控讀數**：桌面監控與工作列監控共提供 18 種讀數，涵蓋溫度、頻率、功耗與風扇轉速。支援為每張顯示卡、每顆磁碟與每張網路卡單獨勾選，並可拖曳類別或單項讀數排序。工作列監控以裝置顏色區分名稱，同一 CPU 或 GPU 的後續讀數直接標註參數名稱。
- **監控重新整理間隔**：桌面監控或工作列監控開啟期間，Argus 沿用主視窗的重新整理頻率進行取樣。當最小化或背景執行間隔與此頻率不同時，設定頁會註明目前實際間隔，同時保留監控關閉後恢復使用的間隔選項。
- **歷程記錄頁**：全面重構為多軌階梯曲線圖表，每條軌道皆可疊加第二項讀數。支援依名稱或裝置搜尋讀數，拖曳調整軌道順序與高度；軌道超出可視區域時可在圖表內捲動檢視。
- **瀏覽歷程曲線**：滾輪圍繞游標所在時刻縮放；縮放、按一下曲線或拖曳選取時段會暫停跟隨最新讀數。按一下「回到最新」、在圖表上按右鍵或按 End 可恢復跟隨。無記錄時段以斜紋標示，最近 10 分鐘依實際取樣間隔顯示。（[#79](https://github.com/Ray-lea/Argus/issues/79)、[#129](https://github.com/Ray-lea/Argus/issues/129)）
- **歷程曲線與游標**：跟隨最新讀數時，階梯曲線隨時間持續推進，游標所在軌道隨曲線經過即時更新讀數。切換時段或縱軸量程時曲線平滑過渡，疊加曲線淡入淡出；再次檢視已開啟過的較長時段時載入更快。
- **時間範圍與事件**：下拉式清單提供 5 分鐘、3 小時、1 天、3 天與「自訂…」；在「自訂時間範圍」對話方塊中可透過日曆選定日期，或輸入精確的起訖時間。勾選「顯示 30 天概覽與事件」可檢視依小時分布的熱度圖，並列出 CPU 高負載、記憶體不足與記錄空檔等事件。
- **歷程處理程序表**：支援搜尋所選時刻或區間內的處理程序，依名稱排序時分為應用程式、背景處理程序與 Windows 處理程序。展開同名群組可檢視前四個執行個體及其餘執行個體的合計；右鍵選單支援在圖表中疊加該程式的曲線，或複製名稱與 PID。
- **歷程曲線提示**：游標停留在 CPU 等可依處理程序統計的軌道上時，提示框列出使用量最高的五個處理程序；處理程序數量軌道列出執行個體最多的五個程式及其餘程式合計。溫度、電池電量等讀數僅顯示裝置資料。
- **歷程記錄內容**：新增 CPU 頻率、功耗與溫度、記憶體細項、電池讀數，以及每顆磁碟、每張顯示卡與每個網路介面卡的獨立讀數。在「設定 → 資料與歷程」中可依類別勾選記錄項目，選擇每筆記錄約 20 個、約 40 個或全部作用中的處理程序，並即時顯示預估每日佔用空間。
- **歷程儲存**：支援分別設定時間與空間保留上限，以先達到者為準；預設保留 30 天、上限 2 GB，超過 7 天的記錄自動依分鐘合併，保留平均值、峰值與使用量最高的處理程序。變更儲存位置時可選擇是否一併遷移現有歷程與觀察記錄；若目標資料夾已有其他檔案，則自動存入其中的「Argus History」子資料夾。
- **處理程序觀察**：在處理程序右鍵選單或詳細資料窗格中選取「觀察處理程序」，即可依執行個體持續記錄同一路徑程式的 14 項讀數（涵蓋記憶體、CPU、GPU、磁碟、I/O、網路、執行緒與控制代碼）；無法讀取路徑時僅觀察目前的執行個體。開始後自動進入「歷程記錄」下的「處理程序觀察」，可切換各次執行個體，並以多軌圖表比較讀數。（[@hayxe1](https://github.com/hayxe1) [#82](https://github.com/Ray-lea/Argus/pull/82)）
- **觀察記錄**：最近 10 分鐘依實際取樣間隔顯示，較早時段自磁碟讀取。記錄最多保留 7 天，達到容量上限時優先清除最早的資料；停止記錄會保留已有資料，重新啟動 Argus 後須重新開始觀察。
- **處理程序分組**：「應用程式」「背景處理程序」「Windows 處理程序」與各使用者分組以不同顏色區分。捲動清單時，目前分組標題固定於頂端，捲軸旁標示各組位置並顯示目前組名。開啟「隱藏系統處理程序」後，處理程序統計同時顯示已隱藏的處理程序數。（[#88](https://github.com/Ray-lea/Argus/issues/88)）
- **處理程序耗電情形**：新增「電源使用量」與「電源使用量趨勢」兩項選用欄（預設隱藏），結合 CPU、GPU 與磁碟活動估算耗電程度。前者反映目前耗電等級，後者顯示最近約兩分鐘的平均等級。（[#134](https://github.com/Ray-lea/Argus/issues/134)）
- **處理程序優先順序**：右鍵選單新增設定 I/O 優先順序與記憶體優先順序，詳細資料窗格及選用欄同步顯示。「基本優先順序」改用類別名稱顯示，特殊值保留數字，排序仍依數值進行。（[@digital-bombyx](https://github.com/digital-bombyx) [#80](https://github.com/Ray-lea/Argus/pull/80) [#116](https://github.com/Ray-lea/Argus/pull/116)）
- **游標停留時暫停排序**：游標停留在處理程序清單上暫停排序時，排序欄的標題顯示暫停圖示，狀態列同步提示「排序已暫停」。「設定 → 語言與外觀」新增「游標停留時暫停排序」開關，預設開啟。（[#86](https://github.com/Ray-lea/Argus/issues/86)）
- **資源洩漏提示**：處理程序頁自動偵測控制代碼洩漏、子處理程序累積與殘留處理程序，按一下欄標題的琥珀色標記即可快速定位。詳細資料窗格列出判斷依據、數量走勢與處理建議，處理程序結束後標記隨下次取樣更新。支援依程式忽略提示，並可在「設定 → 語言與外觀 → 資源洩漏提示」中還原已忽略的程式或關閉該功能。
- **複製表格內容**：處理程序、服務、啟動與連線頁均支援透過右鍵選單複製目前儲存格內容、名稱或詳細資料。在處理程序頁按 Ctrl+C 可複製名稱，按 Ctrl+Shift+C 可複製詳細資料；已選取文字時，Ctrl+C 優先複製所選文字。（[@digital-bombyx](https://github.com/digital-bombyx) [#161](https://github.com/Ray-lea/Argus/pull/161)、[#91](https://github.com/Ray-lea/Argus/issues/91)、[#150](https://github.com/Ray-lea/Argus/issues/150)）
- **匯出 CSV**：在處理程序、服務、啟動或連線頁的「更多動作」選單中選取「將目前頁面匯出為 CSV…」，即可匯出完整清單（包含捲動區域外的列），並保留目前的欄位順序、篩選、排序、顯示單位與群組展開狀態。（[#139](https://github.com/Ray-lea/Argus/issues/139)）
- **詳細資料窗格**：「資源」小節新增工作集峰值、虛擬位址空間、I/O 速率與耗電情形；新增「累計」小節，顯示使用者模式與核心模式 CPU 時間、各類 I/O 位元組數及分頁錯誤次數。右上角的複製按鈕可依小節複製全部有讀數的項目。
- **連線頁**：支援依應用程式摺疊分組顯示連線，搜尋時自動展開相符的群組。服務頁與連線頁的狀態篩選移至「狀態」欄標題；連線頁另新增依 TCP、TCPv6、UDP 或 UDPv6 篩選，可與狀態篩選組合使用。（[@digital-bombyx](https://github.com/digital-bombyx) [#152](https://github.com/Ray-lea/Argus/pull/152)）
- **刪除服務與啟動項目**：右鍵選單新增「刪除」動作，經確認後即可刪除服務或啟動項目。使用中的服務會於停止且釋放後由 Windows 移除；啟動資料夾中的項目會移至資源回收筒，應用程式套件的啟動工作仍僅支援停用。（[#114](https://github.com/Ray-lea/Argus/issues/114)、[#146](https://github.com/Ray-lea/Argus/issues/146)）
- **應用程式套件服務**：當 Windows 拒絕變更應用程式套件服務的啟動類型時，經確認可直接寫入登錄，並於清單中標示須重新啟動後生效的啟動類型。操作失敗時，提示會載明服務名稱以及權限或系統保護限制。（[@digital-bombyx](https://github.com/digital-bombyx) [#112](https://github.com/Ray-lea/Argus/pull/112)、[#168](https://github.com/Ray-lea/Argus/issues/168)）
- **記憶體讀數**：效能頁的記憶體組成列以斜紋標示使用中的已壓縮記憶體，游標停留可檢視預估儲存的資料量與節省的記憶體。處理程序頁的記憶體提示也分別說明全機使用量、處理程序專用工作集與群組總計的統計範圍。（[@digital-bombyx](https://github.com/digital-bombyx) [#81](https://github.com/Ray-lea/Argus/pull/81)、[#122](https://github.com/Ray-lea/Argus/issues/122)）
- **NPU**：效能頁為 Windows 辨識到的每個 NPU 分別顯示名稱、使用率與最近 60 秒的即時曲線，並將已辨識的 NPU 自 GPU 清單中移除。（[@SpookySandwich](https://github.com/SpookySandwich) [#140](https://github.com/Ray-lea/Argus/pull/140)、[#135](https://github.com/Ray-lea/Argus/issues/135)、[#148](https://github.com/Ray-lea/Argus/issues/148)）
- **CPU 圖表與磁碟詳細資料**：CPU 的整體／多核心檢視切換與核心類型篩選移入曲線圖右鍵選單；多核心檢視的小圖維持易讀比例，空間不足時依序省略頻率與標題。磁碟詳細資料的 SMART 原始值預設以十進位顯示，改用十六進位後套用至全部磁碟並於重新啟動後保留。
- **硬體加速**：「設定 → 動畫」新增「硬體加速」開關，預設開啟。關閉後改由 CPU 繪製介面、不再佔用 GPU，切換立即生效。（[#127](https://github.com/Ray-lea/Argus/issues/127)）
- **觸控操作**：支援 Windows 觸控螢幕點選、點兩下、滑動捲動、長按開啟選單與拖曳捲軸。遠端轉送的觸控輕點亦可正常操作主視窗內的控制項，文字方塊取得焦點時視需要顯示觸控式鍵盤。（[#73](https://github.com/Ray-lea/Argus/issues/73)）
- **關於頁**：新增「複製診斷資訊」按鈕，可一次複製版本、執行狀態、硬體與顯示設定，便於附入問題回報。官網與 GitHub 卡片下方新增快捷入口，直達下載、使用指南、更新記錄、問題回報、討論區與發行版頁面。
- **系統管理員程式存放位置**：特殊權限服務、工作管理員取代與以系統管理員身分執行相關程式集中存放於 `Program Files\Argus Privileged` 並採用固定檔名，安全軟體依路徑加入的信任於版本更新後持續有效。若安裝路徑位於 Program Files 之外，安裝程式會透過資訊圖示說明上述檔案的存放位置。（[@digital-bombyx](https://github.com/digital-bombyx) [#154](https://github.com/Ray-lea/Argus/pull/154)、[#136](https://github.com/Ray-lea/Argus/issues/136)、[#159](https://github.com/Ray-lea/Argus/issues/159)）

### 效能

- **介面繪製**：重新整理、游標停留與點選僅重繪變更區域，游標移過清單或播放圖示動畫時的 GPU 負擔明顯降低。發行組建的對照測量中，捲動處理程序清單的每幀 CPU 負擔減少約四成；關閉硬體加速時，清單捲動與切換頁面也會重用已繪製內容。
- **首份讀數**：縮短啟動後的首次擷取等待時間，介面更早顯示初始讀數。（[@hayxe1](https://github.com/hayxe1) [#119](https://github.com/Ray-lea/Argus/pull/119)）

### 修正

- **磁碟詳細資料導致藍色畫面**：查詢溫度與 NVMe 健康資訊前先檢查控制器驅動程式，避免部分 Intel RST VMD 系統開啟磁碟詳細資料時觸發藍色畫面，略過的項目顯示為「未知」。若讀取期間或隨後兩分鐘內異常結束，下次啟動將暫停自動讀取，仍可手動選取「仍要讀取」。（[#48](https://github.com/Ray-lea/Argus/issues/48)、[#133](https://github.com/Ray-lea/Argus/issues/133)、[#160](https://github.com/Ray-lea/Argus/issues/160)）
- **裝置休眠**：在混合顯示卡筆電上略過已斷電獨立顯示卡的感應器查詢，避免反覆喚醒，效能頁同步顯示「已休眠」及原因。機械硬碟閒置時保留上次溫度讀數，停轉後略過溫度查詢，不再妨礙硬碟休眠。（[#147](https://github.com/Ray-lea/Argus/issues/147)）
- **CPU 讀數**：CPU 使用率改依閒置週期計算，修正將閒置迴圈計入負載導致的讀數偏高。修正 Windows 10 上混合架構處理器頻率缺失，以及部分 Intel 處理器無法區分效能核心與效率核心的問題。（[#137](https://github.com/Ray-lea/Argus/issues/137)）
- **GPU 讀數**：整合式顯示卡上的處理程序不再將共用 GPU 記憶體計入專用 GPU 記憶體。無硬體 GPU 時，軟體轉譯不再計作處理程序 GPU 使用率，處理程序頁同步隱藏 GPU 欄。若啟動時已偵測到硬體 GPU，更新驅動程式或接上新顯示卡後無須重新啟動即可恢復或顯示新讀數。
- **磁碟讀數**：修正 USB 外接硬碟無法讀取 SMART 資訊及健康狀態顯示為「未知」，以及 Google Drive 等虛擬磁碟機代號被誤列於磁碟 0 下的問題。
- **檔案使用狀況**：修正系統控制代碼總數過多時查詢檔案使用狀況失敗的問題。特殊權限服務與本機查詢因同一原因失敗時僅提示一次；已安裝特殊權限服務時不再重複建議啟用。
- **結束處理程序保護**：無法確認目標是否為系統關鍵處理程序時，拒絕執行結束操作，涵蓋單一處理程序、批次操作與處理程序樹狀結構。（[@hayxe1](https://github.com/hayxe1) [#77](https://github.com/Ray-lea/Argus/pull/77)）
- **處理程序頁**：搜尋或展開、摺疊群組時維持欄寬穩定；游標停留暫停排序期間展開子處理程序也維持原有列序。修正使用者群組列無法開啟右鍵選單、按兩下展開已選列時詳細資料窗格意外收合，以及部分程式名稱與版本資訊混入多餘字元的問題。
- **歷程處理程序跳轉**：從歷程記錄頁跳至處理程序時同步核對 PID、名稱與啟動時間，避免誤選重複使用同一 PID 的其他處理程序。（[@hayxe1](https://github.com/hayxe1) [#76](https://github.com/Ray-lea/Argus/pull/76)）
- **服務與啟動清單**：欄寬改為依內容自動分配，按兩下欄界可恢復自動寬度，手動調整的寬度於重新啟動後保留。無法取得啟動項目狀態時，「狀態」欄簡明顯示為「無法讀取」。
- **特殊權限服務與以系統管理員身分執行**：修正系統目錄誤判導致系統管理員執行與特殊權限服務無法啟用的問題。服務檔案遺失時標示為「已損毀」並提供修復或解除安裝入口；更新或解除安裝期間意外斷電時保留可用服務檔案，解除安裝 Argus 時同步清理服務取消註冊後的殘留檔案。（[#111](https://github.com/Ray-lea/Argus/issues/111)）
- **工作管理員取代**：當取代設定遭安全軟體等外部程式撤銷時，設定頁與首次啟動導覽會明確顯示「取代已被撤銷」。維護協助程式遭異常終止時，錯誤提示會附帶結束代碼。
- **安裝與載入安全**：安裝程式會檢查並保護符合條件的安裝目錄（僅允許系統管理員與系統寫入）；互動式全新安裝若無法保護所選位置，會說明原因並提供繼續安裝或變更位置選項。程式僅從系統資料夾載入所匯入的系統 DLL，忽略執行資料夾中的同名檔案。（[#136](https://github.com/Ray-lea/Argus/issues/136)）
- **視窗顯示**：修正最大化與還原缺少系統轉場動畫、從系統匣重新開啟時未維持最大化狀態，以及首次啟動或經工作管理員入口開啟時被其他視窗遮擋的問題。（[#126](https://github.com/Ray-lea/Argus/issues/126)、[#142](https://github.com/Ray-lea/Argus/issues/142)）
- **縮放與捲動**：修正在 125%、150% 等系統或介面縮放比例下，部分頁面捲動到底部後無法向上捲動以及對話方塊無法捲動的問題。縮放輸入框現可完整顯示三位數，欄位選項與操作提示的文字底部也不再裁切。（[#164](https://github.com/Ray-lea/Argus/issues/164)）
- **選單與對話方塊**：右鍵選單與子選單關閉時立即消失，下拉式清單從控制項位置展開並向原處收合。對話方塊改為從視窗中央放大淡入、關閉時縮小淡出，開啟期間視窗按鈕底色隨遮罩一同變暗。修正游標提示遮擋右鍵選單，以及停用選單項目仍顯示警示色或游標醒目提示的問題。（[#141](https://github.com/Ray-lea/Argus/issues/141)）
- **介面配置**：修正預設視窗大小下效能頁概覽顯示不全的問題；設定頁在較寬視窗中適度放寬內容寬度，對話方塊內容放得下時不再顯示多餘捲軸。
- **螢幕閱讀程式**：支援朗讀頁面標題、說明、效能讀數與表格儲存格，切換頁面或重新整理讀數後控制項仍維持可存取。設定頁的開關與數字輸入框改以對應設定項目的標題命名。（[#115](https://github.com/Ray-lea/Argus/issues/115)）
- **介面文字**：精簡冗餘的介面說明文字，統一各語言的 CPU、GPU、I/O 術語與硬體單位；俄文介面同步修訂錯誤提示、文法與單位間距。（[@Dimmitrius](https://github.com/Dimmitrius) [#93](https://github.com/Ray-lea/Argus/pull/93) [#95](https://github.com/Ray-lea/Argus/pull/95) [#96](https://github.com/Ray-lea/Argus/pull/96) [#98](https://github.com/Ray-lea/Argus/pull/98) [#100](https://github.com/Ray-lea/Argus/pull/100) [#101](https://github.com/Ray-lea/Argus/pull/101) [#102](https://github.com/Ray-lea/Argus/pull/102) [#103](https://github.com/Ray-lea/Argus/pull/103) [#104](https://github.com/Ray-lea/Argus/pull/104) [#105](https://github.com/Ray-lea/Argus/pull/105) [#106](https://github.com/Ray-lea/Argus/pull/106) [#108](https://github.com/Ray-lea/Argus/pull/108) [#109](https://github.com/Ray-lea/Argus/pull/109)）

### 升級提示

- **特殊權限服務**：透過安裝程式或應用程式內更新升級時，已安裝的特殊權限服務與工作管理員取代副本會一併更新。免安裝版替換主程式後，須於「設定 → 權限 → 特殊權限服務」中按一下「更新服務」並完成系統管理員授權。
- **系統管理員程式存放位置**：安裝版升級或免安裝版更新服務後，現有的特殊權限服務、工作管理員取代與以系統管理員身分執行的副本將自動遷移至 `Program Files\Argus Privileged`。先前在安全軟體中依舊路徑加入的信任，須依新路徑重新加入一次。
- **頁面快速鍵**：新增「元件」頁後，Ctrl+7 用於開啟元件頁，「設定」調整為 Ctrl+8，「關於」調整為 Ctrl+9。
- **設定與歷程記錄**：升級後首次開啟系統歷程預設顯示最近 5 分鐘，此後會記住新選取的範圍。舊版連線頁中儲存為「UDP」的狀態篩選會重設為「全部」，可於「通訊協定」欄重新篩選。設定檔現僅儲存與預設值不同的項目，維持預設值的選項將隨後續版本自動更新。

## [0.5.0](https://github.com/Ray-lea/Argus/compare/v0.4.0...v0.5.0) - 2026-11-12

v0.5.0 新增處理程序暫停與繼續、依使用者將處理程序分組、四個處理程序資訊欄與依內容計算的欄寬，效能頁的裝置清單支援隱藏與排序，介面新增繁體中文、西班牙文、德文、日文、法文和俄文。本版亦避免部分 Intel RST 系統在 Argus 啟動後凍結，修正 USB 磁碟無法安全移除等問題，並降低視窗隱藏後的記憶體與 CPU 使用量。

### 新功能

- **暫停與繼續處理程序**：處理程序與應用程式群組的快顯功能表新增「暫停處理程序」和「繼續處理程序」。暫停前會顯示影響說明並要求確認；系統關鍵處理程序、桌面視窗管理員與 Argus 本身無法暫停。已暫停的處理程序會在名稱後顯示「已暫停」標記。（[@digital-bombyx](https://github.com/digital-bombyx) [#65](https://github.com/Ray-lea/Argus/pull/65)）
- **處理程序資訊欄**：新增「檔案版本」、「架構」、「已提高權限」和「命令列」四個選用資料欄，預設隱藏，可在欄標題的快顯功能表或「選取資料欄」中啟用。（[@digital-bombyx](https://github.com/digital-bombyx) [#72](https://github.com/Ray-lea/Argus/pull/72)）
- **處理程序欄寬**：自動欄寬依內容計算，剩餘空間保留在表格右側。拖曳欄邊界可單獨調整一欄的寬度，按兩下欄邊界可還原自動寬度。欄標題功能表新增「全寬」，開啟後「名稱」欄會佔用剩餘寬度。
- **依使用者將處理程序分組**：「設定 → 語言與外觀 → 依使用者將處理程序分組」提供自動、一律分組和不分組三種方式；自動方式僅在多位使用者登入時分組。群組列的快顯功能表提供「管理使用者帳戶」和「登出」。
- **隱藏系統處理程序**：處理程序頁與連線頁新增「隱藏系統處理程序」開關，預設關閉，兩頁分別儲存開關狀態。一律顯示與額外隱藏的程式清單可在設定頁編輯。（[#32](https://github.com/Ray-lea/Argus/issues/32)）
- **處理程序樹與概況列**：處理程序樹預設收合，欄標題的快顯功能表提供「全部展開」和「全部收合」。「處理程序概況列」可設為自動、一律顯示或隱藏；設為自動時，若視窗高度不足，則收合概況列。
- **效能頁裝置清單**：在裝置上按一下滑鼠右鍵可將其隱藏，也可在「顯示的裝置」子功能表中逐項選取。拖曳裝置可調整順序；磁碟可依磁碟編號、磁碟機代號或自訂順序排列。
- **CPU 多核心檢視**：各邏輯處理器的小圖顯示核心時間，可在 CPU 圖表的快顯功能表中關閉。識別 Intel 低功耗效率核心（LP E 核心），以獨立色彩顯示，並支援單獨篩選。小圖優先排成沒有空位的列與欄。
- **硬體資訊**：GPU 頁顯示驅動程式版本、驅動程式日期與 DirectX 版本（含功能層級）。磁碟詳細資料支援更多 SATA SSD 的剩餘壽命與累計讀寫量，並新增傳統硬碟的通電時間、啟停次數、重映射與待映射磁區等統計。
- **介面語言**：新增繁體中文、西班牙文、德文、日文、法文和俄文。介面、系統匣、系統提示與安裝程式均提供譯文，數字與日期採用 Windows 地區格式。（[@abc0922001](https://github.com/abc0922001) [#45](https://github.com/Ray-lea/Argus/pull/45)、[@Rimuwu](https://github.com/Rimuwu) [#51](https://github.com/Ray-lea/Argus/pull/51)、[@s0ftw4r8](https://github.com/s0ftw4r8) [#52](https://github.com/Ray-lea/Argus/pull/52)、[@khativari](https://github.com/khativari) [#55](https://github.com/Ray-lea/Argus/pull/55)、[@hayxe1](https://github.com/hayxe1) [#62](https://github.com/Ray-lea/Argus/pull/62)）
- **更新內容**：關於頁與更新對話方塊依介面語言顯示更新內容。「設定 → 更新」改為透過「檢視更新內容」按鈕開啟更新對話方塊，對話方塊提供「全部展開」和「全部收合」。開啟、展開與游標停留時的轉場遵循「介面動畫」設定。
- **圖示與動態效果**：介面圖示改用 Lucide 圖示庫。指標移到按鈕或導覽項目上時，圖示會播放一次短暫的動態效果；關閉「介面動畫」後不播放。
- **視窗與系統匣**：新增獨立的「視窗轉場動畫」開關。「從系統匣開啟」可設為開啟預設頁面。預設視窗尺寸調整為 1000×680，最小尺寸降至 640×480。（[#27](https://github.com/Ray-lea/Argus/issues/27)、[#40](https://github.com/Ray-lea/Argus/issues/40)）
- **工作管理員取代**：「取代系統工作管理員」新增「暫時開啟系統工作管理員」，可開啟 Windows 內建的工作管理員，取代設定維持不變。
- **提示與提醒**：免安裝版會在首次啟動導覽和視窗右下角說明其與安裝版的差異，並提供安裝版的下載入口。新增「Star 提醒」，每天最多顯示一次，可在「設定 → 更新」中關閉。「本機規格」上方的操作提示可收合。
- **Telegram 頻道**：「關於 → 專案與支援」新增「Telegram 頻道」。按一下「加入頻道」開啟 [t.me/argustask](https://t.me/argustask)，按一下「複製連結」複製頻道連結。

### 效能

- **背景記憶體使用量**：新增「隱藏時釋放記憶體」設定。視窗最小化或隱藏至系統匣達到設定時間（預設 10 分鐘）後，Argus 會釋放圖表影像，並將未使用的記憶體歸還 Windows。所有視窗皆隱藏或最小化時，減少介面相關的 CPU 使用量；資料擷取、歷程記錄與規則照常運作。（[@SpookySandwich](https://github.com/SpookySandwich) [#54](https://github.com/Ray-lea/Argus/pull/54)）

### 修正

- **系統凍結**：不再向 RAID 控制器（如 Intel RST）後方的磁碟查詢溫度，以避免部分驅動程式版本沒有回應，導致系統在 Argus 啟動數秒後凍結。此類磁碟的溫度顯示為未知。（[#48](https://github.com/Ray-lea/Argus/issues/48)）
- **USB 磁碟安全移除**：修正磁碟監控持續佔用裝置，導致 USB 磁碟無法安全移除的問題。（[#57](https://github.com/Ray-lea/Argus/issues/57)）
- **磁碟清單與效能資料**：修正部分 NVMe 磁碟僅顯示裝置資訊而沒有效能資料，以及效能計數器無法使用時磁碟從清單中消失的問題。
- **磁碟詳細資料**：修正 SMART 屬性表數值遠離屬性名稱、分組留下大片空白，以及窄視窗中原始值遭裁切的問題。健康條的正常狀態統一使用綠色，溫度與備用空間依閾值區分警告色彩。
- **處理程序資料**：系統查詢緩慢時，處理程序清單仍會更新，資源讀值保留最近一次有效值。修正已結束的處理程序持續留在清單，以及暫停重新整理期間操作處理程序後狀態未更新的問題。（[#66](https://github.com/Ray-lea/Argus/issues/66)）
- **處理程序表格**：效率模式與釘選標記緊隨名稱顯示，欄標題與資料欄的邊界保持對齊。處理程序使用率補上百分號。
- **連線頁**：沒有所屬處理程序的連線現在顯示為「無所屬處理程序」。
- **CPU 讀值**：修正混合架構處理器的速度顯示異常、部分六核心 Ryzen 處理器的各核心電壓與溫度讀值錯誤，以及 Intel 內部感測器讀值間斷導致溫度折線中斷的問題。（[#58](https://github.com/Ray-lea/Argus/issues/58)）
- **授權與解除安裝**：修正 Program Files 或執行目錄的權限變更後無法撤銷授權與解除安裝、已在執行的 PawnIO 驅動程式無法用於核心感測器，以及解除安裝後殘留 Argus Sensor Setup 資料夾與空的 Argus Runtime 資料夾的問題。（[#46](https://github.com/Ray-lea/Argus/issues/46)）
- **啟動權限**：安裝完成或應用程式內更新後，Argus 優先使用桌面帳戶的權限啟動，與從捷徑啟動一致。以系統管理員身分執行的 Argus 可重新啟動已經以系統管理員權限執行的檔案總管，並保留其原有權限。
- **視窗顯示**：修正還原視窗尺寸後介面僅顯示在左上角、從工作管理員取代入口冷啟動後最大化視窗顯示不完整、Windows 11 21H2 下視窗背景透明，以及切換應用程式後視窗仍遮擋其他視窗的問題。（[#44](https://github.com/Ray-lea/Argus/issues/44)、[#37](https://github.com/Ray-lea/Argus/issues/37)、[#35](https://github.com/Ray-lea/Argus/issues/35)）
- **系統匣**：修正關閉視窗並隱藏至系統匣後 CPU 使用量持續偏高，以及應用程式內更新後系統匣圖示移入溢位區的問題。（[#31](https://github.com/Ray-lea/Argus/issues/31)）
- **介面顯示**：修正更新對話方塊載入時偏離置中、檔案使用狀況對話方塊在結果出現後抖動，以及關於頁在較矮視窗中無法捲動至全部內容的問題。文字方塊的快顯功能表依介面語言顯示。（[#39](https://github.com/Ray-lea/Argus/issues/39)）
- **數字與繪製**：修正動態數字重新整理時水平跳動、深色佈景主題下淺色文字的邊緣顯示異常，以及概況列底部出現細小彩色殘影的問題。
- **執行穩定性**：修正顯示時序異常或網路介面卡位址列舉連續失敗時程式結束，以及圖形裝置復原與關閉視窗同時發生時介面停止回應的問題。
- **大字級、處理程序規則與啟動項目**：修正大字級下效能頁讀值與規格資訊重疊、程式名稱含非 ASCII 字母時從處理程序功能表重複新增規則，以及讀取應用程式套件啟動工作時程式當機的問題。（[@hayxe1](https://github.com/hayxe1) [#59](https://github.com/Ray-lea/Argus/pull/59)）
- **版本類型**：設定頁、關於頁與狀態列依目前程式的實際組建顯示「開發版」、「測試版」、「穩定版」，更新通道獨立控制後續檢查的版本來源。

### 升級提示

- **特殊權限服務**：本版將服務通訊協定升級至第 11 版。安裝版透過安裝程式或應用程式內更新升級時，會同步更新已安裝的服務與工作管理員取代副本；免安裝版替換程式後，需在「設定 → 權限 → 特殊權限服務」按一下「更新服務」，並完成系統管理員確認。
- **設定與歷程記錄**：升級會保留現有的設定與歷程記錄。「視窗轉場動畫」首次啟動時沿用原「介面動畫」對視窗轉場的設定。

## [0.4.0](https://github.com/Ray-lea/Argus/compare/v0.3.4...v0.4.0) - 2026-11-06

v0.4.0 將應用程式介面從 Tauri、SolidJS 與 WebView2 全面遷移至 Rust + GPUI Kit 原生技術架構，省去瀏覽器引擎的資源負擔，重製 DirectX 原生繪製與互動，並深入最佳化高更新率動畫、即時折線繪製、清單取樣更新及背景常駐的資源使用量。本版亦新增自訂處理程序資料欄、磁碟健康狀態與 SMART 詳細資料、更多 Intel 內顯讀值及視窗版面配置選項。[Argus 官方網站](https://argustask.com/zh-TW/)現已上線，並接入官方更新鏡像。

### 新功能

- **自訂處理程序資料欄**：涵蓋基本資訊、CPU、記憶體、磁碟與 I/O、網路、GPU 六大類共 40 欄，新增專用與共用 GPU 記憶體、GPU 引擎、映像名稱、虛擬位址空間、工作集尖峰、分頁錯誤次數及累計 I/O 等參數。虛擬位址空間與工作集尖峰依個別處理程序顯示。欄標題的快顯功能表提供分類子功能表，支援連續勾選；「選取資料欄」對話方塊支援分類篩選、搜尋與雙欄排序。拖曳欄標題或已選資料欄時會即時換位並平滑讓位；自動欄寬依數值格式預留空間以避免跳動，亦支援手動調整欄寬。平面清單與處理程序樹檢視的「名稱」欄與依應用程式檢視一致，優先顯示應用程式名稱或檔案描述，執行檔名稱則以次要文字呈現，或透過「映像名稱」欄檢視。
- **磁碟健康狀態與詳細資料**：磁碟效能頁新增「概觀／詳細資料」切換，依需求單次讀取 NVMe、ATA／SATA、USB-SAT 和 SCSI／SAS 裝置資訊，顯示健康狀態、剩餘壽命、溫度與臨界值、通電時間與次數、讀寫總量、媒體與讀寫錯誤統計、PCIe 連結及 SMART 屬性，支援手動重新讀取；序號優先採用通訊協定識別資訊中的廠商序號，並預設隱藏。
- **系統概況與效能圖表**：重新設計處理程序頁頂端的概況列，折線貼齊邊緣鋪滿卡片，並在左側數字下方漸隱；頂端標示量程上限，游標停留時整張卡片會醒目顯示。卡片新增 CPU 溫度、CPU 功耗與 GPU 功耗。效能頁的 CPU 概觀將封裝功耗與核心功耗合併為單一「功耗」項目（優先顯示封裝功耗，游標停留時說明來源，詳細資料頁仍保留雙折線）；磁碟與網路圖表依固定級距調整量程；側欄裝置預覽等小型圖表的次要資料序列改用半透明實線，提升小尺寸下的辨識度。
- **Intel 內顯讀值**：擴充驅動程式提供的溫度、時脈、電壓與功耗資訊，並透過核心感測器（IntelMCHBAR 模組）與 RAPL PP1 補充第 10 代 Core（Comet Lake S/H）內顯的溫度、時脈、共用記憶體時脈、核心 VID、GT／媒體活動率與功耗。區分圖形切片的時脈閘控狀態，支援顯示低於 1 W 的功耗，並將內顯功耗歸入對應的 GPU 頁；有效的 RAPL 功耗讀值優先於 Windows 功耗計數器的零值，硬體與驅動程式未提供的項目維持未知。
- **視窗與介面配置**：可在「設定 → 啟動與背景」選擇啟動時預設開啟的頁面；展開的側邊導覽列支援拖曳右邊緣調整寬度（按兩下可還原預設值）；詳細資料窗格新增「選取處理程序時顯示」模式，選取處理程序即滑出，取消選取後自動收合；歷程記錄頁切換時間範圍後，一律顯示截至目前的最新時段；視窗最小尺寸調整為 1240×800，以維持完整配置，主螢幕可用區域不足時會自動縮小以配合。
- **關於頁、更新內容與官方鏡像**：「關於」獨立為導覽頁面（快速鍵 Ctrl+8），新增 Argus 官方網站與 GitHub 儲存庫的雙連結卡片；狀態列左端顯示版本徽章，按一下可檢視本版本更新內容，按右鍵可複製版本編號；更新內容依類別分組顯示，新功能以雙欄卡片列出；自動更新連線 GitHub 失敗時，會優先嘗試 Argus 官方鏡像，再改用加速 Proxy，安裝套件與更新說明同樣會驗證簽章。

### 效能

- **介面回應與高更新率動畫**：減少取樣更新、文字測量與重複繪製造成的主執行緒負擔，重複利用圖表靜態背景與合成圖層，透過多執行緒平行繪製大型折線紋理，大幅降低關閉硬體加速 GPU 排程（HAGS）時圖表的 GPU 使用量；頁面切換、詳細資料窗格、清單捲動與資料欄重排動畫依螢幕更新率流暢播放，調整視窗大小時，多核心網格與 GPU 引擎圖會在同一影格內即時縮放。
- **頁面切換與背景常駐**：啟動後在背景預先讀取服務、啟動項目與連線清單，首次進入頁面即可顯示；介面偏好改為在背景非同步合併寫入磁碟，消除切換頁面的停頓；停留在沒有即時圖表的頁面時，略過重複建構以降低 CPU 使用量；視窗最小化或隱藏至系統匣後停止繪製，並依需求回收折線圖層快取、過期圖示與紋理圖集，減少背景記憶體與顯示記憶體用量。
- **高負載與低記憶體環境**：系統匣更新由獨立執行緒合併處理，改善高負載或殼層阻塞時的操作與取樣回應；記憶體不足時，自動縮小圖表緩衝區、降低紋理精度以保留即時折線，可用記憶體恢復後還原完整精度；改善啟用視窗時處理大面積置頂視窗遮擋的能力。

### 修正

- **處理程序網路流量**：修正部分電腦讀值持續為零，以及重新整理間隔為 0.5 秒時讀值交替歸零或更新延遲的問題。
- **特殊權限服務**：修正用戶端在管道連接完成前意外中斷導致服務結束，以及頻繁讀取時逾時或誤報無資料的問題。
- **應用程式名稱與圖示**：修正封裝應用程式（MSIX）顯示執行檔描述而非系統工作管理員所用名稱，以及裝置路徑對應缺失或處理程序拒絕開啟時，圖示與檔案描述缺失的問題。
- **處理程序顯示記憶體**：改用駐留計數，並依處理程序與實體顯示卡排除重複資料，修正部分系統或驅動程式下顯示記憶體讀值偏高、重複累計的問題，並區分缺失讀值與零用量。
- **Intel 內顯功耗顯示**：修正 CPU 概觀中閒置內顯功耗反覆出現與消失的問題。
- **CPU 虛擬化狀態**：修正已開啟硬體虛擬化的 Hyper-V 主機仍顯示「未啟用」的問題。
- **系統管理員啟動授權**：修正使用者名稱與電腦名稱相同時，SID 解析失敗導致授權失敗的問題，並改善同版本重新建置副本的識別。
- **長時間執行的記憶體用量**：依內容排除重複的程式圖示，定期清除已結束程式的中繼資料快取，並限制解析器忙碌時的要求堆積，修正頻繁啟動新路徑程式後記憶體持續累積的問題。
- **外部連結**：按一下開啟官網、儲存庫與發行頁等外部網頁時，直接交由系統殼層處理，消除經由新建檔案總管處理程序轉交的開啟延遲。

### 升級提示

- **系統需求**：Windows 10 22H2（組建 19045）及更新版本，包含 Windows 11，僅支援 x64；需要支援 DirectX 11 的圖形裝置與驅動程式。應用程式介面不再依賴 WebView2 執行階段。
- **設定與歷程記錄**：保留應用程式設定與歷程檔案。從 v0.3.3／v0.3.4 升級可沿用獨立儲存的介面偏好；從 v0.3.2 及更早版本直接升級時，僅儲存於舊 WebView2 快取中的介面偏好（如版面配置、列備註與置頂標記）會恢復預設值，需重新設定。新版會在背景自動清理 Argus 遺留的 WebView2 資料。
- **特殊權限服務**：本版將服務通訊協定升級至第 10 版。安裝版透過安裝程式或應用程式內更新覆蓋升級時，會同步更新已安裝的服務與工作管理員取代副本；免安裝版替換程式後，需在「設定 → 權限 → 特殊權限服務」按一下「更新服務」，並完成系統管理員確認。

## [0.3.4](https://github.com/Ray-lea/Argus/compare/v0.3.3...v0.3.4) - 2026-10-26

### 修正

- **檔案總管重新啟動**：修正舊處理程序在結束清理或錯誤回報階段卡住後，桌面與工作列無法恢復的問題。正常結束逾時後，僅結束已確認的舊執行個體，確認其結束後再恢復桌面；Windows 已自動恢復桌面時，使用現有執行個體，避免重複啟動。([#20](https://github.com/Ray-lea/Argus/issues/20))

### 升級提示

- 從 v0.3.x 升級會保留現有設定與歷程記錄。

## [0.3.3](https://github.com/Ray-lea/Argus/compare/v0.3.2...v0.3.3) - 2026-10-26

本版新增介面縮放與字型大小設定，完善視窗和清單偏好的儲存，並調整 GPU 使用量統計。

### 新功能

- **介面縮放**：在「設定 → 語言與外觀」自訂 80%–150% 的縮放比例，預設為 100%，可輸入 113% 等整數比例。
- **字型大小**：基礎字型大小可在 11–20 px 範圍內調整，預設為 13 px；可搭配介面縮放使用，立即生效並自動儲存，兩項均可分別還原預設值。

### 修正

- **GPU 統計**：嘗試修正部分運算負載下整體使用量偏低、取樣恢復時出現異常尖峰，以及多顯示卡或多引擎合計偏高的問題；補充處理程序引擎計數及可用的 NVIDIA 核心使用率，並顯示統計來源。([#19](https://github.com/Ray-lea/Argus/issues/19))
- **視窗還原**：結束後重新啟動可還原視窗大小、位置與最大化狀態；最小化時結束不會讓下次啟動維持最小化，螢幕外的視窗會移回可用顯示區域。
- **清單偏好**：處理程序、服務、啟動項目與連線清單分別儲存排序欄位及遞增或遞減順序，服務與連線頁亦會還原已選篩選條件。
- **偏好儲存**：介面偏好獨立儲存，並支援從舊版快取遷移；清理介面快取後仍可還原已儲存的偏好。
- **配置與視窗按鈕**：字型較大或縮放比例較高時，工具列與導覽可配合較窄的視窗，並修正最大化按鈕的感應區域。

### 升級提示

- 從 v0.3.x 升級會保留現有設定與歷程記錄；舊版介面偏好會在首次啟動時自動遷移，無需手動重新設定。

## [0.3.2](https://github.com/Ray-lea/Argus/compare/v0.3.1...v0.3.2) - 2026-10-23

本版本取代已撤回的 v0.3.1，修正安裝版透過系統管理員模式或工作管理員入口啟動後，被誤判為免安裝版而無法使用應用程式內更新的問題。

### 升級提示

- 安裝版若顯示「免安裝版不支援自動更新」，可從本版發行頁下載並直接執行安裝程式，無需先解除安裝 Argus。升級後，從系統管理員模式與工作管理員入口啟動仍支援應用程式內更新。

### 修正

- **安裝版更新**：正確識別系統管理員執行副本與工作管理員取代副本，恢復自動檢查、下載及安裝更新的能力。
- **免安裝版識別**：即使程式旁有解除安裝程式，也不會被誤判為安裝版，仍透過發行頁手動下載更新。

### 包含的更新

- 包含 v0.3.1 的一次授權後系統管理員啟動，以及檔案總管重新啟動、CPU 使用量統計、視窗還原後的折線、處理程序清單文字游標與更新安裝相關修正。

## [0.3.1](https://github.com/Ray-lea/Argus/compare/v0.3.0...v0.3.1) - 2026-10-23

**此版本已撤回，其功能與修正已包含於 v0.3.2。**

新增一次授權後的系統管理員啟動，統一登入啟動、捷徑與工作管理員入口的權限，並修正檔案總管重新啟動、CPU 使用量與更新安裝問題。

### 升級提示

- **系統管理員執行**：預設關閉，可在「設定 → 權限」或首次啟動導覽中開啟。僅支援具系統管理員身分的帳戶；開啟後 Argus 會重新啟動，並保留設定與歷程記錄。特殊權限服務、核心感測器及工作管理員取代仍需分別授權。
- **安裝版**：透過安裝程式或應用程式內更新升級，會同步更新已安裝的特殊權限服務與工作管理員取代副本。
- **免安裝版**：先結束舊版，再替換程式檔案。已安裝特殊權限服務時，在新版的「設定 → 權限」按一下「更新服務」。日後再次手動更新前，若已開啟系統管理員執行，可先關閉該功能並結束程式，替換後從新版程式檔案啟動並重新開啟。

### 新功能

- **系統管理員啟動**：授權一次後，登入啟動、捷徑、釘選圖示，以及啟用工作管理員取代後的 Ctrl+Shift+Esc 和工作列快顯功能表入口，均可開啟具系統管理員權限的 Argus。設定與導覽會顯示授權狀態及目前權限，支援關閉與修復授權。([#13](https://github.com/Ray-lea/Argus/issues/13))

### 修正

- **檔案總管**：修正標準或系統管理員權限下重新啟動失敗、重新啟動後桌面異常，以及再次重新啟動時權限不足的問題；檔案使用狀況清單對目前桌面的檔案總管提供「重新啟動」，避免直接結束導致桌面與工作列消失。([#14](https://github.com/Ray-lea/Argus/issues/14)、[#15](https://github.com/Ray-lea/Argus/issues/15))
- **CPU 統計**：修正部分系統的閒置計數停止更新時，CPU 使用率持續顯示 100% 的問題。([#12](https://github.com/Ray-lea/Argus/issues/12))
- **折線顯示**：修正從最小化或系統匣還原視窗時，堆積資料擠在一起形成密集尖峰的問題。
- **處理程序清單**：修正按一下清單後出現閃爍文字游標的問題，保留直接輸入搜尋與中文輸入法支援。([#16](https://github.com/Ray-lea/Argus/issues/16))
- **更新安裝**：程式檔案使用中時顯示相關處理程序並支援重試，補充失敗步驟與錯誤碼，修正使用其他系統管理員帳戶授權後無法讀取更新診斷記錄的問題。

### 已知問題

- **程式碼簽章**：發行程式尚無 Windows 程式碼簽章，首次執行時 Windows SmartScreen 可能提示「未知的發行者」；應用程式內更新仍使用更新簽章驗證。

## [0.3.0](https://github.com/Ray-lea/Argus/compare/v0.2.0...v0.3.0) - 2026-10-22

新增執行新工作、檔案總管重新啟動與本機配備複製，完善處理程序分組與效能檢視，並改善 Windows 10 相容性。

### 破壞性變更

- **歷程記錄**：升級後，歷程記錄頁會從新記錄開始，當天的舊檔案會被替換。若需保留舊記錄，應先[備份歷程資料夾](https://github.com/Ray-lea/Argus/blob/main/docs/guide/README.md#历史)。

### 升級提示

- **安裝版**：透過安裝程式或應用程式內更新升級，會一併更新特殊權限服務與工作管理員取代副本。
- **免安裝版**：先結束舊版，再替換程式檔案。已安裝特殊權限服務時，在「設定 → 權限」按一下「更新服務」並授權。

### 新功能

- **執行新工作**：工具列新增入口，可開啟程式、資料夾、文件或網址，支援以系統管理員權限執行。
- **重新啟動檔案總管**：在處理程序頁以滑鼠右鍵按一下 Windows 檔案總管，即可選取「重新啟動」。
- **快速鍵**：按住 Ctrl 暫停重新整理，放開後繼續；處理程序頁可用 Alt+E 結束選取的處理程序。設定頁可檢視快速鍵說明。
- **處理程序分組**：依應用程式檢視分為應用程式、背景處理程序與 Windows 處理程序，群組標題可收合並顯示合計使用量。
- **快速搜尋**：在處理程序頁直接輸入即可搜尋，支援中文輸入法；篩選狀態以強調色標示。
- **本機配備**：詳細資料窗格預設常駐，可調整寬度。未選取處理程序時顯示硬體配備，支援隱藏與複製為文字。
- **CPU 頁面**：分為概觀與詳細資料，核心圖表隨視窗大小調整排列，重新排列時有平滑過渡。
- **GPU 頁面**：自動顯示有活動的引擎，亦可自行選取引擎、切換圖表配置及調整高度。
- **記憶體組成**：新增已修改記憶體，將游標停留於各項圖例圖示可檢視說明。
- **電池歷程**：歷程記錄頁新增電池電量折線與充放電功率，可與資源使用量對照檢視。
- **置頂與備註**：服務、啟動與連線頁支援透過快顯功能表置頂項目並新增備註。
- **視窗動畫**：最小化、還原及系統匣顯示與隱藏採用原位淡入淡出。
- **更新內容**：設定頁與對話方塊採用統一排版，支援英文說明，對話方塊高度隨視窗調整。
- **診斷記錄**：補充失敗步驟、錯誤碼、相關路徑及 CPU、顯示卡型號，以利問題回報。
- **關於頁**：新增專案首頁入口。

### 修正

- **CPU 統計**：修正短時間負載下，整體、各邏輯處理器及處理程序的 CPU 使用量偏低的問題。
- **Windows 10**：修正視窗背景透出桌面、系統設定視窗空白，以及處理程序磁碟讀寫資料缺失的問題。
- **工作管理員取代**：修正部分環境下啟用失敗、誤報程式正在啟動或結束的問題，補充安全軟體攔截提示。
- **核心感測器**：修正舊版 PawnIO 識別與升級失敗，以及驅動程式異常時顯示已啟用的問題。
- **啟動項目**：補齊封裝應用程式啟動項目的顯示、啟用與停用功能，修正名稱與狀態。
- **程式啟動**：修正使用其他系統管理員帳戶授權，或檔案總管已結束時，Argus 視窗開啟失敗的問題。
- **處理程序識別**：修正 WebView2 所屬應用程式識別、同名程式誤合併，以及暫停排序時分組錯誤的問題。
- **中文輸入**：修正切回處理程序頁後，輸入的第一個字遺失的問題。
- **折線顯示**：修正左側逐步截斷、游標停留時的圓點卡頓，以及暫停後折線跳動的問題，改善折線上限變化時的過渡。
- **頁面配置**：修正捲軸出現時，頁面與對話方塊配置跳動的問題。
- **歷程儲存**：修正讀取當天記錄失敗時，已記錄資料遺失的問題。
- **安全性強化**：更新基礎元件，並加強內嵌頁面載入外部內容的限制。

### 效能

- 改善處理程序清單捲動，減少背景重複重新整理及相關資源負擔。

### 已知問題

- **程式碼簽章**：正式憑證正在申請中，首次執行時 Windows SmartScreen 可能提示「未知的發行者」。

感謝 @kostyanp95 貢獻電池歷程記錄功能。

## [0.2.0](https://github.com/Ray-lea/Argus/compare/v0.1.0...v0.2.0) - 2026-10-18

本版本新增各處理程序的磁碟讀寫速率，可分別設定最小化與隱藏至系統匣時的重新整理間隔，改善應用程式內更新與快速鍵設定，並修正部分電腦執行一段時間後當機等問題。已安裝特殊權限服務時，應先閱讀「破壞性變更」。

### 破壞性變更

- **特殊權限服務需要更新**：本版本變更了 Argus 與特殊權限服務之間的通訊方式，0.1.0 的特殊權限服務無法搭配新版使用。未安裝特殊權限服務時不受影響。
- **透過安裝程式升級時**：應用程式內更新與直接執行安裝程式均屬於此方式。安裝程式會先關閉由工作管理員取代功能啟動、仍在執行的舊版 Argus，並在同一次系統管理員授權中一併更新特殊權限服務，無需另行操作。已開啟「取代系統工作管理員」時，取代功能會維持開啟，更新成功後按 Ctrl+Shift+Esc 即會開啟新版。
- **免安裝版升級須知**：已安裝特殊權限服務時，替換主程式後仍需手動更新服務。在新版 Argus 的提示方塊或「設定 → 權限」按一下「更新服務」並授權即可。安裝程式更新服務失敗時，亦依此方式處理。服務更新前，依賴服務的網路、磁碟讀寫與 CPU 感測器資料暫時無法取得，需要提高權限的管理操作可能失敗。已開啟「取代系統工作管理員」時，Ctrl+Shift+Esc 仍可能開啟舊版；更新服務會一併更新取代程式，並維持取代功能開啟。

### 新功能

- **各處理程序的磁碟讀寫**：處理程序頁新增「磁碟讀取」與「磁碟寫入」兩欄，顯示各處理程序每秒讀寫磁碟的資料量，並可排序；依應用程式分組時顯示群組合計，詳細資料窗格亦可檢視。I/O 欄也包含網路與裝置的讀寫，與這兩欄分開統計。Windows 11 24H2 及更新版本無需額外權限；更早的系統需啟用特殊權限服務或以系統管理員身分執行，特殊權限服務的授權說明已加入此項。暫時沒有讀值時顯示「—」，游標停留時可檢視原因。視窗較窄時仍保留這兩欄，表格可左右捲動，名稱欄固定於左側；因此，執行緒、控制代碼、PID 與 I/O 欄會比以往更早隱藏。
- **應用程式內更新**：從本版本開始，新版本下載完成並通過簽章驗證後，標題列右側會出現更新按鈕，系統匣圖示顯示圓點，右下角亦會提示一次，每個版本僅提示一次。免安裝版不會自動下載，發現新版本時即提示。更新對話方塊依類別列出目前版本至新版本之間各版本的更新內容，並註明各版本的變更項目數；更新內容與安裝套件一樣經過簽章驗證。以滑鼠右鍵按一下更新按鈕可選取「此版本不再提醒」。已下載的更新在重新啟動 Argus 後無需重新下載。
- **更新後顯示更新內容**：更新完成後首次開啟視窗時，顯示新版本的更新內容。如不需要，可在「設定 → 更新」關閉「更新後顯示更新內容」，之後僅在右下角提示已更新。同頁的「檢視本版本更新」可隨時開啟更新內容。
- **背景重新整理間隔**：最小化與隱藏至系統匣時的重新整理間隔可分別設定，可選 0.5 至 30 秒，預設為 5 秒，在「設定 → 資料與歷程」及首次啟動導覽中修改。設為短於 5 秒時，會先說明 CPU 使用量與耗電將增加；長於 5 秒時，歷程記錄的密度亦會降低。視窗回到前景時立即重新整理；背景間隔比前景的重新整理間隔長時，右下角會提示一次，可直接前往設定調整，亦可選擇不再提醒。
- **快速鍵設定**：可僅停用快速鍵並保留組合，重新啟用即恢復。錄製時即時顯示目前按住的按鍵，無法使用的組合會說明原因，亦可按一下「重設為預設值」。Ctrl+字母、Alt+字母等容易與其他程式衝突的組合，經確認後才會儲存。組合被其他程式占用時可直接重試；占用的程式結束後，再次顯示視窗時亦會自動重試。
- **CPU 運作時間**：精確至秒，例如「5 天 14:03:07」，隨每次重新整理更新。

### 修正

- **當機**：修正部分沒有可用 Intel 顯示卡的電腦上，Argus 執行一段時間後可能當機的問題。
- **設定遺失**：修正儲存設定後不久發生斷電或強制重新啟動時，設定可能遺失，導致首次啟動導覽再次出現、語言改回跟隨系統的問題。
- **自動啟動**：自動啟動時不再搶走前景視窗焦點。先前在按一下其他位置前，鍵盤輸入都會進入看不見的 Argus 視窗。隱藏至系統匣期間，介面停止在背景持續繪製，大幅降低介面的 CPU 與 GPU 使用量，記憶體用量減少一半以上。
- **自動啟動項目**：在透過 Ctrl+Shift+Esc 開啟的 Argus 中啟用「登入 Windows 時啟動」，啟動項目會指向已安裝的 Argus。已指向工作管理員取代副本的啟動項目，在從「開始」功能表等位置開啟一次新版 Argus 後會自動修正。
- **背景重新整理**：最小化或隱藏至系統匣時，實際重新整理間隔與設定一致。先前應每 5 秒重新整理一次，實際常為 6 秒，有時達到 10 秒。以標準權限執行並使用特殊權限服務時，從系統匣或最小化還原視窗後，處理程序頁的網路欄不再偶爾短暫消失。
- **視窗**：最大化時，右上角不再出現兩組重疊的按鈕；游標貼齊螢幕頂端邊緣亦可拖曳視窗。
- **安裝與解除安裝程式**：完成頁的「關閉」、解除安裝確認頁的「取消」及核取方塊所在列改為置中顯示，先前略為偏左。
- **安裝升級**：直接執行安裝程式升級時，一併關閉由 Ctrl+Shift+Esc 或舊自動啟動項目開啟、仍在執行的舊版 Argus，避免升級後啟動仍轉交舊版，無需事先從系統匣結束程式。
- **解除安裝**：解除安裝時一併關閉由 Ctrl+Shift+Esc 開啟、仍在執行的 Argus。先前該程式會留在背景，勾選「一併刪除設定、歷程記錄與記錄檔」後重新安裝，首次啟動仍不顯示導覽，且舊設定會被重新寫回。設定等資料未能全部刪除時，解除安裝程式會列出剩餘資料夾。
- **首次啟動導覽**：按住 Ctrl+Shift+Esc 開啟 Argus 時，持續按住的 Esc 不再直接關閉導覽並將其標示為已完成。
- **快速鍵錄製**：錄製時按下目前組合或較長時間按住按鍵，不再意外隱藏視窗。使用非美式鍵盤配置時，錄製的按鍵與實際觸發的按鍵一致。按 Shift+Backspace 或 Win+Backspace 不再誤清除快速鍵。
- **快速鍵組合**：新設定的組合必須包含 Ctrl、Alt 或 Win，F13–F24 等少數按鍵除外；不再接受 Shift+字母這類會影響輸入的組合，亦不接受 Ctrl+C、Alt+F4 等常用編輯與系統操作。已儲存的組合不受影響。
- **快速鍵**：修正部分數字鍵盤按鍵被註冊為其他按鍵的問題。變更快速鍵時，若儲存設定失敗，不再產生無法取消的額外快速鍵。註冊失敗的原因依介面語言顯示。首次啟動導覽中，快速鍵被占用或無法使用時，僅顯示原因並說明可在設定中變更。
- **取代系統工作管理員**：更新特殊權限服務時，取代功能維持開啟，所用的 Argus 會一併更新至新版，無需先還原 Windows 工作管理員再於更新後手動開啟。啟用失敗時會指出遭拒的步驟及可能原因，例如安全軟體攔截登錄修改。狀態顯示「已有其他設定」時，會列出具體設定。關閉取代功能後，即使 Process Explorer 等其他工具接管工作管理員，仍可更新或解除安裝特殊權限服務。啟用失敗不再於服務目錄留下多餘的 Argus 副本；先前遺留的副本會在升級、開啟或關閉取代功能、更新或解除安裝特殊權限服務時清理，正在執行的副本除外。
- **處理程序**：未選取任何項目時按一下「顯示詳細資料」，會提示先在清單中選取一項，先前按下時沒有回應。快顯功能表或確認方塊開啟時，狀態列不再顯示「游標位於清單上，暫停重新排序」，清單亦不會在確認方塊彈出時重新排序。游標停留在清單上時以快速鍵切換頁面，此提示不再殘留於其他頁面的狀態列。
- **折線圖**：游標停留於折線圖右側邊緣附近時，讀值圓點不再卡頓。
- **切換更新通道**：檢查或下載更新期間切換穩定版或測試版，會依新通道重新檢查，不再提供原通道的版本。
- **診斷記錄**：失敗記錄改為明確記載系統錯誤碼；先前在非英文系統上，幾乎一律記為 operation failed。啟動時會記錄特殊權限服務無法連線的原因，例如版本不相容或回應逾時。

### 效能

- **處理程序頁**：降低系統概況中各邏輯處理器使用率小條的繪製負擔。折線移動時，介面每影格提交至顯示卡的資料減少約三分之一；I/O 欄中 WebView2 的讀寫量主要來自這些資料，因此亦隨之下降。

### 已知限制

- **磁碟讀寫**：Windows 11 24H2 及更新版本的讀取方式僅在組建 26300 驗證過；更早的系統改由特殊權限服務或系統管理員權限讀取，尚未在這些系統上驗證。若兩欄持續顯示「—」，可附上診斷記錄回報，讀取失敗的原因會記錄其中。
- **程式碼簽章**：程式尚未進行程式碼簽章，首次執行時 Windows SmartScreen 可能提示「未知的發行者」。
- **其他**：其餘限制見 GitHub 上的[已知問題](https://github.com/Ray-lea/Argus/blob/main/docs/known-issues.md)文件。

## 0.1.0 - 2026-10-16

Argus 的首個公開版本。

### 功能

- **處理程序**：依應用程式、處理程序樹或清單檢視，依名稱排序時分為「應用程式」與「背景處理程序」兩段；顯示各處理程序的 CPU、記憶體、I/O 與 GPU 使用量，啟用特殊權限服務或以系統管理員身分執行時另含網路流量；支援搜尋、結束處理程序或整個處理程序樹，詳細資料窗格顯示命令列、使用者、完整性等級等，依應用程式分組時顯示整個應用程式的合計。
- **優先順序與效率模式**：透過快顯功能表設定，亦可建立規則，在程式每次啟動時自動套用。
- **效能**：CPU（各核心、效能核心與效率核心、時脈、溫度、功耗、閒置狀態）、記憶體、磁碟、網路、GPU（NVIDIA、AMD 與 Intel 顯示卡另有功耗瓦數）與電池；折線依螢幕更新率連續移動，隨視窗大小縮放，較少使用的資訊收納於可展開的卡片。
- **核心感測器（選用）**：在設定或首次啟動導覽中啟用後，經特殊權限服務與官方 PawnIO 驅動程式讀取 CPU 內部感測器，包括各核心溫度與電壓、功耗與限制狀態、AMD SMU 資料，以及支援主機板的風扇轉速、電壓與溫度。
- **服務與啟動項目**：啟動、停止服務及修改啟動類型；啟用或停用啟動項目，與系統工作管理員使用相同的開關。
- **連線與連接埠**：TCP 與 UDP 端點及其所屬處理程序，支援依連接埠精確搜尋及中斷 IPv4 TCP 連線。
- **檔案使用狀況**：將檔案或資料夾拖放至視窗，結合 Restart Manager 與控制代碼列舉尋找使用中的處理程序，涵蓋處理程序的目前目錄。
- **歷程回溯**：記錄最近 7 天的資源使用量，按一下任意時刻即可檢視當時使用量最高的處理程序。
- **常駐系統匣**：透過全域快速鍵 Ctrl+Alt+Esc 顯示或隱藏視窗，隱藏時資源使用量極低。
- **選用特殊權限服務**：經一次系統管理員授權後，以標準權限執行的介面亦可管理系統處理程序、自動套用規則、統計各處理程序網路流量、控制服務及中斷連線。
- **系統工作管理員取代**：可讓 Ctrl+Shift+Esc 等入口開啟 Argus，並附帶不依賴介面與服務的獨立還原程式。
- **應用程式內更新**：提供穩定版與測試版兩個通道，可選用 GitHub 加速 Proxy；僅安裝通過簽章驗證的版本。
- **外觀**：工具列兼作標題列，導覽列位於工具列下方或視窗左側；Mica 背景與系統強調色，淺色、深色佈景主題預設跟隨 Windows，亦可在設定中指定。
- **安裝與解除安裝**：單頁安裝介面，跟隨 Windows 的淺色或深色模式；已安裝舊版時原地升級，解除安裝時可選擇一併刪除設定、歷程記錄與記錄檔。
- **多語言與首次啟動導覽**：介面、系統匣與安裝程式支援簡體中文與英文，預設跟隨 Windows 顯示語言；首次啟動時引導完成語言、顯示與重新整理、系統匣常駐、更新等常用設定，並可直接安裝選用的特殊權限服務、啟用核心感測器或取代系統工作管理員。

### 已知限制

- 程式尚未進行程式碼簽章，首次執行時 Windows SmartScreen 可能提示「未知的發行者」。
- CPU 內部感測器需要啟用核心感測器（特殊權限服務與 PawnIO 驅動程式）；支援的處理器與主機板見[硬體資料](https://github.com/Ray-lea/Argus/blob/main/docs/guide/hardware-data.md#消费级硬件兼容范围)。
- 其他限制見[已知問題](https://github.com/Ray-lea/Argus/blob/main/docs/known-issues.md)。
