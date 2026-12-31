# 更新日志

**简体中文** · [繁體中文](zh-TW.md) · [English](en-US.md) · [Español](es-ES.md) · [Deutsch](de-DE.md) · [日本語](ja-JP.md) · [한국어](ko-KR.md) · [Français](fr-FR.md) · [Русский](ru-RU.md) · [Türkçe](tr-TR.md) · [Português (Brasil)](pt-BR.md) · [Italiano](it-IT.md) · [עברית](he-IL.md) · [Українська](uk-UA.md) · [العربية](ar-SA.md)

Argus 各版本的用户可见变更。版本号遵循[语义化版本](https://semver.org/lang/zh-CN/)；本文件由 `pnpm release` 根据 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/v1.0.0/) 提交信息生成，发布说明取自对应条目，其他语言的版本由本文件逐条翻译而来。

## [0.10.1](https://github.com/Ray-lea/Argus/compare/v0.10.0...v0.10.1) - 2026-12-29

v0.10.1 可以直接在预览上编排桌面监控和任务栏监控：拖动读数自由分组，单独更改图形、颜色与间距，并保存自己的样式。更多处理器、主板、内存和固态硬盘可查看风扇转速、温度、时序与健康读数。

本版修复了首次启动引导的下拉列表无法选择、通知被对话框挡住，以及部分电脑无法安装或卸载特权服务的问题。查看新增的硬件读数前，请先阅读“升级提示”。

### 新功能

- **在预览上编辑监控**：在监控编辑窗口中单击预览里的读数，即可改名、调整顺序或移除。设置分为六页，可用上方的标签直接切换。“撤销”和“重做”（Ctrl+Z、Ctrl+Y）可收回或恢复最近 60 步更改，“常用组合”可一次换成一组读数。
- **读数分组**：拖动读数可将其放入其他组或单独成组，不同设备的读数也可同组。磁盘的读写与网络的收发可拆成两项，分别排序。在“顺序与分组”页单击“按设备”或“按用途”，可重新排列全部读数。
- **图形、颜色与我的样式**：图形、背景、对齐与颜色可以单独更改，也可以只为一组或一项读数设定。桌面监控的磁贴新增“侧边曲线”和“圆环”。调整后的外观可存为“我的样式”，两个监控各最多 12 个。（[#1056](https://github.com/Ray-lea/Argus/issues/1056)）
- **字体与数值格式**：桌面监控也可更换字体与数值格式。两个监控的数值格式均新增“等宽”，以三位有效数字显示速率，减少宽度变化。
- **间距与分隔**：两个监控的间距均可选择“紧凑”“标准”或“宽松”，也可逐项调整。任务栏监控的组之间可显示细线或圆点。（[#986](https://github.com/Ray-lea/Argus/issues/986)、[#993](https://github.com/Ray-lea/Argus/issues/993)、[#1074](https://github.com/Ray-lea/Argus/issues/1074)）
- **监控名称**：清空名称后，监控上不再显示该名称，单击“恢复默认”可改回。任务栏监控中，网络的接收与发送、磁盘的读取与写入可分别命名。（[#1054](https://github.com/Ray-lea/Argus/issues/1054)）
- **反馈读数异常**：某项硬件读数有误或缺失时，在“关于 → 硬件适配”中单击“反馈读数异常”，可为该项读数生成报告。硬件适配报告可选择“主问题”，单击“复制并打开表单”即可前往 GitHub 粘贴提交。

### 设备适配

- **双路至强**：至强 E5-2600 v3、v4 和 Gold 6242R 等双路平台可按插槽查看封装温度和每核读数，还可查看两颗处理器的合计封装功耗。（[#953](https://github.com/Ray-lea/Argus/issues/953)、[#1003](https://github.com/Ray-lea/Argus/issues/1003)、[#1120](https://github.com/Ray-lea/Argus/issues/1120)）
- **锐龙移动处理器**：部分锐龙 7045HX、8040HX 系列处理器可查看功耗限制、供电、内存频率，以及每核温度、功耗和 C 状态驻留率。（[#1023](https://github.com/Ray-lea/Argus/issues/1023)、[#1033](https://github.com/Ray-lea/Argus/issues/1033)、[#1077](https://github.com/Ray-lea/Argus/issues/1077)、[#1086](https://github.com/Ray-lea/Argus/issues/1086)）
- **锐龙 AI 9 HX 470**：部分固件支持查看 PPT、TDC、EDC 的上限和使用率。PPT 当前值与同期封装功耗相符时，才显示该值及使用率。（[#1073](https://github.com/Ray-lea/Argus/issues/1073)）
- **内存时序**：锐龙 7 6800HS 和锐龙 AI 9 HX 370 可查看 LPDDR5 实时时序，酷睿 i7-8550U、i7-10710U 等移动处理器可查看 LPDDR3 实时时序。（[#1037](https://github.com/Ray-lea/Argus/issues/1037)、[#1045](https://github.com/Ray-lea/Argus/issues/1045)、[#1052](https://github.com/Ray-lea/Argus/issues/1052)、[#1062](https://github.com/Ray-lea/Argus/issues/1062)、[#1113](https://github.com/Ray-lea/Argus/issues/1113)）
- **微星主板风扇**：使用 NCT6687D、NCT6687D-R 芯片的部分微星主板可查看风扇转速，按固件启用的通道读取，最多 16 路。（[#866](https://github.com/Ray-lea/Argus/issues/866)、[#976](https://github.com/Ray-lea/Argus/issues/976)）
- **其他主板风扇**：使用 NCT6701D、IT8613E、IT8638E、IT8689E 或 IT8696E 芯片的主板可查看风扇转速，风扇按硬件通道编号显示。（[#1015](https://github.com/Ray-lea/Argus/issues/1015)、[#1017](https://github.com/Ray-lea/Argus/issues/1017)、[#1018](https://github.com/Ray-lea/Argus/issues/1018)、[#1022](https://github.com/Ray-lea/Argus/issues/1022)、[#1052](https://github.com/Ray-lea/Argus/issues/1052)）
- **三星和闪迪固态硬盘**：三星 PM851a mSATA 1 TB，以及部分闪迪 SSD PLUS 240 GB、Ultra Plus 128 GB 和 CloudSpeed Gen II 可查看剩余寿命和累计读写量。（[#979](https://github.com/Ray-lea/Argus/issues/979)、[#1010](https://github.com/Ray-lea/Argus/issues/1010)、[#1064](https://github.com/Ray-lea/Argus/issues/1064)、[#1093](https://github.com/Ray-lea/Argus/issues/1093)）
- **慧荣主控固态硬盘**：金泰克 tigo SSD 120GB、ROMSIA A400128G 及部分标为“SSD 1TB”或“SATA SSD”的硬盘可查看剩余寿命和累计读写量，具体读数取决于固件版本。（[#974](https://github.com/Ray-lea/Argus/issues/974)、[#1007](https://github.com/Ray-lea/Argus/issues/1007)、[#1020](https://github.com/Ray-lea/Argus/issues/1020)、[#1094](https://github.com/Ray-lea/Argus/issues/1094)）
- **其他 SATA 固态硬盘**：致态 SC001 XT 2 TB、HPE MK0800GCTZB、群联 SSO512GTLC9-SBC-4 和长城 GW500 240GB 的部分固件可查看剩余寿命、温度和通电时间。群联这款硬盘还可查看累计写入量，长城这款硬盘还可查看累计读写量。（[#1063](https://github.com/Ray-lea/Argus/issues/1063)、[#1099](https://github.com/Ray-lea/Argus/issues/1099)、[#1100](https://github.com/Ray-lea/Argus/issues/1100)、[#1121](https://github.com/Ray-lea/Argus/issues/1121)）

### 修复

- **下拉列表**：首次启动引导和“运行新任务”中的下拉列表可正常展开和选择。（[@purusfons](https://github.com/purusfons) [#1006](https://github.com/Ray-lea/Argus/pull/1006)、[#1025](https://github.com/Ray-lea/Argus/issues/1025)）
- **通知**：对话框打开时，通知显示在对话框上方，通知中的按钮可正常单击。（[@BassemZouari](https://github.com/BassemZouari) [#1026](https://github.com/Ray-lea/Argus/pull/1026)、[#1024](https://github.com/Ray-lea/Argus/issues/1024)）
- **列表按键**：单击进程、服务、启动或连接页的一行后，方向键、Home、End 和翻页键不再失灵，也不再误折叠分类。（[@qetqet910](https://github.com/qetqet910) [#1083](https://github.com/Ray-lea/Argus/pull/1083)、[#995](https://github.com/Ray-lea/Argus/issues/995)）
- **特权服务与卸载**：曾在 0.5 或更早版本中开启任务管理器替换的电脑，可正常安装、更新特权服务和开启管理员启动。其他程序占用上级文件夹时，卸载不再因此失败。（[#1030](https://github.com/Ray-lea/Argus/issues/1030)）
- **设置文件**：启动时设置文件无法解析且备份失败的情况下，保留原文件，不再用默认设置覆盖。（[@kiko-love](https://github.com/kiko-love) [#997](https://github.com/Ray-lea/Argus/pull/997)）
- **历史磁盘读写量**：修正进程中途退出时，历史记录中的磁盘读写量偏高的问题。（[@kiko-love](https://github.com/kiko-love) [#1001](https://github.com/Ray-lea/Argus/pull/1001)）
- **历史 NPU 利用率**：较早的历史记录合并为每分钟一条时，保留 NPU 利用率高的进程。同时使用多块显卡的进程也不再缺少 NPU 利用率。（[@thejesh23](https://github.com/thejesh23) [#1091](https://github.com/Ray-lea/Argus/pull/1091)）
- **启动页列宽**：启动页出现横向滚动条后，仍可拖动分隔线拉宽列。（[@LDH1103](https://github.com/LDH1103) [#1065](https://github.com/Ray-lea/Argus/pull/1065)、[#1058](https://github.com/Ray-lea/Argus/issues/1058)）
- **连接页**：同一进程在同一端点上有多个连接时，可逐行选中。（[@Plastic-time](https://github.com/Plastic-time) [#888](https://github.com/Ray-lea/Argus/pull/888)）
- **残留进程提醒**：Git 的后台文件监视器不再被误报为残留进程。（[@MTamas831](https://github.com/MTamas831) [#1105](https://github.com/Ray-lea/Argus/pull/1105)、[#1080](https://github.com/Ray-lea/Argus/issues/1080)）
- **内存盘**：性能页将 Romex 内存盘的类型显示为“内存盘”。（[@Renakoni](https://github.com/Renakoni) [#961](https://github.com/Ray-lea/Argus/pull/961)、[#955](https://github.com/Ray-lea/Argus/issues/955)）
- **俄语界面**：搜索设置和组件时，输入 е 也能找到含 ё 的条目。桌面监控中“Выкл.”等缩写词的句点不再与单词分开。（[@hayxe1](https://github.com/hayxe1) [#932](https://github.com/Ray-lea/Argus/pull/932)）
- **任务栏监控**：同一设备的相邻读数从新的一列开始，GPU 利用率与温度等读数上下对齐，监控的宽度可能随之变化。“大数字”样式的名称在数值上方居中显示，速率的箭头紧靠数值，曲线不再超出卡片的圆角。（[@DearVa](https://github.com/DearVa) [#1048](https://github.com/Ray-lea/Argus/pull/1048)）
- **桌面监控**：“矩阵”样式中，每组首项之后的读数逐列靠右对齐。“磁贴”中的读数按编辑窗口中的顺序排列，不再把温度提到最前。对调读写或收发的先后后，所有样式均按新的顺序显示。

### 其他

- **从托盘打开**：设置说明补充，单击任务栏监控打开已隐藏的窗口时，同样按“从托盘打开”选择页面。（[@Renakoni](https://github.com/Renakoni) [#963](https://github.com/Ray-lea/Argus/pull/963)、[#690](https://github.com/Ray-lea/Argus/issues/690)）

### 升级提示

- **特权服务**：处理器、主板与内存的新增读数由特权服务提供，请将其一并更新到本版，并开启“设置 → 权限 → 内核传感器”。安装版升级时会更新已安装的服务。使用免安装版，或服务未随安装版更新时，在“设置 → 权限 → 特权服务”中单击“更新服务”。
- **监控设置**：升级后沿用原有的样式、读数与顺序，已开启的“紧凑布局”改为“间距”中的“紧凑”。降级到 0.10.0 或更早版本后，分组、单独设定与“我的样式”等新增设置不再生效，在旧版中更改任何设置后都会丢失。

## [0.10.0](https://github.com/Ray-lea/Argus/compare/v0.9.2...v0.10.0) - 2026-12-27

v0.10.0 可以在核心图上为进程选择 CPU 核心，也可以用规则在程序启动时自动应用。进程、服务、启动与连接页新增按字段搜索。桌面监控新增“磁贴”与“矩阵”样式，任务栏监控新增紧凑布局，两个监控都可在独立窗口中边改边看。

本版还支持查看进程的 NPU 利用率、试用社区语言插件和断点续传更新安装包。使用特权服务或从旧版升级时，请先阅读“破坏性变更”和“升级提示”。

### 破坏性变更

- **旧版升级**：v0.8.0 及之后版本可直接升级。使用 v0.7.0 或更早版本时，即使收到新版提示，也请先手动下载并运行 [v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2)。使用安装版时，先安装并启动一次 v0.9.2，再升级到本版。
- **特权服务协议**：通信协议从第 14 版升至第 15 版。服务同时核对授权账户和程序文件。更新服务前，依赖服务的读数暂时缺失，手动操作与规则按 Argus 自身的权限执行。

### 新功能

- **进程分组**：“设置 → 语言与外观 → 按类型分组进程”新增“始终分组”和“不分组”。在“按应用”和“列表”视图中，选择“始终分组”后，按 CPU、内存等列排序也会保留“应用”“后台进程”和“Windows 进程”三组，分别在组内排序。“按应用”视图的表头和分类标题同时显示进程数与条目数。（[@huxc573](https://github.com/huxc573) [#828](https://github.com/Ray-lea/Argus/pull/828)、[#437](https://github.com/Ray-lea/Argus/issues/437)）
- **按字段搜索**：进程、服务、启动与连接页的搜索框可补全字段名和可选值。用空格组合条件，用 `|` 匹配任一组条件。例如，在进程页输入 `user:system name:svchost`，可查看由 SYSTEM 账户运行的 svchost 进程。（[@kkkklooooo](https://github.com/kkkklooooo) [#862](https://github.com/Ray-lea/Argus/pull/862)）
- **进程列与资源值**：在“选择列”中可显示“用户名”“CPU 核心”和读写速率合计的“磁盘”列。右键单击表头，打开“资源值”，可为各项资源分别选择“百分比”或“数值”。（[#282](https://github.com/Ray-lea/Argus/issues/282)、[#286](https://github.com/Ray-lea/Argus/issues/286)）
- **复制进程信息**：在进程详细信息面板顶部，可选中并复制窗口标题、进程名与公司名。（[@Xiasts](https://github.com/Xiasts) [#923](https://github.com/Ray-lea/Argus/pull/923)、[#892](https://github.com/Ray-lea/Argus/issues/892)）
- **取消选择**：在服务、启动、连接和历史页，再次单击选中的行即可取消选择。
- **CPU 核心与进程规则**：在进程右键菜单的“优先级与核心”中，可在核心图上逐个选择逻辑处理器，用 CPU 集指定优先使用的核心，或用 CPU 相关性限制可用核心。“更多操作 → 进程规则”在独立窗口打开，可在程序启动时自动设置核心、I/O 优先级和内存优先级。
- **本机回环流量**：进程的网络速率不再计入本机程序之间的通信。在“选择列”中勾选“本机回环”，可单独查看这部分流量。
- **NPU 利用率**：进程页可查看各进程的 NPU 利用率和最忙的 NPU 引擎。历史页可回看 NPU 利用率，桌面监控和任务栏监控也可添加这项读数。
- **导航栏与概况带**：侧边导航栏可以拖得更窄，继续拖动边缘可收起为图标，再向外拖动可重新展开。拖动进程概况带下沿可调整高度或隐藏。单击状态栏中的读数可查看对应的资源详情。
- **监控编辑窗口**：在“组件”页编辑桌面监控或任务栏监控时，预览固定在独立窗口上方。可逐个拖动磁盘调整顺序，也可关闭指针停留时弹出的读数卡片。
- **桌面监控与任务栏监控**：桌面监控新增“磁贴”和“矩阵”样式，可调整宽度、缩放和背景不透明度，并为设备和读数命名。任务栏监控的“外观 → 布局”新增“紧凑布局”，可缩小间距和内边距，保留原有字号。
- **托盘图标**：在首次启动引导或“组件 → 托盘 → 显示指标”中，除了 CPU 还可选择内存、GPU、显存、磁盘活动时间或 NPU。选择“走势”“占比”“数字”或“奔跑”后，图标随所选指标变化。
- **分页文件用量**：性能页的内存视图在“已提交”下方显示分页文件用量。指针停在“已提交”上时，可查看提交限制的组成与峰值。（[@kamilmirza](https://github.com/kamilmirza) [#613](https://github.com/Ray-lea/Argus/pull/613)、[#594](https://github.com/Ray-lea/Argus/issues/594)）
- **多核视图**：右键单击 CPU 图表，取消勾选“显示每核指标”，可隐藏各逻辑处理器的编号、频率和利用率。修复首次打开多核视图时图表过窄的问题。（[#890](https://github.com/Ray-lea/Argus/issues/890)）
- **硬件适配**：部分处理器、主板、内存、固态硬盘与 USB 硬盘盒缺少读数时，可在对应位置查看原因并生成适配报告。更多 SATA 固态硬盘可显示剩余寿命和累计读写量。（[#622](https://github.com/Ray-lea/Argus/issues/622)、[#739](https://github.com/Ray-lea/Argus/issues/739)）
- **意大利语与语言插件**：界面、安装程序和更新日志新增意大利语。在“设置 → 语言与外观 → 语言插件”中可添加社区提供的 `.argusplugin` 文件，试用新语言或替换内置译文。15 秒内未单击“保留”时自动恢复原来的语言。（[@Andreito08](https://github.com/Andreito08) [#650](https://github.com/Ray-lea/Argus/pull/650)、[#519](https://github.com/Ray-lea/Argus/issues/519)）
- **AI 访问**：只读 MCP 新增 `get_process_history` 工具，可查询单个进程在一段时间内的 CPU、内存、磁盘、网络、GPU 与 NPU 读数。（[@santoshtanugula](https://github.com/santoshtanugula) [#845](https://github.com/Ray-lea/Argus/pull/845)、[#773](https://github.com/Ray-lea/Argus/issues/773)）
- **更新下载**：“设置 → 更新 → 下载线路”默认自动选择线路，也可选择“仅使用官方镜像”。安装包下载中断后，重新检查更新可从断点继续。每次安装前同时校验 Minisign 和 ML-DSA-65 两份签名。
- **官方来源**：首次启动引导的第一步说明 Argus 开源免费，并列出 argustask.com 与 GitHub 仓库两处官方下载来源。“关于”页的 QQ 群入口改用新群。

### 性能

- **历史页与内存占用**：连续缩放历史曲线时减少了卡顿，切换页面后会释放闲置的内存。在开发构建的 90 分钟混合使用对照中，专用工作集的中位数从 96.5 MiB 降至 88.8 MiB。
- **程序体积**：x64 免安装版的程序文件从 63.7 MB 减至约 42.7 MB，安装包从 16.0 MB 减至约 13.8 MB，主要来自修复 0.9.0 起程序体积的异常增长。

### 修复

- **按应用归组**：修复保留隐藏主窗口的独立程序被合并到启动器下的问题，并修正打包应用与终端进程的归组。WebView2 等辅助进程仍随所属应用显示。（[@YrFnS](https://github.com/YrFnS) [#904](https://github.com/Ray-lea/Argus/pull/904)、[#875](https://github.com/Ray-lea/Argus/issues/875)、[#840](https://github.com/Ray-lea/Argus/issues/840)、[#909](https://github.com/Ray-lea/Argus/issues/909)）
- **扩选进程**：最后一组折叠时，按 Shift+↓ 扩选会停在最后一个可见项，避免误选整个列表。（[@hayxe1](https://github.com/hayxe1) [#934](https://github.com/Ray-lea/Argus/pull/934)）
- **文字与图标**：修复局部刷新后静止的文字和图标逐渐变模糊的问题，补全应用和服务主机图标。（[#842](https://github.com/Ray-lea/Argus/issues/842)）
- **详细信息面板与动画**：选中、切换或取消选中进程时，详细信息面板在原位淡入淡出，列表不再左右移动或留下空白。双击分隔条时平滑恢复面板宽度和 GPU 图表比例，切换到历史页后曲线不再跳动。
- **性能页与表格**：性能页中过长的设备名称自动换行，窄窗口中的 CPU 详情表格可横向滚动。提高表格主要文字的对比度。在阿拉伯语和希伯来语界面中，单元格内容与表头对齐到同一侧。
- **锁屏与远程桌面**：桌面窗口管理器退出期间不再持续泄漏句柄。锁屏或熄屏时暂停绘制，远程桌面会话在本机熄屏后仍可继续采样。（[@SuzumiyaHaruhi719](https://github.com/SuzumiyaHaruhi719) [#825](https://github.com/Ray-lea/Argus/pull/825)、[#674](https://github.com/Ray-lea/Argus/issues/674)、[#786](https://github.com/Ray-lea/Argus/issues/786)）
- **任务管理器与资源管理器**：从任务管理器入口可直接唤醒常驻的 Argus。重启资源管理器时，等任务栏就绪后再提示成功。（[#929](https://github.com/Ray-lea/Argus/issues/929)）
- **桌面监控**：修复更改分辨率或缩放比例后桌面监控显示不全的问题。磁盘读写与网络收发读数的位置保持固定，不再随速率变化移动。（[#846](https://github.com/Ray-lea/Argus/issues/846)）
- **任务栏监控**：资源管理器无响应时重新开启监控，监控不再缺失或状态错乱。读数卡片不再随应用数量变化而移动。“胶囊”和“大数字”样式的数值改为靠右对齐。
- **托盘与快捷面板**：“从托盘打开”设为“打开默认页面”时，从快捷面板、读数卡片或监控菜单打开的页面不再被默认页面覆盖。快捷面板完整显示已用内存和内存总量。
- **进程网络流量**：持续丢失网络事件且没有流量读数时自动重试，多个管理员会话不再互相中断采集。以管理员身份运行时，历史页会说明事件跟踪名额不足的情况。（[@Renakoni](https://github.com/Renakoni) [#907](https://github.com/Ray-lea/Argus/pull/907)、[#867](https://github.com/Ray-lea/Argus/issues/867)）
- **历史记录**：熄屏期间暂停采样的时段标为“无记录”。修正夏令时切换当天输入的时间相差一小时的问题。（[@Renakoni](https://github.com/Renakoni) [#910](https://github.com/Ray-lea/Argus/pull/910)、[#870](https://github.com/Ray-lea/Argus/issues/870)）
- **历史页进程列表**：指针停在实时进程列表上时暂停排序，便于选中目标进程。（[@santoshtanugula](https://github.com/santoshtanugula) [#830](https://github.com/Ray-lea/Argus/pull/830)、[#816](https://github.com/Ray-lea/Argus/issues/816)）
- **CPU 频率**：修正启用 Hyper-V 或 VBS 的 x64 电脑上的频率换算偏差，以及后台刷新间隔较长时每核读数缺失的问题。
- **显卡与 NPU**：修复部分 AMD NPU 缺少读数和部分 Radeon PRO W 显卡型号显示不全的问题。显卡风扇停转时显示 0 RPM。（[@luoshuijs](https://github.com/luoshuijs) [#811](https://github.com/Ray-lea/Argus/pull/811)、[#752](https://github.com/Ray-lea/Argus/issues/752)、[#524](https://github.com/Ray-lea/Argus/issues/524)、[@Kiwi0-0iwiK](https://github.com/Kiwi0-0iwiK) [#798](https://github.com/Ray-lea/Argus/pull/798)、[#797](https://github.com/Ray-lea/Argus/issues/797)）
- **NVIDIA 驱动**：使用 32.0.15.6624 版驱动时，跳过可能在唤醒时引发崩溃的 NVML 查询。更新驱动并重启 Argus 后，可恢复板卡功耗等读数。（[#765](https://github.com/Ray-lea/Argus/issues/765)）
- **硬盘寿命与传感器**：修正部分固件版本的 ADATA SU650 剩余寿命读数，以及 12 种 AMD SMU 传感器表的读取范围。（[@YrFnS](https://github.com/YrFnS) [#694](https://github.com/Ray-lea/Argus/pull/694)、[#666](https://github.com/Ray-lea/Argus/issues/666)）
- **启动项**：过长的启动命令不再阻塞后续条目。程序文件已不存在的启动项显示完整路径，不再在空格处截断。（[@clemensjl](https://github.com/clemensjl) [#770](https://github.com/Ray-lea/Argus/pull/770)、[#760](https://github.com/Ray-lea/Argus/issues/760)）
- **启动页与服务页**：启动页按状态排序时，切换开关后该项留在原位，指针移开列表后再重新排序。更改服务的启动类型后，列表不再偶尔显示旧值。
- **文件对话框与文件占用**：修复文件对话框偶尔未显示、主窗口却无法操作的问题。结束占用进程后立即重新检查文件。（[#868](https://github.com/Ray-lea/Argus/issues/868)、[#903](https://github.com/Ray-lea/Argus/issues/903)）
- **设置定位**：从进程页或历史页打开指定设置时，自动滚动到目标卡片并高亮。（[@Plastic-time](https://github.com/Plastic-time) [#886](https://github.com/Ray-lea/Argus/pull/886)、[#747](https://github.com/Ray-lea/Argus/issues/747)）
- **文字输入与设置保存**：取消输入法组字时恢复原来选中的文字。修复配置文件中的导出时间无效时导入会使程序退出，以及设置文件被短暂占用时保存失败的问题。
- **清理免安装版**：选择删除数据后，退出 Argus 时不再重新生成设置文件夹。
- **应用内更新**：切换界面语言后，已下载的安装包不再偶尔需要重新下载，更新状态与实际进度保持一致。移除已失效的加速代理 ghfast.top，原先使用它的设置改用 gh-proxy.com。
- **重新启动与退出**：重新启动 Argus 时不再偶尔多等约 20 秒。退出期间开始的磁盘读取不再被误认为异常，下次启动后仍会自动读取该磁盘。
- **AI 访问的进程读数**：尚未采集的读数返回空值。按程序合并进程时，大小写不同的非英文名称不再分成多组。（[@La2o](https://github.com/La2o) [#775](https://github.com/Ray-lea/Argus/pull/775) [#776](https://github.com/Ray-lea/Argus/pull/776)）

### 其他

- **界面框架与编译工具**：GPUI Kit 组件升级到 1.1.0，Rust 升级到 1.101.0。无需额外操作。
- **Star 提醒**：移除设置中的“Star 提醒”开关。在提醒卡片上选择“不再提醒”，即可停止提醒。

### 升级提示

- **特权服务**：安装版升级时会一并更新已安装的服务。更换免安装版或服务未随安装版更新时，请从本地磁盘运行新版，在“设置 → 权限 → 特权服务”中单击“更新服务”并完成管理员授权。退出仍在运行的旧副本，改用与服务匹配的新版。
- **任务栏监控位置**：Windows 11 任务栏按钮居中时，监控默认显示在任务栏左侧。旧版设置无法区分手动选择的“托盘旁”与默认值，升级后也会移到左侧。要放回托盘旁，请在任务栏监控编辑窗口的“位置”页中选择“托盘旁”。
- **历史数据**：升级前记录的网络流量仍包含本机回环。降级前请备份设置文件和历史目录，旧版可能无法读取新版写入的历史记录与进程观察记录。
- **AI 访问**：Argus 与 AI 客户端所启动的 `argus.exe --mcp` 之间的通信协议已更新。升级后如提示版本不一致，请重新启动 Argus，并确认 AI 客户端配置中的程序路径指向正在使用的版本。尚未采集的进程读数现在返回 `null`，按数值处理结果的脚本需要兼容空值。

## [0.9.2](https://github.com/Ray-lea/Argus/compare/v0.9.1...v0.9.2) - 2026-12-21

v0.9.2 新增进程名称旁的标识、数字签名校验、进程页的“分布”视图与任务栏监控的“双排曲线”样式，并改善了滚轮与触控板的滚动手感。本版还降低了部分主板开启内核传感器后整机卡死的风险，并修复了多种任务栏布局下任务栏监控的位置。使用特权服务或 AI 访问时，请先阅读“升级提示”。

### 新功能

- **进程名称旁的标识**：进程页在名称后标出“32 位”“未响应”“未签名”与“签名无效”，并用盾牌标出用户会话中以管理员身份运行的非系统进程；分组内任一进程符合时，整组显示对应标识，悬停可查看原因。可在“设置 → 语言与外观 → 名称旁的标识”中展开四个开关逐项关闭，默认全部开启，两种签名标识共用“数字签名”开关。
- **历史与进程观察中的标识**：历史页与进程观察页也显示 32 位与数字签名标识。查看过去的记录或观察的程序未运行时，标识取自 Argus 上次见到同名程序时的状态。
- **数字签名校验**：Argus 在后台离线校验程序文件的数字签名，不查询证书吊销状态；需要读取整个文件时，处理器繁忙则推迟校验。校验结果在本机最多缓存 30 天。进程页新增可选列“数字签名”，详细信息面板的“版本与签名”一节与 AI 访问的 `get_process` 可查看签名状态与经验证的签名者。
- **分布视图**：进程页新增“分布”视图，以矩形面积比较各程序的 CPU 或内存占用，也可左右或上下并列查看两项。分组、名称、搜索与筛选沿用“按应用”视图，较小的块合并为“其他”。单击程序所在的块即选中对应的行，悬停可查看名称、数值与进程数。（[@Dynesshely](https://github.com/Dynesshely) [#467](https://github.com/Ray-lea/Argus/pull/467)）
- **滚动与触控板手势**：滚轮连续滚动时速度更均匀，停转后更快停稳。用触控板或触摸屏滑过进程、服务等列表以及设置页、组件页与关于页的两端时，内容会回弹；历史图表支持双指捏合缩放与左右滑动平移。关闭“界面动画”后，滚轮与翻页键直接滚到目标位置，不再滑行。（[#582](https://github.com/Ray-lea/Argus/issues/582)）
- **历史页的键盘操作**：历史页进程表支持用 ↑ ↓ 选择进程，按 Enter 与双击效果相同；屏幕阅读器可跟随当前选择。
- **双排曲线样式**：任务栏监控新增“双排曲线”样式：名称与数值排成两行，文字背后画出各项读数最近 40 次采样的曲线。曲线随阈值变色；任务栏较矮时按“标签”样式显示，垂直任务栏上按“曲线”样式显示。（[@Nnnnn-xx](https://github.com/Nnnnn-xx) [#506](https://github.com/Ray-lea/Argus/pull/506)、[#505](https://github.com/Ray-lea/Argus/issues/505)）
- **关闭窗口与后台运行**：“关闭窗口时保留在托盘”改名为“关闭窗口后继续在后台运行”，两种后台刷新间隔分别注明何时生效。关闭此项且任务栏监控或桌面监控正在显示时，关闭窗口前先询问：选择“继续运行”会开启此项并把窗口关闭到后台；勾选“不再询问”并选择“仍然退出”后，以后关闭窗口直接退出。（[#701](https://github.com/Ray-lea/Argus/issues/701)、[#731](https://github.com/Ray-lea/Argus/issues/731)）
- **检查更新**：关于页新增“检查更新”按钮，发现新版本时直接打开更新对话框。更新对话框与更新内容的末尾新增“前往官网查看全部更新日志”。关闭自动检查更新后，“有新版本时发送通知”变淡，并注明只在单击“检查更新”后提示新版本。（[#729](https://github.com/Ray-lea/Argus/issues/729)）
- **任务管理器入口淡入**：“设置 → 动画”新增“任务管理器入口淡入”，默认关闭。开启后，经 Ctrl+Shift+Esc、任务栏右键菜单等任务管理器入口打开窗口时也淡入；此项从属于“窗口过渡动画”，后者关闭时随之收起。
- **免安装版的系统组件**：免安装版在启用特权服务、管理员运行、内核传感器或任务管理器替换前提示相关风险，并提供“改用安装版”入口。“设置 → 权限”与关于页新增“移除免安装版”：单击“清理系统组件”，可恢复 Windows 任务管理器、卸载特权服务，并移除当前账户的管理员运行与开机自启，只需一次管理员授权，还可选择同时删除应用数据。
- **定时计划任务**：启动页新增“触发器”列，除登录与开机时触发的任务外，还列出按“定时”“每天”“每周”或“每月”触发的非系统计划任务。AI 访问返回的启动项也包含触发器。（[@nako-ruru](https://github.com/nako-ruru) [#705](https://github.com/Ray-lea/Argus/pull/705)、[#489](https://github.com/Ray-lea/Argus/issues/489)）
- **进程搜索与列合计**：进程页的搜索同时匹配完整命令行，便于区分多个 node、python 等同名进程；仅由数字组成的关键字不匹配命令行。“网络接收”与“网络发送”列的列头显示全部进程的合计。（[@std-external](https://github.com/std-external) [#605](https://github.com/Ray-lea/Argus/pull/605)、[@Kiwi0-0iwiK](https://github.com/Kiwi0-0iwiK) [#734](https://github.com/Ray-lea/Argus/pull/734)、[#603](https://github.com/Ray-lea/Argus/issues/603)、[#733](https://github.com/Ray-lea/Argus/issues/733)）
- **按网卡查询历史**：AI 访问的 MCP 工具 `get_history_series` 新增 `adapter` 参数，可按网卡的完整名称查询其接收与发送速率的历史。多张网卡同名时，可改用 `list_history_metrics` 返回的指标键查询。（[@Majkey25](https://github.com/Majkey25) [#636](https://github.com/Ray-lea/Argus/pull/636)）
- **一次性操作提示**：详细信息面板中“本机配置”上方的操作提示改为一次性提示，单击关闭按钮后不再显示。此前收起过这些提示的，升级后不再显示。
- **卸载时的 PawnIO 说明**：本机装有 PawnIO 驱动时，卸载完成页说明该驱动可能由其他硬件监控软件共用，未随 Argus 卸载；不再需要时，可在 Windows 的“设置 → 应用”中单独卸载。（[#617](https://github.com/Ray-lea/Argus/issues/617)）

### 修复

- **内核传感器的硬件探测**：调整部分主板的传感器探测方式，降低开启“内核传感器”后整机卡死的风险（已知 Intel X99 平台出现过）。检测 ITE Super I/O 芯片时保留其已有的配置模式，Intel X99、X299、W790 等平台不再扫描芯片组总线上的内存温度传感器。首次探测后 3 分钟内特权服务意外中断时，同一版本此后跳过该探测，更新 Argus 或重新安装服务后再试。
- **现代待机与意外断电**：现代待机设备熄屏或系统挂起期间，暂停采样、内核传感器轮询、托盘更新与任务栏监控，恢复后重新采样。隐藏到托盘启动后整机死机或断电，下次启动不再误用软件渲染。（[#562](https://github.com/Ray-lea/Argus/issues/562)）
- **Windhawk 与任务栏监控**：在 Windows 11 上用 Windhawk 等工具把开始按钮固定在左侧、任务按钮仍居中时，任务栏监控不再因开始按钮或小组件按钮的位置而消失。选择“任务栏左侧”时，监控优先显示在两组按钮之间，空间不足时改放在托盘旁。（[#656](https://github.com/Ray-lea/Argus/issues/656)）
- **任务栏监控的位置**：修复部分 Windows 11 系统上监控与托盘间距过大、无法向托盘方向调整位置的问题。Windows 10 上，其他显示器任务栏上的监控紧贴时钟，监控也不再与停靠在任务栏上的语言栏重叠。在经典任务栏上与 TrafficMonitor 等程序同时使用时，反复开关监控不再使双方逐次左移。（[#655](https://github.com/Ray-lea/Argus/issues/655)、[#672](https://github.com/Ray-lea/Argus/issues/672)、[#673](https://github.com/Ray-lea/Argus/issues/673)、[#708](https://github.com/Ray-lea/Argus/issues/708)）
- **任务栏监控的读数**：托盘运行时，内存温度不再在读数与“不支持”之间来回切换；读不到内存温度时，按内存传感器自身的状态显示“不支持”“不可用”或“—”。指针停在显存读数上时，打开按显存排列的卡片。断开显卡坞后残留的 GPU 读数可在组件页取消，磁盘与网卡同样适用。（[#698](https://github.com/Ray-lea/Argus/issues/698)、[#703](https://github.com/Ray-lea/Argus/issues/703)）
- **总线争用时的温度**：其他监控软件短暂占用总线时，内存温度沿用 10 秒内的上次有效读数，不再消失；托盘运行或窗口最小化期间，AMD 处理器温度单次读取失败时也沿用上次有效读数。后台刷新间隔为 30 秒时，特权服务不再每次都重新加载模块并扫描内存总线。（[@JustGripex](https://github.com/JustGripex) [#652](https://github.com/Ray-lea/Argus/pull/652)）
- **磁盘读数**：使用 Windows 自带 NVMe 驱动的 Kingston KC3000 等固态硬盘拒绝温度查询时，改从健康日志读取温度，也不再因反复查询而在盘内错误日志中增加条目。SMART 数据修订号为 0、校验和正确的 SATA 硬盘也能显示属性表与温度，iSCSI 磁盘显示正确的接口与类型。（[@ashishdhillon](https://github.com/ashishdhillon) [#689](https://github.com/Ray-lea/Argus/pull/689)、[@0x8A63F77D](https://github.com/0x8A63F77D) [#518](https://github.com/Ray-lea/Argus/pull/518)、[#627](https://github.com/Ray-lea/Argus/issues/627)、[#738](https://github.com/Ray-lea/Argus/issues/738)）
- **CPU 与 GPU 读数**：显示器关闭或经远程桌面连接时，AMD 显卡恢复板卡功耗等厂商读数。部分 GeForce 显卡的“限频时长”不再随运行时间无限增长。开启内核传感器后，Intel 混合架构处理器空闲时的能效核频率不再偏高。（[#436](https://github.com/Ray-lea/Argus/issues/436)、[#681](https://github.com/Ray-lea/Argus/issues/681)）
- **按应用视图与名称排序**：“按应用”视图对齐 Windows 11 26H2 的任务管理器，把没有独立任务栏窗口的异名辅助进程并入所属程序，部分未打包的程序显示开始菜单中的名称。名称排序改用 Windows 的规则：拉丁字母排在汉字之前，简体中文按拼音排序。开启“隐藏系统进程”后，Registry 与 Memory Compression 也一并隐藏。（[@Kiwi0-0iwiK](https://github.com/Kiwi0-0iwiK) [#737](https://github.com/Ray-lea/Argus/pull/737)、[#420](https://github.com/Ray-lea/Argus/issues/420)、[#736](https://github.com/Ray-lea/Argus/issues/736)）
- **进程列表的显示**：进程列表的固定分组标题、分组色标与组名不再错位或滞后。指针从列表快速移出窗口后，“指针悬停时暂停排序”随即结束。展开行或开始滚动时，屏幕上不再闪现切换前的行与侧边栏画面。（[#728](https://github.com/Ray-lea/Argus/issues/728)）
- **选中样式与屏幕阅读器**：列表的选中行改用强调色淡底与行首竖条，开关、分段标签与读数栏中的状态标记也更醒目。用屏幕阅读器浏览进程等列表时，朗读每行的名称以及各列的列名与读数。（[#713](https://github.com/Ray-lea/Argus/issues/713)）
- **云母窗口的文字**：云母窗口的文字按系统设置使用 ClearType，笔画边缘不再发虚。曲线上方的文字仍使用灰阶抗锯齿。
- **窗口图标、焦点与文件对话框**：Windows 11 26H2 的任务栏按钮不再显示空白图标。开启管理员运行后直接打开 Argus 时，新窗口可获得前台焦点。主窗口最大化时，文件对话框不再被遮挡；选择历史记录位置的对话框显示正确的标题。（[@anganing](https://github.com/anganing) [#664](https://github.com/Ray-lea/Argus/pull/664)、[@dddd-zdf](https://github.com/dddd-zdf) [#742](https://github.com/Ray-lea/Argus/pull/742)、[#142](https://github.com/Ray-lea/Argus/issues/142)、[#637](https://github.com/Ray-lea/Argus/issues/637)、[#658](https://github.com/Ray-lea/Argus/issues/658)）
- **更新与安装**：本机没有安装版时，经任务管理器替换入口打开的免安装版只提供新版下载入口，不再另装一份安装版。从本版再次更新时，会自动重连的 AI 客户端不再占用正在替换的 `argus.exe`。安装程序能关闭以短文件名启动的 Argus，不再反复提示程序文件被占用。（[#685](https://github.com/Ray-lea/Argus/issues/685)、[#699](https://github.com/Ray-lea/Argus/issues/699)）
- **首次使用时的更新检查**：完成或跳过首次引导之前，Argus 不自动检查更新；关闭自动检查后，切换更新通道也不再联网。（[@hippi345](https://github.com/hippi345) [#618](https://github.com/Ray-lea/Argus/pull/618)、[#616](https://github.com/Ray-lea/Argus/issues/616)）
- **设置与提示**：取消勾选阈值后保留所填数值，重新勾选时恢复。录制快捷键时单击卡片下方的空白处，不再中断录制。准备 PawnIO 驱动期间仍可单击“PawnIO 官网”，“修复驱动”变暗表示暂不可用。（[@kkkklooooo](https://github.com/kkkklooooo) [#465](https://github.com/Ray-lea/Argus/pull/465)）
- **CPU 多核视图**：性能页的多核视图不再显示内核传感器提示条，把高度留给各逻辑处理器的小图，减少滚动。
- **历史记录的分钟合并**：缺少进程明细文件的历史日文件也能按分钟合并。因记录损坏而无法合并的文件，在文件未变化且 Argus 未重新启动时，不再每小时重复尝试。
- **巴西葡萄牙语译文**：润色巴西葡萄牙语界面译文。（[@letsukki](https://github.com/letsukki) [#536](https://github.com/Ray-lea/Argus/pull/536)）

### 其他

- **界面框架**：界面框架升级到 GPUI Kit 1.0.0 与官方 GPUI 0.3.0。对话框的投影比此前更深、更宽，无需其他操作。
- **Windows 代码签名**：正式发布的安装程序与免安装版带有 Windows 数字签名（Authenticode），可在文件属性的“数字签名”选项卡中查看签名者。

### 升级提示

- **特权服务**：本版的内核传感器探测、内存温度与 AMD 处理器温度等修复需要更新特权服务，安装版升级时一并更新已安装的服务。使用免安装版且已安装特权服务时，替换程序文件后直接运行新版 `argus.exe`，再在“设置 → 权限 → 特权服务”中单击“更新服务”并完成管理员授权；这一步也会更新任务管理器替换所用的程序。
- **AI 访问**：Argus 与 AI 客户端所启动的 `argus.exe --mcp` 之间的通信协议已更新。升级后如提示版本不一致，请重新启动 Argus，并确认 AI 客户端配置中的程序路径指向正在使用的版本。

## [0.9.1](https://github.com/Ray-lea/Argus/compare/v0.9.0...v0.9.1) - 2026-12-17

### 修复

- **任务栏监控与新版任务栏**：较新的 Windows 11 把通知图标与时钟放进了任务栏按钮所在的区域。v0.9.0 因此误判“托盘旁”没有空余：按钮居中时退到“任务栏左侧”，按钮靠左或在垂直任务栏上时不显示。现在任务栏监控可正常显示在托盘旁。（[#639](https://github.com/Ray-lea/Argus/issues/639)、[#640](https://github.com/Ray-lea/Argus/issues/640)、[#641](https://github.com/Ray-lea/Argus/issues/641)）
- **任务栏监控时有时无**：尝试修复 Windows 11 任务栏按钮居中时（例如在其他显示器上），任务栏监控反复消失又出现、使用截图工具后消失的问题。开始按钮的位置改为以实际读到的按钮为准。
- **管理员运行与免安装版**：开启“允许以管理员身份运行”后，以普通权限运行另放的免安装版，打开的是该免安装版本身，不再转而打开已授权的安装版。需要管理员权限时，以管理员身份运行它即可。
- **界面偏好保存**：修复两次保存重叠时界面偏好文件末尾残留旧内容，此后每次保存都失败、偏好回到默认值的问题。这样损坏的文件在下次保存时自动修复，保留原有偏好与窗口位置，原文件另存为 `preferences.json.bad`。

## [0.9.0](https://github.com/Ray-lea/Argus/compare/v0.8.0...v0.9.0) - 2026-12-17

v0.9.0 在性能页新增内存与 GPU 详情，可按插槽对比内存参数、查看实时内存时序与温度，以及显卡传感器、功耗曲线、限频时长与 PCIe 链路。磁盘详情支持读取 USB 连接模式与部分 USB 硬盘盒中 NVMe 硬盘的健康信息。进程页新增进程检查窗口、混合架构处理器的 CPU 核心（CPU 集）设置、关注的进程、浏览器子进程任务描述，并在按应用视图中列出任务栏窗口。

本版还支持设置与组件页搜索、配置文件导入与导出、隐藏托盘图标、任务栏监控偏移与拖动调整位置、监控文字粗细与自定义配色，新增更多监控读数与阈值，并加入土耳其语、巴西葡萄牙语、希伯来语、乌克兰语与阿拉伯语界面（希伯来语与阿拉伯语采用从右到左镜像布局）。历史记录与进程观察改用新的列式压缩格式，磁盘与内存占用大幅降低，查询更快。

使用特权服务或需要与旧版共用历史目录时，请先阅读“升级提示”。各项功能的详细用法可前往[文档站](https://argustask.com/docs/)查看。

### 破坏性变更

- **特权服务协议**：通信协议由第 13 版升至第 14 版。读取服务数据与执行特权操作要求双方使用同一版本：本版须先更新 0.8.0 及更早版本安装的特权服务，更新后的服务也不再为旧版 Argus 执行这些请求。
- **历史记录与进程观察文件**：新建的历史日文件改用第 5 版格式，按分钟合并的记录改用第 6 版格式，进程观察文件升至第 2 版。本版仍可直接读取 0.6.0 及之后版本的历史文件，并在首次打开 0.8.0 的进程观察文件时自动升级；0.8.0 及更早版本无法读取新版写入的历史与观察文件。

### 新功能

- **内存详情**：性能页的内存视图新增“详情”切换，按插槽对比容量、已配置速率、最高支持速率、Rank 数、数据 / 总位宽与配置电压，单击“全部”可一并查看空插槽。开启“内核传感器”后，支持的平台还会持续读取内存控制器的“实时内存时序”及 DDR4、DDR5 内存条的“内存温度”。
- **GPU 详情**：性能页的 GPU 视图新增“详情”切换，持续展示驱动提供的显卡传感器、功耗曲线与 PCIe 链路，涵盖 AMD 与 Intel 的多点温度、供电温度、显存活动率、有效频率及显存读写带宽。NVIDIA 显卡支持对照“1 秒平均功耗”与“瞬时功耗”曲线，查看“频率策略”“距温度上限”与本次运行期间各项原因的“限频时长”，以及 PCIe 当前代际、宽度、收发速率与重放次数。
- **USB 与外接磁盘详情**：磁盘详情的设备信息为 USB 磁盘显示“USB 连接”的协商速率及 USB 3.2 模式（如 Gen 1、Gen 2、Gen 2×2），连接速率低于设备规格时提示换用高速接口或线缆。经 Thunderbolt 或 USB4 连接的 NVMe 硬盘标注“外部连接”并说明硬盘盒内的 PCIe 链路。启用特权服务后，采用 Realtek、JMicron 或 ASMedia 已适配桥接芯片的 USB 硬盘盒还可读取 NVMe 硬盘的健康日志与 SMART 属性。
- **Intel 与主板传感器**：开启“内核传感器”后，Skylake 至 Raptor Lake 客户端 Intel 处理器的 CPU 详情区分“长时功耗限制（PL1）”“短时功耗限制（PL2）”“睿频倍率上限”与“供电温度告警”等限频原因，并在主板传感器中新增“芯片组温度”。主板传感器还新增支持读取 ITE IT8728F 芯片的风扇转速。（[#232](https://github.com/Ray-lea/Argus/issues/232)）
- **性能页设备名称**：性能页左侧设备列表默认为全部设备在标题下显示名称，其中 CPU、磁盘、网络适配器、GPU、NPU 与电池显示型号，内存显示容量与类型。右键菜单新增“显示的设备名称”子菜单，可按设备逐项隐藏或恢复显示。（[#374](https://github.com/Ray-lea/Argus/issues/374)、[#480](https://github.com/Ray-lea/Argus/issues/480)）
- **进程检查**：单个进程的右键菜单“高级 → 进程检查”与详细信息面板标题区新增检查入口，可在只读窗口中分“句柄”“文件”“DLL / 模块”与“线程”四个页签查看系统句柄、打开的磁盘文件与目录、已加载模块及线程状态。各页签支持按需刷新、调整列宽和一键复制全部结果。（[@sssooonnnggg](https://github.com/sssooonnnggg) [#388](https://github.com/Ray-lea/Argus/pull/388)）
- **CPU 核心与进程菜单**：在混合架构处理器上，进程右键菜单的“优先级与核心”新增“CPU 核心”页签，可通过 Windows CPU 集为单个进程、应用组或多选进程指定默认运行在“全部核心”“仅性能核”或“仅能效核”，不修改进程可见的相关性掩码。进程、I/O 与内存优先级合并至同一多页签面板（同类核心处理器上显示为“优先级”），“进程检查”“添加规则”“创建内存转储文件”与“调试”收纳至“高级”子菜单。（[@digital-bombyx](https://github.com/digital-bombyx) [#158](https://github.com/Ray-lea/Argus/pull/158)、[#49](https://github.com/Ray-lea/Argus/issues/49)）
- **关注的进程与多关键字搜索**：进程页可通过右键菜单“添加到关注”或“更多操作 → 管理关注进程”维护最多 100 项关注程序名单，单击页面栏星形按钮即可切换“仅显示关注的进程”。进程、服务、启动、连接页及历史页进程表的搜索框均支持用 `|` 分隔多个关键字，同时列出匹配任一关键字的条目。（[@huacnlee](https://github.com/huacnlee) [#466](https://github.com/Ray-lea/Argus/pull/466)）
- **浏览器子进程描述**：进程列表与详细信息面板支持读取 Windows Work Unit 计数器，为 Microsoft Edge、WebView2 等子进程显示标签页、扩展与实用工具名称，并支持按任务名称搜索。未发布该计数器的 Chromium 与 Firefox 系浏览器按命令行参数识别扩展、媒体等子进程角色。（[#130](https://github.com/Ray-lea/Argus/issues/130)）
- **应用窗口行与类型列**：“按应用”视图中拥有任务栏窗口的应用展开后先列出各窗口标题，双击或右键可将窗口置于前台、还原、最小化、最大化、关闭窗口或复制标题；搜索框同样匹配窗口标题。三种视图均在应用图标下方以短线标示应用，并新增可选的“类型”列以显示和排序“应用”“后台进程”与“Windows 进程”。
- **结束进程确认与按键操作**：“设置 → 语言与外观”新增“结束进程前确认”开关（默认开启），关闭后从菜单、面板、快捷键或读数卡片结束进程与进程树时立即执行。主窗口处于活动状态且没有可关闭的菜单、搜索或选中项时，按 Esc 将窗口最小化到任务栏；服务页列表获得焦点时，按字母或数字键可按名称或中文拼音首字母定位服务。（[#250](https://github.com/Ray-lea/Argus/issues/250)、[#414](https://github.com/Ray-lea/Argus/issues/414)、[#452](https://github.com/Ray-lea/Argus/issues/452)）
- **设置搜索与分组收起**：设置页与组件页左侧分组栏顶部新增“搜索设置”框（支持按 Ctrl+F 聚焦），可按分组名、标题、说明与常用选项实时筛选卡片。关闭 AI 访问、硬件加速、记录历史、监控或隐藏托盘图标时，仅在开启后生效的从属设置自动收起，搜索时仍可列出。
- **配置导入与导出**：设置页新增“导入与导出”分组，可将改动过的设置、监控与托盘选项、进程规则及列宽、排序、字体等界面偏好导出为 `.json` 配置文件，并在其他电脑或重新安装后通过“导入并重新启动”恢复。历史目录、登录启动、权限、AI 访问、显卡及窗口位置等本机专属项不导出，导入时保留本机现有设置。（[#424](https://github.com/Ray-lea/Argus/issues/424)）
- **隐藏托盘图标**：组件页新增“显示托盘图标”开关（默认开启），关闭后隐藏托盘图标并收起相关设置，后台采样、历史记录与规则继续运行，新版本改为打开窗口后提示。已启用全局快捷键、任务栏监控或桌面监控时直接切换并提示；三者均未启用时，关闭前弹窗确认：关闭窗口后，只能再次启动 Argus 才能打开窗口。（[#375](https://github.com/Ray-lea/Argus/issues/375)）
- **任务栏监控位置与偏移**：Windows 10 及 StartIsBack、StartAllBack 等经典任务栏现也支持将任务栏监控放在“任务栏左侧”。组件页新增“偏移”设置（“托盘旁”与“任务栏左侧”分别保存），也可在任务栏监控右键面板单击“调整位置”，直接在任务栏上拖动或用方向键微调留白，为其他任务栏小组件让位。（[#273](https://github.com/Ray-lea/Argus/issues/273)、[#319](https://github.com/Ray-lea/Argus/issues/319)、[#396](https://github.com/Ray-lea/Argus/issues/396)、[#405](https://github.com/Ray-lea/Argus/issues/405)）
- **监控字重与自定义配色**：组件页“任务栏监控”新增“文字粗细”（可选“标准”或“加粗”）与独立的“标签颜色”设置，“标签颜色”和“数值颜色”均可选“单色”“彩色”或“自定义”。桌面监控同步新增“数值颜色”自定义选项，两种监控达到“偏高”或“严重”阈值时仍按警示色显示。（[@starrynight168](https://github.com/starrynight168) [#318](https://github.com/Ray-lea/Argus/pull/318)、[#268](https://github.com/Ray-lea/Argus/issues/268)、[#273](https://github.com/Ray-lea/Argus/issues/273)）
- **监控读数与显存排行**：桌面监控与任务栏监控新增“电池功率”（充电为正、放电为负），并在硬件支持时可选“GPU 热点温度”“显存温度”“内存温度”与“主板风扇”；历史记录与 AI 访问同步纳入这三项温度读数。指针停在监控中的显存读数或历史页的“专用 GPU 内存”曲线上时，卡片与提示均按专用显存列出占用最高的应用。（[@reflyable](https://github.com/reflyable) [#200](https://github.com/Ray-lea/Argus/pull/200)、[#194](https://github.com/Ray-lea/Argus/issues/194)、[#525](https://github.com/Ray-lea/Argus/issues/525)）
- **监控阈值扩展**：“组件 → 阈值”扩展至最多 20 项读数（按硬件支持显示），新增 CPU 与 GPU 的频率和功耗、GPU 风扇转速与主板风扇、磁盘读写速率，以及内存温度、GPU 热点温度和显存温度。频率、功耗、风扇转速与磁盘读写速率默认不设阈值，内存温度默认自 80 °C 起标为“偏高”，热点温度与显存温度自 95 °C 起标为“偏高”。（[@starrynight168](https://github.com/starrynight168) [#314](https://github.com/Ray-lea/Argus/pull/314)）
- **传感器状态与权限排障**：未开启内核传感器或读取失败时，性能页、监控与读数卡片在 CPU 温度等依赖项处显示“未开启”“不可用”或“不支持”，并提供“前往开启”或“前往修复”入口；驱动不可用时，设置页卡片直接提供“修复驱动”按钮。特权服务、管理员运行、内核传感器与任务管理器替换报错下方均新增“查看解决办法”，直达使用指南对应章节。（[#448](https://github.com/Ray-lea/Argus/issues/448)、[#598](https://github.com/Ray-lea/Argus/issues/598)）
- **替换第三方 PawnIO 服务**：其他软件自行注册的 PawnIO 服务指向官方安装目录之外的驱动时，开启“内核传感器”可经确认替换为官方签名的 PawnIO 版本并保留原驱动文件，无需手动清理服务注册。（[#212](https://github.com/Ray-lea/Argus/issues/212)）
- **AI 访问窗口标题**：开启“允许 AI 客户端访问”后，MCP 工具 `get_process` 返回的进程信息新增该进程任务栏窗口的非空标题列表，按窗口从前到后的顺序排列。进程的命令行、运行账户、网络连接与硬件序列号仍不提供。
- **界面语言与从右到左布局**：界面、安装程序与更新日志新增土耳其语、巴西葡萄牙语、希伯来语、乌克兰语与阿拉伯语，支持语言增至 14 种。选择希伯来语或阿拉伯语时，窗口布局、导航、表格、滚动条与菜单整体按从右到左镜像排布，图表时间轴与数值单位保持从左到右显示。（[@HakanYilmazzz](https://github.com/HakanYilmazzz) [#275](https://github.com/Ray-lea/Argus/pull/275)、[@uddx7](https://github.com/uddx7) [#277](https://github.com/Ray-lea/Argus/pull/277) [#430](https://github.com/Ray-lea/Argus/pull/430)、[@yosef-chai](https://github.com/yosef-chai) [#279](https://github.com/Ray-lea/Argus/pull/279)、[@JustGripex](https://github.com/JustGripex) [#345](https://github.com/Ray-lea/Argus/pull/345)、[@bigvovan](https://github.com/bigvovan) [#370](https://github.com/Ray-lea/Argus/pull/370)、[@Enigma-38](https://github.com/Enigma-38) [#549](https://github.com/Ray-lea/Argus/pull/549)、[#240](https://github.com/Ray-lea/Argus/issues/240)）
- **官方 Discord 社区**：“关于 → 交流与反馈”新增“官方 Discord 服务器”，与“QQ 群”和“Telegram 频道”集中展示，可一键加入或复制邀请链接。

### 性能

- **历史记录与进程观察存储**：历史记录与进程观察改用按列压缩存储，并在后台线程写入磁盘。在 1 小时真实采样对照中，默认范围的日文件体积降至约五分之一（612 KB 降至 121 KB），记录全部活跃进程时降至约十六分之一（10.7 MB 降至 0.67 MB），分钟合并与 1 小时曲线查询均快约一倍。满载 131,072 条记录的进程观察文件由 19.9 MB 降至 1.5 MB，内存占用由 35.6 MB 降至 1.7 MB，7 天与 1 小时磁盘查询分别快约 4.7 倍与 22 倍。
- **后台监控与任务栏绘制**：主窗口隐藏且开启桌面或任务栏监控期间，窗口恢复前不再逐次重建进程列表；发布构建对照中专用工作集降至约 28.6–28.8 MiB（减少约 3.5–5.2 MiB）。任务栏监控复用文字字形覆盖率后，四种样式绘制线程的 CPU 周期减少约 68%–90%；硬件加速下打开任务栏监控面板时的本地显存由 75.0 MiB 降至 51.2 MiB。
- **软件渲染与页面切换**：关闭“硬件加速”时，4K 分辨率下悬停查看实时更新的 CPU 曲线，界面 CPU 时间由 5,822 ms/s 降至 896 ms/s（1080p 下减少约 83%，专用工作集增加约 16–25 MiB），帧率由 56.1 FPS 升至 151.6 FPS。4K 软件渲染下连续切换页面与滚动列表的帧率也分别提升至 73.3 FPS 与 158 FPS。
- **实色窗口与历史曲线合成**：在实色背景窗口（含 Windows 10 与 Windows 11 21H2）中，进程页与性能页的曲线恢复由系统合成器平移；显示悬浮提示、菜单或图表读数时仍保持合成平移，快速构建对照中 CPU 时间减少约 22%–40%，最忙 GPU 引擎占用降至约四分之一。历史页实时推进且窗口内存在无记录区间时，不再每帧重新合成整窗，额外 CPU 时间由约 50–60 ms/s 降至 5–15 ms/s。
- **进程采样与页面重入**：720 个模拟进程的名册匹配中位耗时由 269 微秒降至 90 微秒，进程表格每个已排版单元格的内存记录由 368 字节缩至 72 字节（x64）。暂存近期单行文字排版并修正设置页轮询比较后，快速构建中再次进入设置页与组件页的首帧耗时分别由约 47 毫秒和 25 毫秒降至 14 毫秒，停留在设置页时不再每 2 秒整页重绘。
- **启动与任务管理器唤起**：启动时将显卡 DirectX 版本查询延后到首份采样之后，开发构建对照中首份数据提前约 0.2 秒，并避免唤醒持续休眠的独立显卡。经任务管理器替换入口冷启动时，不再等待较慢的计数器完成初始化即可先显示窗口与已有读数。（[#309](https://github.com/Ray-lea/Argus/issues/309)）

### 修复

- **启动、退出与显卡兼容**：在 Session 0 等非交互式会话中启动或主窗口创建失败时正常返回错误并退出，不再触发崩溃；退出程序时同步销毁窗口并释放输入上下文，使用第三方输入法时不再卡在“未响应”。检测到 NVIDIA Smooth Motion（AI 插帧）生效时先在独立进程中测试呈现，失败或上次启动在绘制期间异常中断时自动回退其他显卡或临时使用软件渲染，避免空白窗口与闪退。（[#281](https://github.com/Ray-lea/Argus/issues/281)、[#357](https://github.com/Ray-lea/Argus/issues/357)、[#532](https://github.com/Ray-lea/Argus/issues/532)）
- **窗口层级、多显示器与文件对话框**：修复未开启置顶显示时单击桌面空白处后主窗口消失在桌面后方，以及后台运行时经 Ctrl+Shift+Esc 或任务栏入口唤起窗口后曲线动画降至约每秒一帧的问题。主副显示器缩放比例不同时，在副显示器上重新打开主窗口不再逐次缩小；无显示输出的显卡在最大化与还原窗口时合并缓冲区调整以减少卡顿，以管理员身份导出 CSV 或选择文件期间主窗口保持可操作。（[#288](https://github.com/Ray-lea/Argus/issues/288)、[#323](https://github.com/Ray-lea/Argus/issues/323)、[#402](https://github.com/Ray-lea/Argus/issues/402)、[#496](https://github.com/Ray-lea/Argus/issues/496)、[#588](https://github.com/Ray-lea/Argus/issues/588)）
- **高负载与异常设备隔离**：磁盘、卷、电池与每进程 GPU 计数器查询移入有界后台线程，单块磁盘响应超时、高 CPU／GPU 负载、显卡重置或磁盘空间耗尽时不再阻塞采样与界面恢复，Windows 安全模式下任务管理器入口直接放行系统任务管理器。超大进程与连接列表、64–256 逻辑核网格及 TB／Tbps 级数值显示同步完成有界化加固。
- **设备休眠与待机查询**：启动或重新枚举磁盘时，若磁盘处于休眠状态则暂缓读取容量，避免唤醒已停转硬盘；系统挂起与现代待机熄屏期间暂停 Windows 能量计量查询。对连续拒绝温度查询的 NVMe 磁盘停止重复发送请求，避免其错误日志条目随常驻时间增长，并将磁盘详情中的“错误日志条目”移至“使用情况”分组。磁盘详情的 NVMe SMART 各分组分栏显示时保持按组并排，同组相关项（如可用备用空间与其阈值）不再被拆到不同栏。（[#562](https://github.com/Ray-lea/Argus/issues/562)、[#566](https://github.com/Ray-lea/Argus/issues/566)、[#593](https://github.com/Ray-lea/Argus/issues/593)、[#595](https://github.com/Ray-lea/Argus/issues/595)）
- **特权服务与任务管理器替换**：特权服务注册失败恢复动作，意外退出后自动重启，连续失败三次后停止重试；任务管理器启动器与恢复程序的文件属性现完整显示名称、版本与发布者。任务管理器替换的自检完成后立即正常退出，不再在 15 秒后误报超时；唤起窗口时待重绘可见后再确认交接，冷启动超时更快回退系统任务管理器。（[@1-dcjiang](https://github.com/1-dcjiang) [#306](https://github.com/Ray-lea/Argus/pull/306)、[@Traible](https://github.com/Traible) [#432](https://github.com/Ray-lea/Argus/pull/432)、[#304](https://github.com/Ray-lea/Argus/issues/304)、[#305](https://github.com/Ray-lea/Argus/issues/305)、[#450](https://github.com/Ray-lea/Argus/issues/450)）
- **管理员运行与目录权限提示**：开启或修复管理员运行时最多等待安全软件释放新写入程序 10 秒，支持替换正在运行的启动器，并修复从受保护副本关闭授权后再次启用时提示拒绝访问的问题；账户名无法解析时改按用户 SID 校验计划任务，失败时不再残留临时文件。受保护目录或驱动路径未通过安全检查时，提示指明具体目录与原因，并引导恢复默认权限。（[#315](https://github.com/Ray-lea/Argus/issues/315)、[#371](https://github.com/Ray-lea/Argus/issues/371)、[#416](https://github.com/Ray-lea/Argus/issues/416)、[#540](https://github.com/Ray-lea/Argus/issues/540)）
- **内核传感器与 PawnIO 修复**：其他软件删除或改回 PawnIO 服务、或服务登记的驱动文件缺失时，开启“内核传感器”会自动通过官方安装程序重装修复；驱动升级因待重启中断后，下次打开主窗口时提醒继续开启。同时细化了异常 PawnIO 服务类型、路径、版本标识、驱动存储包缺文件及加载失败（代码 39）的错误提示。与其他硬件监控软件同时运行时，双方均可正常打开硬件总线互斥量，不再因权限不足导致传感器读取失败或访问冲突。（[@Henglie](https://github.com/Henglie) [#264](https://github.com/Ray-lea/Argus/pull/264)、[#212](https://github.com/Ray-lea/Argus/issues/212)、[#386](https://github.com/Ray-lea/Argus/issues/386)、[#475](https://github.com/Ray-lea/Argus/issues/475)）
- **CPU 与 GPU 读数**：Intel 核显改由 RAPL PP1 读取功耗，不再将整颗处理器的封装功耗误作核显功耗；AMD Granite Ridge 与 Raphael 核显保留 TDP 百分比，不再在未经核对的瓦数与百分比间跳变，并修复 AMD 独显类型查询偶发失败及空闲显卡首份厂商功耗读数被误丢弃的问题。开启内核传感器且数据完整时，按有效频率与 C0 活跃比例校正 Intel 混合架构处理器的每核频率。（[#406](https://github.com/Ray-lea/Argus/issues/406)、[#436](https://github.com/Ray-lea/Argus/issues/436)、[#483](https://github.com/Ray-lea/Argus/issues/483)）
- **Wi-Fi 速率、SSD 寿命与单位进位**：性能页为 Wi-Fi 适配器分别显示“接收链路速度”与“发送链路速度”，不再只显示较高的一项；磁盘详情正确识别 ADATA SU800 特定固件报告的剩余寿命。内存、容量、传输速率与监控速率在四舍五入后达到下一单位时自动进位，不再出现 `1024.0 MB`、`10.00 GB` 或 `1000.0 Kbps`。（[@nmnhut0208](https://github.com/nmnhut0208) [#395](https://github.com/Ray-lea/Argus/pull/395) [#397](https://github.com/Ray-lea/Argus/pull/397)、[@JohnsonRan](https://github.com/JohnsonRan) [#457](https://github.com/Ray-lea/Argus/pull/457)、[#324](https://github.com/Ray-lea/Argus/issues/324)、[#422](https://github.com/Ray-lea/Argus/issues/422)）
- **按应用视图与进程归属**：“按应用”视图的合并与“应用”“后台进程”“Windows 进程”分类对齐 Windows 11 任务管理器规则：应用包自带的服务归入所属应用且整组以应用主进程命名，未打包程序按同名父子启动关系合并，独立启动的 WebView2 按运行时实例分行，挂起的开始菜单应用仍留在“应用”组。PID 复用时，不再将旧进程的 GPU 占用与显存计入新进程。（[#274](https://github.com/Ray-lea/Argus/issues/274)、[#420](https://github.com/Ray-lea/Argus/issues/420)）
- **进程列表与详情面板**：隐藏列或横向滚动后，进程表头右键菜单不再误中已隐藏或移出视口的列。详细信息面板设为“隐藏”时，按 Enter 或从菜单查看详情仅临时展开，不再改写为“始终显示”；取消选择可展开进程时面板随即收起，双击展开时保持稳定。（[#418](https://github.com/Ray-lea/Argus/issues/418)、[#551](https://github.com/Ray-lea/Argus/issues/551)）
- **逐进程网络与计划任务路径**：Windows 事件跟踪会话名额释放后，逐进程网络流量自动恢复，“选择列”对话框同步说明名额已满的原因。计划任务的程序路径含多层引号，或仅写文件名并指定起始目录时，启动页不再误报“文件不存在”。启动项与计划任务只写文件名时，查找程序会跳过 PATH 中的空路径段，不再因 Argus 工作目录中恰有同名文件而漏报缺失的程序。（[#361](https://github.com/Ray-lea/Argus/issues/361)、[#413](https://github.com/Ray-lea/Argus/issues/413)、[#417](https://github.com/Ray-lea/Argus/issues/417)）
- **资源管理器重启与第三方文件管理器**：旧资源管理器实例退出较慢且暂时拒绝强制结束时，重启操作最多等待 30 秒并在其退出后立即接上新实例，不再留下缺少桌面与任务栏的会话。以普通权限调用第三方默认文件管理器执行“打开文件位置”失败时，界面给出错误提示并写入诊断日志。（[#444](https://github.com/Ray-lea/Argus/issues/444)、[#470](https://github.com/Ray-lea/Argus/issues/470)）
- **历史页读数与编号**：补全历史记录的“CPU 核心电压”来源，使仅提供核心 VID 或 SMU 平均电压的 Intel 与 AMD 处理器正常显示电压曲线。双显卡电脑上历史页的显卡编号与性能页一致，已移除的显卡显示记录中的型号；已压缩内存、温度、单块磁盘与单张网卡等轨道不再误显其他指标的进程排名。（[#516](https://github.com/Ray-lea/Argus/issues/516)）
- **历史保存与后台采样状态**：以管理员身份更改历史保存位置时校验普通权限也可写入，连续写入失败或迁移后原位置残留文件时明确给出提示。后台按 10 秒或 30 秒低频采样时不再被历史页与 MCP 误标为未运行，开启监控而沿用前台频率时也不再误报刷新间隔放宽。（[#327](https://github.com/Ray-lea/Argus/issues/327)、[#399](https://github.com/Ray-lea/Argus/issues/399)、[#546](https://github.com/Ray-lea/Argus/issues/546)）
- **Windows 11 任务栏监控**：修复任务栏监控遮挡带标签的任务按钮、小组件按钮与开机陆续加入的托盘图标，以及在副显示器上未紧贴时钟的问题。任务栏自动隐藏时，指针移到监控所在的屏幕边缘也能唤出任务栏。以管理员身份运行时更改任务栏对齐方式立即生效，且不再阻断鼠标手势或按键工具发向任务栏的输入。（[#267](https://github.com/Ray-lea/Argus/issues/267)、[#299](https://github.com/Ray-lea/Argus/issues/299)、[#312](https://github.com/Ray-lea/Argus/issues/312)、[#316](https://github.com/Ray-lea/Argus/issues/316)、[#320](https://github.com/Ray-lea/Argus/issues/320)、[#398](https://github.com/Ray-lea/Argus/issues/398)、[#445](https://github.com/Ray-lea/Argus/issues/445)、[#497](https://github.com/Ray-lea/Argus/issues/497)）
- **经典任务栏监控**：在 Windows 10 与 StartAllBack 经典任务栏上，修复任务按钮被逐步挤出、监控与“资讯和兴趣”或居中开始按钮左侧天气重叠的问题。与 TrafficMonitor 同时使用时任务按钮不再来回跳动，资源管理器重启后监控也不再一直隐藏。（[#176](https://github.com/Ray-lea/Argus/issues/176)、[#298](https://github.com/Ray-lea/Argus/issues/298)、[#359](https://github.com/Ray-lea/Argus/issues/359)、[#366](https://github.com/Ray-lea/Argus/issues/366)）
- **监控面板、编号与多显示器**：桌面监控所在的显示器断开并重新连接后自动移回保存的位置；任务栏监控的多显卡编号统一从 `GPU0` 开始，名称框的预览与默认名称按读数在任务栏上的实际位置显示。任务栏监控右键面板限制在屏幕工作区高度内并可滚动，修正多语言与大字号下底部按钮越界、类别名截断及悬停卡片读数挤压名称的问题。（[#469](https://github.com/Ray-lea/Argus/issues/469)、[#487](https://github.com/Ray-lea/Argus/issues/487)、[#553](https://github.com/Ray-lea/Argus/issues/553)）
- **搜索、表格滚动与拖动交互**：在服务、启动、连接页及历史页系统历史按 Ctrl+F 或 `/` 直接聚焦当前页搜索框，不再跳到进程页；在搜索框中切换页面后快捷键不再失效，土耳其文的 `İ`、`ı` 与 `i` 搜索时视为同一字母。历史页进程表与服务、启动、连接页表格新增底部横向滚动条，空列表调整窗口大小时滚动条不再悬在中间；性能页与“选择列”拖动条目时滚轮不再使行偏离指针，截图工具抢走焦点后自动取消拖动。（[#385](https://github.com/Ray-lea/Argus/issues/385)、[#419](https://github.com/Ray-lea/Argus/issues/419)、[#490](https://github.com/Ray-lea/Argus/issues/490)、[#512](https://github.com/Ray-lea/Argus/issues/512)）
- **窄窗口与大字号排版**：窗口最小客户区调整为 640 × 480 逻辑像素。修正窄窗口、多语言与大字号下状态栏、搜索框、概况带内存卡片、页面栏、子菜单、性能页标题、历史页表头与标题行、组件页、桌面监控仪表及关于页简介的文字裁切与溢出问题。
- **图表、动画与操作提示**：修复按钮悬停播放图标动画时边缘闪现白线，以及系统缩放输出下进程概况触顶曲线呈梳齿状竖线的问题。进程页显示详细信息面板时，操作提示不再遮挡面板底部的按钮，成功提示停留时间缩短为 3 秒。（[#296](https://github.com/Ray-lea/Argus/issues/296)、[#358](https://github.com/Ray-lea/Argus/issues/358)、[#495](https://github.com/Ray-lea/Argus/issues/495)）
- **界面说明与安装程序提示**：修正安装程序检测到已安装更高版本时的降级提示，明确说明不支持降级、须先卸载当前版本。将后台刷新间隔短于 5 秒等可逆调整的模态确认改为内联提示，消除首次启动引导与窗口提示的重复展示，并精简统一 14 种语言的权限与错误说明。

### 升级提示

- **特权服务**：安装版通过安装程序或应用内更新升级时会一并更新特权服务及任务管理器替换副本。免安装版替换主程序后，或安装程序未能更新服务时，须在“设置 → 权限 → 特权服务”中单击“更新服务”并完成管理员授权；更新前，依赖特权服务的操作与传感器、USB 桥接磁盘健康等数据暂不可用。
- **历史记录与降级备份**：本版可直接读取 0.6.0 及之后版本的历史文件，当天已按旧格式开始记录的日文件继续追加，并在首次打开 0.8.0 的进程观察文件时自动升级。如需退回 0.8.0 或更早版本，降级前请先备份 `%APPDATA%\dev.argus.taskmanager\settings.json` 与历史文件夹：旧版无法读取新版写入的历史与观察文件，且保存设置时会丢弃新版新增的配置项。
- **窗口最小尺寸**：主窗口客户区最小尺寸由 0.8.0 的 309 × 312 提高至 640 × 480 逻辑像素（仍适配 1080p 屏幕 150% 缩放下的半屏及 100% 缩放下的三分之一屏贴靠），此前保存的更小窗口尺寸在升级启动后自动按 640 × 480 打开。

## [0.8.0](https://github.com/Ray-lea/Argus/compare/v0.7.0...v0.8.0) - 2026-12-07

v0.8.0 新增 AI 访问，默认关闭。开启后，本机的 AI 客户端可通过 MCP 只读查询 Argus 采集的进程、性能、历史记录、服务与启动项，协助分析卡顿、高占用与发热的原因。应用内更新在 Ed25519 签名之外新增 ML-DSA-65 后量子签名，用于核验安装包与更新说明的来源和完整性。本版是否安装更新仍取决于 Ed25519 签名，后量子签名的校验结果写入诊断日志。后续版本将要求两种签名都通过，届时即使量子计算机攻破 Ed25519，也无法单凭它伪造更新。

本版还新增运行新任务的多种身份、进程多选与批量操作、启动页的计划任务、读数阈值、监控的读数卡片、任务栏监控的数值格式、自定义字体与韩语界面。采集层与界面经过重构，单次采样耗时约减半，隐藏到托盘后的专用显存约减半。使用特权服务或从 0.5.0 及更早版本升级时，请先阅读“升级提示”。

AI 访问的配置方法与可查询的数据见[使用指南](https://github.com/Ray-lea/Argus/blob/main/docs/guide/settings/ai-access.md)，其他功能的详细用法可前往[文档站](https://argustask.com/docs/)查看。

### 破坏性变更

- **特权服务协议**：通信协议由第 12 版升至第 13 版。读取服务数据和执行特权操作须双方使用同一版本：本版须先更新 0.7.0 及更早版本安装的特权服务，更新后的服务也不再为旧版 Argus 执行这些请求。
- **0.5 以前版本的数据**：本版仍可读取 0.5 以前的版本写下的设置，但不再转换其中两种旧写法：仅以空值停用的全局快捷键改按默认组合启用；只设置过“界面动画”时，“窗口过渡动画”改为跟随 Windows。这些版本留下的 WebView2 缓存与任务管理器替换自检的注册表项不再清理，但不影响使用；指向旧程序副本的登录启动项也不再自动改写，处理方法见“升级提示”。

### 新功能

- **AI 访问**：设置新增“AI 访问”分组，“允许 AI 客户端访问”默认关闭。开启后，同一 Windows 用户的 AI 客户端以 stdio 方式启动 `argus.exe --mcp`，通过 10 个只读工具查询系统概况、进程、历史读数与事件、服务与启动项；进程与性能读数取自最近一次采样，查询不会让 Argus 额外采样。回答不含进程的命令行、窗口标题与运行账户，也不含网络连接、IP 与 MAC 地址和硬件序列号，路径中的用户文件夹以环境变量或占位符代替，网络共享路径中的服务器名称也以占位符代替。可从“客户端配置”复制配置，也可复制“交给 AI 配置”中的指令，交给能修改自身配置的 AI 客户端完成添加。（[#233](https://github.com/Ray-lea/Argus/issues/233)）
- **后量子签名**：x64 与 ARM64 安装包及更新说明在 Minisign（Ed25519）签名之外另附 ML-DSA-65（FIPS 204）签名。签名的对象是文件种类（某一架构的安装包或更新说明）、版本号与 SHA-512 摘要，同一签名不能用于其他版本、架构或种类的文件。本版的应用内更新校验这一签名并将结果写入诊断日志，签名缺失或校验失败暂不阻止更新。
- **运行新任务**：“运行身份”可选“当前用户（普通权限）”“当前用户（管理员）”“其他用户…”、SYSTEM 或 TrustedInstaller，并可勾选“启用全部特权”。以 SYSTEM、TrustedInstaller 运行或启用全部特权时，单击“运行”后须在风险提示中确认。文档与链接按所选身份的文件关联打开，启动失败时显示原因。以普通权限运行 Argus 时，也可选择“其他用户…”打开文档与链接。（[#207](https://github.com/Ray-lea/Argus/issues/207)）
- **进程多选与批量操作**：按住 Ctrl 单击可增减选中项，按住 Shift 单击或按 Shift 加方向键可连续选择，按 Ctrl+A 选择当前列表中显示的全部项。在选中项上单击右键，可批量结束、暂停或恢复进程，设置优先级、I/O 优先级、内存优先级或效率模式，也可复制所选的行。详细信息面板显示所选进程的数量与资源占用合计。（[#90](https://github.com/Ray-lea/Argus/issues/90)）
- **窗口操作与进程定位**：在拥有任务栏窗口的前台进程上单击右键，菜单提供“窗口”子菜单，可将其窗口置于前台、还原、最小化、最大化或关闭。按住页面栏的“拾取窗口定位进程”按钮，拖到目标窗口上后松开，即可在进程页选中该窗口所属的进程。（[#110](https://github.com/Ray-lea/Argus/issues/110)）
- **启动页的计划任务**：启动页列出由登录或开机触发、执行程序的非系统计划任务，“位置”列表头可按注册表、启动文件夹、应用包或计划任务筛选。当前用户可直接启用、禁用或删除自己的普通权限登录任务；修改以最高权限运行或属于其他账户、所有用户或 SYSTEM 的任务，须以管理员身份运行 Argus。（[#132](https://github.com/Ray-lea/Argus/issues/132)）
- **读数阈值**：“组件 → 阈值”可为 CPU 与 GPU 的利用率和温度、内存占比、显存占比、磁盘活动时间与温度、电池电量和网络收发速率设置阈值：“偏高”显示琥珀色，“严重”显示红色，“持续”可选立即或 3、5、10 秒。桌面监控与任务栏监控共用这些设置，托盘图标的“走势”“占比”“数字”样式按 CPU 利用率的阈值变色。
- **读数卡片**：指针停在任务栏监控或桌面监控的 CPU、内存、GPU、磁盘或网络读数上时，卡片显示设备信息与最近 60 次采样的曲线，任务栏上同一设备的相邻读数共用一张卡片。卡片列出占用该设备最多的 5 个应用：GPU 卡片只统计该 GPU 的引擎，磁盘与网卡卡片的应用速率按全部磁盘或网卡合计。单击应用可定位进程，右键菜单可打开文件位置或结束进程，卡片底部可转到性能页或历史页。
- **任务栏监控外观**：在“组件 → 任务栏监控”中可调整字号与不透明度。水平任务栏的标签样式可选一行或两行，标签的“数值颜色”可选“单色”或“彩色”。（[@hansugao](https://github.com/hansugao) [#195](https://github.com/Ray-lea/Argus/pull/195)、[#170](https://github.com/Ray-lea/Argus/issues/170)）
- **任务栏数值格式**：“数值格式”可选“标准”“紧凑”或“平稳”，默认为“标准”。展开“调整各项”可分别设置速率写法、速率的最小单位、小数位、百分号与数值平滑。
- **任务栏读数名称与顺序**：“显示的读数”可为每项读数设置最多 12 个字符的名称，磁盘读取与写入、网络接收与发送均可交换顺序，一行与两行布局同时生效。空间不足时只显示完整的读数，其余项以“+N”注明数量，指针停在“+N”上可查看这些读数。（[#174](https://github.com/Ray-lea/Argus/issues/174)）
- **托盘奔跑动画**：“组件 → 托盘”的“托盘图标”新增“奔跑”样式，猫的跑动速度随 CPU 占用变化，颜色随内存占用变化。（[@hansugao](https://github.com/hansugao) [#196](https://github.com/Ray-lea/Argus/pull/196)、[#170](https://github.com/Ray-lea/Argus/issues/170)）
- **字体**：“设置 → 语言与外观”可选择“界面字体”与“等宽字体”，后者用于路径、命令行、网络地址与端口；“组件 → 任务栏监控”可单独选择字体。（[#242](https://github.com/Ray-lea/Argus/issues/242)）
- **渲染 GPU**：“设置 → 动画”新增“渲染 GPU”，默认为“自动”。在混合显卡笔记本上可指定硬件加速使用的显卡，休眠唤醒或连接显示器后仍优先使用所选显卡；所选显卡不可用时，自动改用其他可用的显卡。重新打开显卡列表时，可选择运行中接入的显卡，已移除的所选显卡标为不可用。（[#201](https://github.com/Ray-lea/Argus/issues/201)）
- **窄小窗口**：窗口客户区最小可缩至 309 × 312 逻辑像素，可放入 Windows 贴靠布局的窄栏。宽度不足时导航收窄或移至顶部，性能页可通过“切换设备”选择收起的设备；进程页高度不足时，部分页面栏控件移入“更多操作”。（[@shteudguy](https://github.com/shteudguy) [#225](https://github.com/Ray-lea/Argus/pull/225)）
- **首次启动引导**：第一步新增主题选择，新增的“托盘与监控”一步可选择托盘图标样式，并开启任务栏监控与桌面监控。“保持最新”一步可开启或关闭“有新版本时发送通知”，最后一步列出 Ctrl+1–9 切换页面等常用操作。
- **韩语**：界面、安装程序与更新日志新增韩语。（[@jinhyeok694](https://github.com/jinhyeok694) [#181](https://github.com/Ray-lea/Argus/pull/181)、[#117](https://github.com/Ray-lea/Argus/issues/117)）
- **复制网络地址**：性能页在网络适配器的每个 IPv4 地址、IPv6 地址与物理地址旁提供复制按钮，展开列表后显示的地址同样可以复制。（[#208](https://github.com/Ray-lea/Argus/issues/208)）
- **特权服务状态**：内核传感器经特权服务读取时，若 Windows 服务管理器确认服务意外停止，Argus 在本次运行中提示一次，单击“查看”可打开设置中的特权服务卡片。所选时段没有 CPU 核心电压等内核传感器读数时，历史页的轨道注明传感器已关闭或不可用，并提供设置入口。

### 性能

- **采样与数据刷新**：进程查询与硬件采集并行执行，界面直接读取采样结果。在约 610 个进程的发布构建对照中，单次采样的中位耗时由 27.3 毫秒降至 12.4 毫秒，进程页与性能页的私有提交内存下降约 10%–14%。
- **列表滚动与历史图表**：在 165 Hz 显示器上高速滚动服务列表时，单帧绘制耗时下降约 38%；平移历史曲线与滚动历史进程表时，单帧绘制耗时下降约 34%。在历史曲线上移动指针或滚动进程详情时，GPU 开销也有所降低。
- **曲线动画与软件渲染**：“曲线动画”设为“均衡”或“省电”时，减少画面无需更新时的窗口唤醒。关闭“硬件加速”后，平移历史曲线与滚动历史进程表的每帧 CPU 周期数减少约 73%。
- **后台常驻**：在发布构建对照中，主窗口隐藏到托盘后的专用显存由约 90–99 MiB 降至 47–48 MiB，私有提交内存下降约 15%–27%。大量进程集中退出后，Argus 回收空闲的采样内存。
- **显存与常驻内存**：单色曲线、高分辨率进程概况图与 4K 窗口中的图表占用更少的显存。在 1720 × 1063 客户区的曲线刷新对照中，进程页的专用显存减少约 6 MiB，CPU 多核视图减少约 13 MiB。界面文案只加载正在使用的语言；使用 NVIDIA 显卡时，读取传感器后的常驻内存另减少约 20 MiB（RTX 4060 Laptop 实测）。
- **进程观察**：打开存有 131,072 条记录的进程观察文件时，观察数据占用的堆内存由约 29 MiB 降至约 17 MiB。
- **高缩放下的列表滚动**：在 150% 有效缩放、含 62 个长命令启动项的发布构建对照中，滚动帧率由每秒约 29–30 帧升至 100 帧，界面线程每秒占用的 CPU 时间减少约 57%–58%。同期最忙 GPU 引擎的占用由约 1.0% 升至 1.6%。

### 修复

- **CPU 温度与锁频**：Argus 停止读取 ACPI 热区温度，避免这项查询触发部分笔记本的固件限制 CPU 频率。CPU 温度取自处理器内部的传感器，优先使用封装温度，缺失时使用最高核心温度。（[#218](https://github.com/Ray-lea/Argus/issues/218)、[#226](https://github.com/Ray-lea/Argus/issues/226)）
- **启动与刷新**：部分电脑读取 Windows 能耗或处理器计数器时会等待数秒。Argus 现在在后台读取这些计数器，启动与刷新不再等待慢查询完成。能耗计数器在 Argus 启动后才就绪时，CPU 功耗随后恢复显示，不再缺测到重启 Argus。创建窗口时，如果显卡无法初始化渲染器，Argus 会尝试其他显卡或软件渲染以打开窗口。（[#246](https://github.com/Ray-lea/Argus/issues/246)、[#253](https://github.com/Ray-lea/Argus/issues/253)、[#266](https://github.com/Ray-lea/Argus/issues/266)）
- **任务管理器替换**：资源管理器崩溃后以受限权限重新启动时，任务管理器入口仍可打开 Argus，也可重新开启替换。Windows 10 上以标准权限打开系统任务管理器时，Argus 按需请求管理员授权。开启替换时若安全软件短暂占用启动器，Argus 最多等待 10 秒并重试。（[#257](https://github.com/Ray-lea/Argus/issues/257)、[#253](https://github.com/Ray-lea/Argus/issues/253)）
- **特权服务与安全软件**：Windows 拒绝启动特权服务时，Argus 在 30 秒内重试，仍被拒绝时提示可将服务目录加入安全软件的信任列表。写入管理员启动器和授权记录时，Argus 同样等待短暂的文件占用结束。受保护目录未通过检查时，提示指明目录与原因。（[#217](https://github.com/Ray-lea/Argus/issues/217)）
- **特权服务维护**：其他程序已接管任务管理器入口时，Argus 仍可更新或修复特权服务，并保留现有入口和恢复文件。检测到正在运行的服务协议较旧后，Argus 记住结果，不再在每次读取传感器、磁盘或网络数据时重新检查服务。低完整性进程的连接不再占用处理请求的名额，传感器读取与服务操作可继续进行。
- **卸载特权服务**：任务管理器替换已恢复、且入口未被其他程序接管时，卸载服务会一并删除替换的启动器、恢复程序与恢复记录，不再将这些文件留在 `Argus Privileged` 目录中。卸载确认框说明是否会恢复 Windows 任务管理器，或保留其他程序的配置。
- **安装**：修复部分电脑安装或更新时，版本检查程序因找不到系统函数 GetWindowSubclass 而弹出“无法找到入口”的问题。在已受保护的安装文件夹中覆盖安装时，即使复制中断，原程序仍可启动。清理旧文件时，若可写文件夹中途变成目录联接，Argus 会保留联接目标中的文件。旧安装文件夹无法移开且其中的文件无法删除时，安装程序提示重试。旧文件被占用时，可解除占用后重试，也可取消升级并保留原程序和卸载器。
- **应用内更新**：更新检查与下载仅接受 HTTPS 重定向，直连 GitHub 时只向 GitHub 请求安装包，下载上限为 512 MiB。稳定版通道会滤除误送的预发布版。Argus 检查发现已下载的版本被撤回时立即停止提供，即使替代版本下载失败也不会再提供。安装时使用已验签的文件，缓存路径中的目录联接无法将它替换。启动安装程序后，Argus 移除托盘图标并关闭任务栏监控。
- **AMD 锐龙传感器**：支持 Ryzen 5 7500F 等单 CCD Raphael 处理器的传感器表 0x00540104，受支持的锐龙 APU 与 Raphael 处理器可在 CPU 概览中查看“温度上限”。PCI 总线短暂繁忙时，封装与 CCD 温度分别沿用最近 3 秒内的有效值；部分 APU 的传感器暂时拒绝读取时重试一次。（[#219](https://github.com/Ray-lea/Argus/issues/219)、[#234](https://github.com/Ray-lea/Argus/issues/234)、[#235](https://github.com/Ray-lea/Argus/issues/235)）
- **CPU 与 GPU 读数**：Intel 混合架构与移动处理器优先采用 Windows 报告的基准速度。双显卡笔记本的 GPU 编号按系统任务管理器的顺序排列，独立显卡唤醒后立即尝试读取传感器。未接线的风扇不再显示 65,535 RPM，部分 AMD 显卡的“最高温度”恢复为正确的摄氏度数值。独立显卡在两次采样之间短暂工作后已休眠时，Argus 跳过可能将其唤醒的驱动查询。（[#219](https://github.com/Ray-lea/Argus/issues/219)）
- **多显卡的历史记录**：对于已按显卡记录的数据，历史页各显卡使用率轨道的悬停提示按进程在该显卡上的占用排列。所选时段含有未区分显卡的记录时，提示注明排行使用所有 GPU 上的占用。（[#213](https://github.com/Ray-lea/Argus/issues/213)）
- **NVMe 健康日志**：切换原始值的进制时，读写命令数、通电时间等项目的数值仍按十进制显示。
- **历史进程表**：单击“磁盘”“电源使用情况”“记录时长”等列表头可按该列排序。跟随最新读数时，新进程尚未取得的资源计数留空。上一次读取完成前更改所选时刻、时段或趋势读数时，进程表显示最后一次选择的结果，不再停在之前的结果。历史页的日期、时间和时间范围按界面语言的习惯显示。
- **设置的保存**：切换主题、语言或快捷键时，界面在设置写入磁盘期间继续响应。连续更改多项设置或在保存期间退出时，Argus 会保存后续的改动。主题或语言已切换但保存失败时，通知说明下次启动可能恢复原设置。偏好迁移保存失败后，重新选择并保存的历史时间范围在下次启动时仍然有效。
- **设置文件被占用**：启动时设置文件持续被其他程序占用，Argus 本次以默认设置运行，不覆盖原文件。本次运行暂停历史记录、快捷键与更新检查，设置页注明原因；关闭占用该文件的程序后重新启动 Argus，即可恢复原有设置。
- **设置与历史中的时间**：“上次检查”与历史记录的“最早记录于”按该时刻所在的夏令时偏移显示，不再相差一小时。历史区间跨越夏令时切换时，进程表标题与提示分别标注起止时刻的 UTC 偏移。
- **进程操作的目标**：Argus 在结束进程等操作前核对进程身份。即使目标记录的创建时间为零，也会核对当前进程，避免对复用同一 PID 的其他进程执行操作。进程退出后，即使新进程复用了它的 PID，旧行也不会显示新进程的路径、描述或图标。
- **进程列表**：指针悬停暂停排序时，打开右键菜单会保持行序。资源管理器含有多个进程时，重新启动过桌面外壳后仍可从菜单再次重新启动。从详细信息面板中的父进程、历史页或文件占用检查转到进程时，列表滚动到目标行。暂停排序期间，新进程按所属应用或进程树分支插入。进程改换分类或列表改按用户分组时，各行仍显示在所属标题下。（[#228](https://github.com/Ray-lea/Argus/issues/228)、[#248](https://github.com/Ray-lea/Argus/issues/248)）
- **空列表的键盘导航**：列表的搜索或筛选结果为空时，按 ↑、Page Up 或 End 键不再导致 Argus 崩溃。
- **进程页的视图与排序**：保存的进程视图名称无法识别时，进程页按默认的“按应用”视图打开；保存的排序列无法识别时改按 CPU 排序，已保存的升序或降序仍有效。
- **转到服务**：服务页只显示已停止的服务时，从进程转到正在运行的服务，会清除筛选并选中该服务。搜索或筛选隐藏了所选服务时，页面栏中的启动、停止与重新启动按钮随即停用。
- **启动页**：按“位置”排序时按界面显示的名称排列。命令以制表符分隔参数，或只写程序名、须在 PATH 中查找时，启动页可找到对应的程序文件，不再误标“文件不存在”。
- **谁在占用文件**：上一次查询完成前拖入另一组文件时，对话框显示后一组文件的占用程序。
- **打开文件位置**：将 Directory Opus 等文件管理器设为打开文件夹的默认程序后，“打开文件位置”使用该程序；文件管理器已向 Windows 登记窗口时，还会选中目标文件。（[#210](https://github.com/Ray-lea/Argus/issues/210)）
- **StartAllBack 经典任务栏**：任务栏监控按按钮区可让出的空间排列读数，避免遮挡任务按钮，关闭监控时归还占用的空间。（[@youxiaohou](https://github.com/youxiaohou) [#224](https://github.com/Ray-lea/Argus/pull/224)）
- **监控的显示位置与文字**：使用 Win+P 切换投影模式后，恢复扩展显示时，任务栏监控移回所选的显示器。在 125% 等缩放下，桌面监控的列表面板可完整显示“内存”“电池”等名称。任务栏监控使用两行标签、放不下全部读数时，按设定顺序显示排在前面的读数。（[#241](https://github.com/Ray-lea/Argus/issues/241)）
- **监控读数取整**：温度显示为整数时，半度按远离零的方向取整，与整数阈值的变色判定一致。托盘提示中的 CPU 和内存百分比也按同一规则取整。
- **图表与对话框**：图表填充的明暗渐变更平滑，指针悬停在进程概况带上时不再出现闪烁条纹。切换对话框时，背景遮罩的亮度平滑过渡。
- **时间范围与引导的排版**：宽度不足时，“自定义时间范围”将日历与事件上下排列，日期和事件均可见。分数缩放下同一周的日期保持同一行。首次启动引导的按钮会换行，放大界面后仍可单击。
- **曲线刷新**：启用硬件加速时，曲线不再偶尔沿用旧的图像而漏显新的采样。指针停在 CPU 核心卡片上时，提示中的温度、频率、利用率与内核时间随采样更新。
- **下拉列表**：用键盘移动高亮项时，列表随之滚动，高亮项保持可见；打开时滚动到当前选项。
- **滚轮滚动**：快速滚动列表时反向拨动滚轮，列表从上一帧显示的位置折返。Windows 设为每格滚动一屏时，列表每格翻一页。启用窗口化可变刷新率时，静态页面上的滚动不再先停顿再跳动。（[#256](https://github.com/Ray-lea/Argus/issues/256)、[#269](https://github.com/Ray-lea/Argus/issues/269)）
- **内存与显存**：修复部分 NVIDIA 驱动在曲线持续滚动时造成的内存增长。滚动进程列表后，Argus 及时释放已停用的曲线图层所占的显存；关闭最后一个对话框后，对话框图层占用的显存也立即释放。移除磁盘、网络适配器或电池后，性能页释放对应的预览曲线，反复插拔设备不再积累这些曲线的内存。
- **错误提示**：结束进程、调整优先级、操作服务或断开连接失败时，通知说明目标、操作和原因。系统错误消息优先使用界面语言，错误码以十六进制显示，更新、文件读写与选择对话框的常见错误也有对应说明。Windows 拒绝已有管理员权限或已通过特权服务执行的进程操作时，提示说明进程可能受保护。
- **译文**：繁体中文的历史页与操作提示统一使用“特殊權限服務”，西班牙文的进程与服务操作提示统一使用敬称。简体中文与繁体中文安装程序统一了提示关闭正在运行的 Argus 时的用词。

### 其他

- **界面框架**：GPUI Kit 升级至 0.12.0，GPUI 升级至 0.3.15。窗口在其他虚拟桌面上时暂停绘制，切回后在下一次屏幕刷新时重绘；在表格中用键盘移动选择时，目标行或列滚入可见范围。单独对照框架升级前后的发布构建，快速平移和滚动历史页时的 CPU 时间减少约 20%。
- **依赖**：Windows 接口库 `windows` 升级至 0.101.0。`heapless` 升级至 0.9.4，修复 RUSTSEC-2026-0574 至 RUSTSEC-2026-0582 共九项内存安全公告。JSON 解析库 `serde_json` 升级至 1.0.157，修复 RUSTSEC-2026-0649 与 RUSTSEC-2026-0650 两项安全公告。这些更新随 Argus 安装，无需另行操作。

### 升级提示

- **特权服务**：安装版升级时会尝试更新已安装的特权服务。免安装版仍在使用旧服务，或安装程序未能更新服务时，在“设置 → 权限 → 特权服务”中单击“更新服务”并完成管理员授权。服务更新前，依赖它的读数暂缺，手动操作与规则按 Argus 自身的权限执行。
- **CPU 温度**：从本版起，关闭内核传感器时不再采集新的 CPU 温度，已记录的历史仍可查看。在支持的 x64 电脑上，可在“设置 → 权限”中开启“内核传感器”，继续显示与记录 CPU 温度。
- **从 0.5.0 升级**：v0.5.0 写下的历史文件无法查看，升级后当天继续记录还会覆盖当天的旧文件。需要保留这些文件时，升级前退出 Argus 并备份历史文件夹，见[旧版升级与数据](https://github.com/Ray-lea/Argus/blob/main/docs/guide/settings/updates.md#旧版升级与数据)。
- **从 0.4.x 或更早版本升级**：仅以空值停用的全局快捷键会按默认组合 Ctrl+Alt+Esc 重新启用，可在“设置 → 快捷键”中重新关闭；只设置过“界面动画”时，“窗口过渡动画”改为跟随 Windows，可在“设置 → 动画”中重新选择。登录 Windows 后未能启动 Argus 时，在“设置 → 启动与后台”中关闭并重新开启“登录 Windows 时启动”。
- **用旧版查看多显卡历史**：0.8.0 可读取 0.7.0 的历史记录。退回 0.7.0 后，含新增分显卡数据的采样帧或汇总时段不显示进程列表，系统读数仍可查看。

## [0.7.0](https://github.com/Ray-lea/Argus/compare/v0.6.0...v0.7.0) - 2026-11-27

v0.7.0 开始提供 Windows ARM64 安装版与免安装版，主程序、特权服务与任务管理器替换均在 ARM64 上原生运行。进程页新增 27 个可选列与“创建内存转储文件”“调试”两项操作；新增字节单位设置，任务栏监控支持垂直任务栏，有新版本时可发送 Windows 通知。本版还减少了界面静止时的重绘，并修复 Ryzen 9000 传感器、任务栏监控遮挡开始按钮、特权服务注册被删除后无法重新安装等问题。

本版完整重写了文档站，各项功能的详细用法可前往[文档站](https://argustask.com/docs/)查看。

### 破坏性变更

- **列菜单**：进程列表的表头右键菜单不再按分类显示或隐藏列。单击菜单中的“选择列…”，在对话框中选择要显示的列。

### 新功能

- **Windows ARM64**：提供 ARM64 安装版与免安装版，主程序、特权服务、管理员运行与任务管理器替换均原生运行，应用内更新按 ARM64 版进行。性能页显示 ARM64 处理器的厂商、型号、指令集与虚拟化状态，CPU 功耗取自 Windows 能量计量；暂不提供内核传感器。（[#172](https://github.com/Ray-lea/Argus/issues/172)）
- **进程列**：“选择列”对话框新增 27 个可选列，包括运行时长、内核与用户 CPU、上下文切换、共享工作集、分页池与非分页池、硬缺页，以及磁盘与 I/O 的读写次数和累计值。未选中这些列时，采样开销不变。
- **详细信息面板**：列出进程列表全部可选列的读数，资源与累计两节增加上下文切换、硬缺页与每秒请求次数，工作集、提交大小等读数后附峰值。“复制详细信息”同样包含这些项。
- **内存转储与调试**：单个进程的右键菜单新增“创建内存转储文件”与“调试”。转储文件写入临时文件夹，完成后通知给出路径；系统登记了即时调试器时，“调试”启动该调试器并附加到进程。（[#169](https://github.com/Ray-lea/Argus/issues/169)、[#197](https://github.com/Ray-lea/Argus/issues/197)）
- **字节单位**：“设置 → 数据与历史”新增“字节单位”，可选传统风格（默认）、二进制 IEC 或十进制 SI。内存、存储容量、传输速率、图表刻度与各监控的读数随之切换。（[#156](https://github.com/Ray-lea/Argus/issues/156)）
- **垂直任务栏**：任务栏位于屏幕左侧或右侧时，任务栏监控沿任务栏竖排读数，四种样式均有竖排布局，只显示放得下的几项。（[#177](https://github.com/Ray-lea/Argus/issues/177)）
- **新版本通知**：窗口隐藏在托盘或未处于前台时，安装版在新版本下载并通过校验后、免安装版在发现新版本时发送 Windows 通知，单击通知即打开更新对话框。在“设置 → 更新”中关闭“有新版本时发送通知”后，改为在窗口显示时于右下角提示。
- **切换页面**：Ctrl+Tab 与 Ctrl+Shift+Tab 切换到下一个或上一个页面，到末尾后从另一端继续。（[#185](https://github.com/Ray-lea/Argus/issues/185)）
- **顶部导航**：页面栏空间不足时，顶部导航的标签先收为图标，指针悬停显示页面名称与快捷键；仍放不下时，页面控件才移到下一行。（[#87](https://github.com/Ray-lea/Argus/issues/87)）
- **文档站**：完整重写全部文档。新增“入门”一节，包括快速入门、什么是 Argus、安装与更新，以及与系统任务管理器的对比；使用指南按界面拆分为进程、性能、服务与启动项、连接、历史等页面，并按代码核对、补全了说明。

### 性能

- **界面重绘**：内容不变的可见窗口不再随每次屏幕刷新重绘。在 160 Hz 显示器上，Argus 设置页静止时每秒的 CPU 周期约减半；动画与滚动的呈现帧率不变。

### 修复

- **托盘图标**：默认样式改为“应用图标”，避免“走势”在深色任务栏上难以辨认；“组件”页改用下拉框选择托盘图标的样式。（[#178](https://github.com/Ray-lea/Argus/issues/178)）
- **任务栏监控**：任务栏按钮居中时，读数不再遮住开始按钮与任务按钮，只显示放得下的几项。组策略禁用小组件时，不再为小组件按钮留出空白。
- **桌面监控**：开机或重新启动 Argus 后，已开启的桌面监控直接显示，无需重新开关。
- **Ryzen 9000**：CCD 内有禁用核心的型号（如 Ryzen 9 9900X3D）不再显示“未识别的传感器表”，可读取 PPT、TDC 的当前值与上限。核心映射校验通过后，还显示每核温度、电压与 C0／C1／CC6 驻留比例。（[#203](https://github.com/Ray-lea/Argus/issues/203)）
- **GPU 与 CPU 读数**：独立显卡休眠时，GPU 页保留最近读到的“最高核心频率”。开启内核传感器、后台刷新间隔为 30 秒时，CPU 功耗与有效频率不再时有时无，后台期间的历史记录也不再缺少这几项。
- **特权服务与内核传感器**：服务的注册被安全软件或清理工具删除后，可在 Argus 中直接重新安装，无需先重新启动 Windows。PawnIO 被卸载或设备被删除后，已安装的驱动不高于 2.2.0 时，重新开启内核传感器即可自动重装驱动。
- **管理员运行**：任务计划程序残留同名注册时，仍可开启管理员运行；注册被拒绝时，提示可能受到 360 等安全软件的拦截。错误提示中的错误码只显示一次，HRESULT 以十六进制显示。
- **任务管理器替换**：开启替换后，管理员账户单击“临时打开系统任务管理器”不再没有反应。Argus 无响应时，任务管理器入口改开系统任务管理器，不再多等一轮超时。
- **从右向左的文字**：进程名称、描述与搜索框中的阿拉伯文、希伯来文等从右向左书写的文字不再倒序显示。（[#155](https://github.com/Ray-lea/Argus/issues/155)）
- **菜单与面板**：靠近窗口底部展开的长子菜单，末项不再被窗口底边截去。详细信息面板按最长的名称调整名称栏宽度，“专用 GPU 内存”等名称不再折成两行。Mica 窗口关闭对话框时，卡片不再闪白。
- **更新后的图标**：安装或更新后，桌面快捷方式与固定到任务栏的 Argus 立即显示新图标，无需重新启动电脑。

### 升级提示

- **特权服务**：通信协议仍为第 12 版。Ryzen 9000 读数、后台的内核传感器功耗、任务管理器替换的修复，以及 Windows 11 24H2 之前以标准权限运行时的磁盘读写次数，均在服务更新后生效。安装版升级时会更新已安装的服务；免安装版须在“设置 → 权限 → 特权服务”中单击“更新服务”。
- **ARM64 电脑上的安装版**：0.6.0 在 ARM64 电脑上仍下载 x64 安装包，x64 安装程序会提示改用 ARM64 版并退出。须从官网下载 `Argus_0.7.0_arm64-setup.exe`，覆盖安装到原位置，设置与历史数据保留；此后可在应用内更新 ARM64 版。
- **ARM64 电脑上的免安装版**：退出 Argus，改用 `Argus_0.7.0_arm64.exe` 替换原程序。已开启“允许以管理员身份运行”时，先关闭该选项，替换后从新版重新开启。
- **托盘图标**：此前未改过样式的托盘图标，升级后显示应用图标。需要实时显示 CPU 占用时，在“组件”页的“托盘图标”中选择“走势”“占比”或“数字”。

## [0.6.0](https://github.com/Ray-lea/Argus/compare/v0.5.0...v0.6.0) - 2026-11-23

v0.6.0 换用全新的点阵性能图应用图标，重新设计主窗口界面，精简标题栏、重排页面栏与状态栏，并新增置顶显示按钮。新增“组件”页，可在托盘、桌面与任务栏实时显示系统读数；重构历史页，支持多轨道曲线、资源事件与跨次运行的进程观察。进程页新增资源泄漏提示与电源使用情况列，进程、服务、启动与连接页均支持内容复制与 CSV 导出，服务与启动项支持删除；性能页新增 NPU 监控，同时加入触屏操作与硬件加速开关。本版还大幅降低列表滚动与界面重绘开销，修复部分 Intel RST VMD 系统打开磁盘详情时触发蓝屏的问题，并避免唤醒已断电的独立显卡与停转硬盘。

### 破坏性变更

- **历史记录**：本版改用新的存储格式，历史页仅显示 0.6.0 及之后记录的数据。升级后首次写入当日记录时，会替换当天的旧格式文件；旧版 Argus 也无法读取新版记录。
- **特权服务协议**：通信协议从第 11 版升至第 12 版。通过特权服务执行结束进程、调整 I/O 或内存优先级等操作前，须先更新旧版服务。

### 新功能

- **应用图标**：换用全新的点阵性能图图标，针对不同尺寸单独排布点阵，在任务栏、标题栏与更新后的快捷方式中均保持清晰。关于页与首次启动引导先由点阵拼出标志，再转为最近 10 次 CPU 占用的动态点阵图；关闭“界面动画”时直接显示点阵图。
- **标题栏**：精简为仅保留应用标识、宽度自适应的搜索框与 Windows 标准尺寸窗口按钮，其余空白处均可拖动窗口。新增图钉按钮以切换“置顶显示”，状态在重启后保留。（[#121](https://github.com/Ray-lea/Argus/issues/121)）
- **页面栏与状态栏**：页面控件与“更多操作”移至导航标签旁，进程视图切换按钮改用图标。“更多操作”收纳“运行新任务…”（Ctrl+N）、“查找占用文件的进程…”与快捷键说明，服务页还可直接打开 Windows 服务管理器。状态栏提供暂停刷新与刷新频率按钮，版本号兼作更新进度与安装入口。（[#87](https://github.com/Ray-lea/Argus/issues/87)）
- **组件页**：新增“组件”页，集中管理托盘与后台常驻选项，并可开启桌面监控和任务栏监控（两者均默认关闭）。从托盘或监控打开设置时，侧栏自动定位到对应分组。
- **实时托盘图标**：托盘图标默认以“走势”实时显示 CPU 占用，也可切换为“占比”“数字”或“应用图标”；前三种实时样式在占用达到 80% 时以琥珀色提示。指针悬停时显示实时读数卡片，右键单击打开快捷面板，列出 CPU 占用最高的三个进程与常用操作。
- **托盘卡片与快捷面板**：悬停卡片按当前语言与字号自适应排版，关闭卡片后改用系统提示。单击快捷面板中的读数可直达性能页对应设备；从隐藏图标区打开面板时，该区域保持展开。（[@digital-bombyx](https://github.com/digital-bombyx) [#113](https://github.com/Ray-lea/Argus/pull/113) [#153](https://github.com/Ray-lea/Argus/pull/153)）
- **桌面监控**：以桌面小窗口常驻显示实时读数，支持“横条”与“面板”两种显示方式，其中面板提供“列表”“曲线”“仪表”三种样式。拖动时自动限制在当前显示器工作区内，支持置顶显示、锁定位置、鼠标穿透与不透明度调节。
- **任务栏监控**：在任务栏常驻显示实时读数，提供“标签”“曲线”“胶囊”与“大数字”四种样式。可在组件页或右键面板实时预览并切换样式；右键面板还支持选择显示器、勾选读数与拖动排序，调整立即生效。（[#28](https://github.com/Ray-lea/Argus/issues/28)、[#123](https://github.com/Ray-lea/Argus/issues/123)）
- **多显示器与窗口切换**：所选显示器断开时，任务栏监控暂移至主显示器，重连后自动移回。单击任务栏监控或托盘图标，可在窗口未被遮挡时隐藏主窗口，或在窗口隐藏、最小化、被遮挡时将其调至前台；双击桌面监控可打开主窗口。
- **监控读数**：桌面监控与任务栏监控共提供 18 种读数，涵盖温度、频率、功耗与风扇转速。支持为每块显卡、磁盘与网卡单独勾选，并可拖动类别或单项读数排序。任务栏监控以设备颜色区分名称，同一 CPU 或 GPU 的后续读数直接标注参数名称。
- **监控刷新间隔**：桌面监控或任务栏监控开启期间，Argus 沿用主窗口的刷新频率进行采样。当最小化或后台常驻间隔与该频率不同时，设置页会注明当前实际间隔，同时保留监控关闭后恢复使用的间隔选项。
- **历史页**：全面重构为多轨道阶梯曲线图表，每条轨道均可叠加第二项读数。支持按名称或设备搜索读数，拖动调整轨道顺序与高度；轨道超出可视区域时可在图表内滚动查看。
- **浏览历史曲线**：滚轮围绕指针所在时刻缩放；缩放、单击曲线或拖选时段会暂停跟随最新读数。单击“回到最新”、右键单击图表或按 End 可恢复跟随。无记录时段以斜纹标示，最近 10 分钟按实际采样间隔显示。（[#79](https://github.com/Ray-lea/Argus/issues/79)、[#129](https://github.com/Ray-lea/Argus/issues/129)）
- **历史曲线与游标**：跟随最新读数时，阶梯曲线随时间持续推进，指针所在轨道的游标随曲线经过实时更新读数。切换时段或纵轴量程时曲线平滑过渡，叠加曲线淡入淡出；再次查看已打开过的较长时段时加载更快。
- **时间范围与事件**：下拉列表提供 5 分钟、3 小时、1 天、3 天与“自定义…”；在“自定义时间范围”对话框中可通过日历选定日期，或输入精确的起止时间。勾选“显示 30 天概览与事件”可查看按小时分布的热力图，并列出 CPU 高负载、内存紧张与记录空档等事件。
- **历史进程表**：支持搜索所选时刻或区间内的进程，按名称排序时分为应用、后台进程与 Windows 进程。展开同名分组可查看前四个实例及其余实例的合计；右键菜单支持在图表中叠加该程序的曲线，或复制名称与 PID。
- **历史曲线提示**：悬停在 CPU 等可按进程统计的轨道上时，提示框列出占用最高的五个进程；进程数轨道列出实例最多的五个程序及其余程序合计。温度、电池电量等读数仅显示设备数据。
- **历史记录内容**：新增 CPU 频率、功耗与温度、内存细分、电池读数，以及每块磁盘、显卡与每个网络适配器的独立读数。在“设置 → 数据与历史”中可按类别勾选记录项，选择每帧记录约 20 个、约 40 个或全部活跃进程，并实时查看预计每日占用空间。
- **历史存储**：支持分别设置时间与空间保留上限，先达到者生效；默认保留 30 天、上限 2 GB，超过 7 天的记录自动按分钟合并，保留平均值、峰值与占用最高的进程。更改保存位置时可选择是否一并迁移现有历史与观察记录；若目标文件夹已有其他文件，则自动存入其中的“Argus History”子文件夹。
- **进程观察**：在进程右键菜单或详细信息面板中选择“观察进程”，即可按运行实例持续记录同一路径程序的 14 项读数（涵盖内存、CPU、GPU、磁盘、I/O、网络、线程与句柄）；无法读取路径时仅观察当前实例。开始后自动进入“历史”下的“进程观察”，可切换各次运行实例，并以多轨道图表对比读数。（[@hayxe1](https://github.com/hayxe1) [#82](https://github.com/Ray-lea/Argus/pull/82)）
- **观察记录**：最近 10 分钟按实际采样间隔显示，更早时段从磁盘读取。记录最多保留 7 天，达到容量上限时优先清理最早的数据；停止记录会保留已有数据，重启 Argus 后需重新开始观察。
- **进程分组**：“应用”“后台进程”“Windows 进程”与各用户分组以不同颜色区分。滚动列表时，当前分组标题固定在顶部，滚动条旁标出各组位置并显示当前组名。开启“隐藏系统进程”后，进程统计同时显示已隐藏的进程数。（[#88](https://github.com/Ray-lea/Argus/issues/88)）
- **进程电源使用情况**：新增“电源使用情况”与“电源使用情况趋势”两项可选列（默认隐藏），结合 CPU、GPU 与磁盘活动估算耗电水平。前者反映当前耗电等级，后者显示最近约两分钟的平均等级。（[#134](https://github.com/Ray-lea/Argus/issues/134)）
- **进程优先级**：右键菜单新增设置 I/O 优先级与内存优先级，详细信息面板及可选列同步显示。“基本优先级”改用类别名称展示，特殊值保留数字，排序仍按数值进行。（[@digital-bombyx](https://github.com/digital-bombyx) [#80](https://github.com/Ray-lea/Argus/pull/80) [#116](https://github.com/Ray-lea/Argus/pull/116)）
- **悬停暂停排序**：指针悬停在进程列表上暂停排序时，排序列的表头显示暂停图标，状态栏同步提示“排序已暂停”。“设置 → 语言与外观”新增“指针悬停时暂停排序”开关，默认开启。（[#86](https://github.com/Ray-lea/Argus/issues/86)）
- **资源泄漏提示**：进程页自动检测句柄泄漏、子进程累积与残留进程，单击表头的琥珀色标记即可快速定位。详细信息面板列出判断依据、数量走势与处理建议，进程退出后标记随下次采样更新。支持按程序忽略提示，并可在“设置 → 语言与外观 → 资源泄漏提示”中恢复已忽略的程序或关闭该功能。
- **复制表格内容**：进程、服务、启动与连接页均支持通过右键菜单复制当前单元格内容、名称或详细信息。在进程页按 Ctrl+C 可复制名称，按 Ctrl+Shift+C 可复制详细信息；已选中文本时，Ctrl+C 优先复制所选文字。（[@digital-bombyx](https://github.com/digital-bombyx) [#161](https://github.com/Ray-lea/Argus/pull/161)、[#91](https://github.com/Ray-lea/Argus/issues/91)、[#150](https://github.com/Ray-lea/Argus/issues/150)）
- **导出 CSV**：在进程、服务、启动或连接页的“更多操作”菜单中选择“导出当前页为 CSV…”，即可导出完整列表（包含滚动区域外的行），并保留当前的列顺序、筛选、排序、显示单位与分组展开状态。（[#139](https://github.com/Ray-lea/Argus/issues/139)）
- **详细信息面板**：“资源”小节新增工作集峰值、虚拟地址空间、I/O 速率与电源使用情况；新增“累计”小节，展示用户态与内核态 CPU 时间、各类 I/O 字节数和缺页次数。右上角的复制按钮可按小节复制全部有读数的项目。
- **连接页**：支持按应用折叠分组显示连接，搜索时自动展开匹配的分组。服务页与连接页的状态筛选移至“状态”列的表头；连接页还新增按 TCP、TCPv6、UDP 或 UDPv6 筛选，可与状态筛选组合使用。（[@digital-bombyx](https://github.com/digital-bombyx) [#152](https://github.com/Ray-lea/Argus/pull/152)）
- **删除服务与启动项**：右键菜单新增“删除”操作，经确认后即可删除服务或启动项。正在使用的服务会在停止且释放后由 Windows 移除；启动文件夹中的条目将移至回收站，应用包启动任务仍仅支持禁用。（[#114](https://github.com/Ray-lea/Argus/issues/114)、[#146](https://github.com/Ray-lea/Argus/issues/146)）
- **应用包服务**：当 Windows 拒绝修改应用包服务的启动类型时，经确认可直接写入注册表，并在列表中标出需重启后生效的启动类型。操作失败时，提示会写明服务名称以及权限或系统保护限制。（[@digital-bombyx](https://github.com/digital-bombyx) [#112](https://github.com/Ray-lea/Argus/pull/112)、[#168](https://github.com/Ray-lea/Argus/issues/168)）
- **内存读数**：性能页的内存组成条以斜纹标出使用中的已压缩内存，悬停可查看估计存储的数据量与节省的内存。进程页的内存提示也分别说明整机占用、进程专用工作集与分组总量的统计范围。（[@digital-bombyx](https://github.com/digital-bombyx) [#81](https://github.com/Ray-lea/Argus/pull/81)、[#122](https://github.com/Ray-lea/Argus/issues/122)）
- **NPU**：性能页为 Windows 识别到的每块 NPU 单独显示名称、利用率与最近 60 秒的实时曲线，并将已识别的 NPU 从 GPU 列表中移出。（[@SpookySandwich](https://github.com/SpookySandwich) [#140](https://github.com/Ray-lea/Argus/pull/140)、[#135](https://github.com/Ray-lea/Argus/issues/135)、[#148](https://github.com/Ray-lea/Argus/issues/148)）
- **CPU 图表与磁盘详情**：CPU 的整体／多核视图切换与核心类型筛选移入曲线图右键菜单；多核视图的小图保持可读比例，空间不足时依次省略频率与标题。磁盘详情的 SMART 原始值默认以十进制显示，切换为十六进制后对全部磁盘生效并在重启后保留。
- **硬件加速**：“设置 → 动画”新增“硬件加速”开关，默认开启。关闭后改由 CPU 绘制界面、不再占用 GPU，切换立即生效。（[#127](https://github.com/Ray-lea/Argus/issues/127)）
- **触屏操作**：支持 Windows 触屏点按、双击、滑动滚动、长按打开菜单与拖动滚动条。远程转发的触控轻点也可正常激活主窗口内的控件，文本框获得焦点时按需呼出触摸键盘。（[#73](https://github.com/Ray-lea/Argus/issues/73)）
- **关于页**：新增“复制诊断信息”按钮，可一键复制版本、运行状态、硬件与显示设置，便于附入问题报告。官网与 GitHub 卡片下方新增快捷入口，直达下载、使用指南、更新日志、问题反馈、讨论区与发行版页面。
- **管理员程序存放位置**：特权服务、任务管理器替换与管理员运行相关程序集中存放于 `Program Files\Argus Privileged` 并采用固定文件名，安全软件按路径添加的信任在版本更新后继续有效。若安装路径位于 Program Files 之外，安装程序会通过信息图标说明上述文件的存放位置。（[@digital-bombyx](https://github.com/digital-bombyx) [#154](https://github.com/Ray-lea/Argus/pull/154)、[#136](https://github.com/Ray-lea/Argus/issues/136)、[#159](https://github.com/Ray-lea/Argus/issues/159)）

### 性能

- **界面绘制**：刷新、悬停与单击仅重绘变化区域，指针移过列表或播放图标动画时的 GPU 开销明显降低。发布构建对照中，滚动进程列表的每帧 CPU 开销减少约四成；关闭硬件加速时，列表滚动与页面切换也会复用已绘制内容。
- **首份读数**：缩短启动后的首次采集等待时间，界面更早显示初始读数。（[@hayxe1](https://github.com/hayxe1) [#119](https://github.com/Ray-lea/Argus/pull/119)）

### 修复

- **磁盘详情导致蓝屏**：查询温度与 NVMe 健康信息前先检查控制器驱动，避免部分 Intel RST VMD 系统打开磁盘详情时触发蓝屏，被跳过的项目显示为“未知”。若读取期间或随后两分钟内异常退出，下次启动将暂停自动读取，仍可手动选择“仍要读取”。（[#48](https://github.com/Ray-lea/Argus/issues/48)、[#133](https://github.com/Ray-lea/Argus/issues/133)、[#160](https://github.com/Ray-lea/Argus/issues/160)）
- **设备休眠**：在混合显卡笔记本上跳过已断电独立显卡的传感器查询，避免反复唤醒，性能页同步显示“已休眠”及原因。机械硬盘空闲时保留上次温度读数，停转后跳过温度查询，不再妨碍硬盘休眠。（[#147](https://github.com/Ray-lea/Argus/issues/147)）
- **CPU 读数**：CPU 占用改按空闲周期计算，修正将空闲循环计入负载导致的读数偏高。修复 Windows 10 上混合架构处理器频率缺失，以及部分 Intel 处理器无法区分性能核与能效核的问题。（[#137](https://github.com/Ray-lea/Argus/issues/137)）
- **GPU 读数**：集成显卡上的进程不再将共享 GPU 内存计入专用 GPU 内存。无硬件 GPU 时，软件渲染不再计作进程 GPU 占用，进程页同步隐藏 GPU 列。若启动时已检测到硬件 GPU，更新驱动或接入新显卡后无需重启即可恢复或显示新读数。
- **磁盘读数**：修复 USB 外置硬盘无法读取 SMART 信息及健康状态显示为“未知”，以及 Google Drive 等虚拟驱动器盘符被错误列在磁盘 0 下的问题。
- **文件占用**：修复系统句柄总数过多时查询文件占用失败的问题。特权服务与本地查询因同一原因失败时仅提示一次；已安装特权服务时不再重复建议启用。
- **结束进程保护**：无法确认目标是否为系统关键进程时，拒绝执行结束操作，覆盖单个进程、批量操作与进程树。（[@hayxe1](https://github.com/hayxe1) [#77](https://github.com/Ray-lea/Argus/pull/77)）
- **进程页**：搜索或展开、折叠分组时保持列宽稳定；悬停暂停排序期间展开子进程也维持原有行序。修复用户分组行无法弹出右键菜单、双击展开已选行时详细信息面板意外收起，以及部分程序名称与版本信息混入多余字符的问题。
- **历史进程跳转**：从历史页转到进程时同步核对 PID、名称与启动时间，避免误选复用同一 PID 的其他进程。（[@hayxe1](https://github.com/hayxe1) [#76](https://github.com/Ray-lea/Argus/pull/76)）
- **服务与启动列表**：列宽改为按内容自动分配，双击列边界可恢复自动宽度，手动调整的宽度在重启后保留。无法获取启动项状态时，“状态”列简明显示为“无法读取”。
- **特权服务与管理员运行**：修复系统目录误判导致管理员运行与特权服务无法启用的问题。服务文件缺失时标示为“已损坏”并提供修复或卸载入口；更新或卸载期间意外断电时保留可用服务文件，卸载 Argus 时同步清理服务注销后的残留文件。（[#111](https://github.com/Ray-lea/Argus/issues/111)）
- **任务管理器替换**：当替换配置被安全软件等外部程序撤销时，设置页与首次启动引导会明确显示“替换已被撤销”。维护助手被异常终止时，错误提示会附带退出码。
- **安装与加载安全**：安装程序会检查并保护符合条件的安装目录（仅允许管理员与系统写入）；交互式新安装若无法保护所选位置，会说明原因并提供继续安装或更改位置选项。程序仅从系统目录加载所导入的系统 DLL，忽略运行目录中的同名文件。（[#136](https://github.com/Ray-lea/Argus/issues/136)）
- **窗口显示**：修复最大化与还原缺少系统过渡动画、从托盘重新打开时未保持最大化状态，以及首次启动或经任务管理器入口打开时被其他窗口遮挡的问题。（[#126](https://github.com/Ray-lea/Argus/issues/126)、[#142](https://github.com/Ray-lea/Argus/issues/142)）
- **缩放与滚动**：修复在 125%、150% 等系统或界面缩放比例下，部分页面滚动到底部后无法向上滚动以及对话框无法滚动的问题。缩放输入框现可完整显示三位数，列选项与操作提示的文字下缘也不再裁切。（[#164](https://github.com/Ray-lea/Argus/issues/164)）
- **菜单与对话框**：右键菜单与子菜单关闭时立即消失，下拉列表从控件位置展开并向原处收起。对话框改为从窗口中央放大淡入、关闭时缩小淡出，打开期间窗口按钮底色随遮罩一同变暗。修复悬停提示遮挡右键菜单，以及禁用菜单项仍显示警示色或悬停高亮的问题。（[#141](https://github.com/Ray-lea/Argus/issues/141)）
- **界面布局**：修复默认窗口尺寸下性能页概览显示不全的问题；设置页在较宽窗口中适当放宽内容宽度，对话框内容放得下时不再显示多余滚动条。
- **屏幕阅读器**：支持朗读页面标题、说明、性能读数与表格单元格，切换页面或刷新读数后控件仍保持可访问。设置页的开关与数字输入框改以对应设置项的标题命名。（[#115](https://github.com/Ray-lea/Argus/issues/115)）
- **界面文案**：精简冗余的界面说明文字，统一各语言的 CPU、GPU、I/O 术语与硬件单位；俄语界面同步修订错误提示、语法与单位间距。（[@Dimmitrius](https://github.com/Dimmitrius) [#93](https://github.com/Ray-lea/Argus/pull/93) [#95](https://github.com/Ray-lea/Argus/pull/95) [#96](https://github.com/Ray-lea/Argus/pull/96) [#98](https://github.com/Ray-lea/Argus/pull/98) [#100](https://github.com/Ray-lea/Argus/pull/100) [#101](https://github.com/Ray-lea/Argus/pull/101) [#102](https://github.com/Ray-lea/Argus/pull/102) [#103](https://github.com/Ray-lea/Argus/pull/103) [#104](https://github.com/Ray-lea/Argus/pull/104) [#105](https://github.com/Ray-lea/Argus/pull/105) [#106](https://github.com/Ray-lea/Argus/pull/106) [#108](https://github.com/Ray-lea/Argus/pull/108) [#109](https://github.com/Ray-lea/Argus/pull/109)）

### 升级提示

- **特权服务**：使用安装程序或应用内更新升级时，已安装的特权服务与任务管理器替换副本会一并更新。免安装版替换主程序后，须在“设置 → 权限 → 特权服务”中单击“更新服务”并完成管理员授权。
- **管理员程序存放位置**：安装版升级或免安装版更新服务后，现有的特权服务、任务管理器替换与管理员运行副本将自动迁移至 `Program Files\Argus Privileged`。此前在安全软件中按旧路径添加的信任，需按新路径重新添加一次。
- **页面快捷键**：新增“组件”页后，Ctrl+7 用于打开组件页，“设置”调整为 Ctrl+8，“关于”调整为 Ctrl+9。
- **设置与历史**：升级后首次打开系统历史默认显示最近 5 分钟，此后记住新选择的范围。旧版连接页中保存为“UDP”的状态筛选会重置为“全部”，可在“协议”列重新筛选。设置文件现仅保存与默认值不同的项，保持默认值的选项将随后续版本自动更新。

## [0.5.0](https://github.com/Ray-lea/Argus/compare/v0.4.0...v0.5.0) - 2026-11-12

v0.5.0 新增进程暂停与恢复、按用户分组进程、四个进程信息列与按内容计算的列宽，性能页设备列表支持隐藏与排序，界面新增繁体中文、西班牙文、德文、日文、法文和俄文。本版还避免部分 Intel RST 系统在 Argus 启动后冻结，修复 USB 磁盘无法安全弹出等问题，并降低窗口隐藏后的内存与 CPU 占用。

### 新功能

- **暂停与恢复进程**：进程与应用组的右键菜单新增“暂停进程”和“恢复进程”。暂停前显示影响说明并请求确认；系统关键进程、桌面窗口管理器与 Argus 自身不可暂停。已暂停的进程在名称后显示“已暂停”标记。（[@digital-bombyx](https://github.com/digital-bombyx) [#65](https://github.com/Ray-lea/Argus/pull/65)）
- **进程信息列**：新增“文件版本”“架构”“已提升”和“命令行”四个可选列，默认隐藏，可在表头右键菜单或“选择列”中启用。（[@digital-bombyx](https://github.com/digital-bombyx) [#72](https://github.com/Ray-lea/Argus/pull/72)）
- **进程列宽**：自动列宽按内容计算，剩余空间留在表格右侧。拖动列边界可单独调整一列的宽度，双击列边界恢复自动宽度。表头菜单新增“全宽”，开启后名称列占用剩余宽度。
- **按用户分组进程**：“设置 → 语言与外观 → 按用户分组进程”提供自动、始终分组和不分组三种方式；自动方式仅在多个用户登录时分组。分组行的右键菜单提供“管理用户账户”和“注销”。
- **隐藏系统进程**：进程页与连接页新增“隐藏系统进程”开关，默认关闭，两页分别保存开关状态。始终显示与额外隐藏的程序名单可在设置页编辑。（[#32](https://github.com/Ray-lea/Argus/issues/32)）
- **进程树与概况带**：进程树默认折叠，表头右键菜单提供“展开所有”和“折叠所有”。“进程概况带”可设为自动、始终显示或隐藏；自动模式在窗口高度不足时收起概况带。
- **性能页设备列表**：右键单击设备可将其隐藏，也可在“显示的设备”子菜单中逐项选择。拖动设备可调整顺序；磁盘可按磁盘编号、盘符或自定义顺序排列。
- **CPU 多核视图**：各逻辑处理器的小图显示内核时间，可在 CPU 图表的右键菜单中关闭。识别 Intel 低功耗能效核（LP E 核），以独立颜色显示并支持单独筛选。小图优先排成没有空位的行列。
- **硬件信息**：GPU 页显示驱动版本、驱动日期与 DirectX 版本（含功能级别）。磁盘详情支持更多 SATA SSD 的剩余寿命与累计读写量，并新增机械硬盘的通电时间、启停次数、重映射与待映射扇区等统计。
- **界面语言**：新增繁体中文、西班牙文、德文、日文、法文和俄文。界面、托盘、系统提示与安装程序均提供译文，数字与日期采用 Windows 区域格式。（[@abc0922001](https://github.com/abc0922001) [#45](https://github.com/Ray-lea/Argus/pull/45)、[@Rimuwu](https://github.com/Rimuwu) [#51](https://github.com/Ray-lea/Argus/pull/51)、[@s0ftw4r8](https://github.com/s0ftw4r8) [#52](https://github.com/Ray-lea/Argus/pull/52)、[@khativari](https://github.com/khativari) [#55](https://github.com/Ray-lea/Argus/pull/55)、[@hayxe1](https://github.com/hayxe1) [#62](https://github.com/Ray-lea/Argus/pull/62)）
- **更新内容**：关于页与更新对话框按界面语言显示更新内容。“设置 → 更新”改为通过“查看更新内容”按钮打开更新对话框，对话框提供“展开所有”和“折叠所有”。打开、展开与悬停时的过渡遵循“界面动画”设置。
- **图标与动效**：界面图标改用 Lucide 图标库。指针移到按钮或导航项上时，图标播放一次短动效；关闭“界面动画”后不播放。
- **窗口与托盘**：新增独立的“窗口过渡动画”开关。“从托盘打开”可设为打开默认页面。默认窗口尺寸调整为 1000×680，最小尺寸降至 640×480。（[#27](https://github.com/Ray-lea/Argus/issues/27)、[#40](https://github.com/Ray-lea/Argus/issues/40)）
- **任务管理器替换**：“替换系统任务管理器”新增“临时打开系统任务管理器”，可打开 Windows 自带的任务管理器，替换设置保持不变。
- **提示与提醒**：免安装版在首次启动引导和窗口右下角说明与安装版的差异，并提供安装版的下载入口。新增“Star 提醒”，每天至多显示一次，可在“设置 → 更新”中关闭。“本机配置”上方的操作提示可收起。
- **Telegram 频道**：“关于 → 项目与支持”新增“Telegram 频道”。单击“加入频道”打开 [t.me/argustask](https://t.me/argustask)，单击“复制链接”复制频道链接。

### 性能

- **后台内存占用**：新增“隐藏时释放内存”设置。窗口最小化或隐藏到托盘达到设定时长（默认 10 分钟）后，Argus 释放图表图像，并将未使用的内存归还 Windows。全部窗口隐藏或最小化时减少界面相关的 CPU 开销，采样、历史记录与规则照常运行。（[@SpookySandwich](https://github.com/SpookySandwich) [#54](https://github.com/Ray-lea/Argus/pull/54)）

### 修复

- **系统冻结**：不再向 RAID 控制器（如 Intel RST）之后的磁盘查询温度，避免部分驱动版本无响应导致系统在 Argus 启动数秒后冻结。此类磁盘的温度显示为未知。（[#48](https://github.com/Ray-lea/Argus/issues/48)）
- **USB 磁盘安全弹出**：修复磁盘监控持续占用设备，导致 USB 磁盘无法安全弹出的问题。（[#57](https://github.com/Ray-lea/Argus/issues/57)）
- **磁盘列表与性能数据**：修复部分 NVMe 磁盘仅显示设备信息而没有性能数据，以及性能计数不可用时磁盘从列表消失的问题。
- **磁盘详情**：修复 SMART 属性表数值远离属性名、分组留出大片空白，以及窄窗口下原始值被裁切的问题。健康条正常状态统一使用绿色，温度与备用空间按阈值区分告警颜色。
- **进程数据**：系统查询缓慢时，进程名单仍会更新，资源读数保留最近一次有效值。修复已退出的进程持续留在列表，以及暂停刷新期间操作进程后状态不更新的问题。（[#66](https://github.com/Ray-lea/Argus/issues/66)）
- **进程表格**：效率模式与固定标记紧随名称显示，表头与数据列边界保持对齐。进程占用率补齐百分号。
- **连接页**：没有所属进程的连接现在显示为“无所属进程”。
- **CPU 读数**：修复混合架构处理器的速度显示异常、部分六核锐龙处理器的每核电压与温度读数错误，以及 Intel 内部传感器读数间断导致温度曲线中断的问题。（[#58](https://github.com/Ray-lea/Argus/issues/58)）
- **授权与卸载**：修复 Program Files 或运行目录的权限改变后无法撤销授权与卸载、已运行的 PawnIO 驱动无法用于内核传感器，以及卸载后残留 Argus Sensor Setup 文件夹与空的 Argus Runtime 文件夹的问题。（[#46](https://github.com/Ray-lea/Argus/issues/46)）
- **启动权限**：安装完成或应用内更新后，Argus 优先使用桌面账户的权限启动，与从快捷方式启动一致。以管理员身份运行的 Argus 可重启已经以管理员权限运行的资源管理器，并保留其原有权限。
- **窗口显示**：修复恢复窗口尺寸后界面仅显示在左上角、从任务管理器替换入口冷启动后最大化窗口显示不全、Windows 11 21H2 下窗口背景透明，以及切换应用后窗口仍遮挡其他窗口的问题。（[#44](https://github.com/Ray-lea/Argus/issues/44)、[#37](https://github.com/Ray-lea/Argus/issues/37)、[#35](https://github.com/Ray-lea/Argus/issues/35)）
- **托盘**：修复关闭窗口隐藏到托盘后 CPU 占用持续偏高，以及应用内更新后托盘图标移入溢出区的问题。（[#31](https://github.com/Ray-lea/Argus/issues/31)）
- **界面显示**：修复更新对话框加载时偏离居中、文件占用对话框在结果出现后抖动，以及关于页在较矮窗口中无法滚动到全部内容的问题。文本框右键菜单按界面语言显示。（[#39](https://github.com/Ray-lea/Argus/issues/39)）
- **数字与绘制**：修复动态数字刷新时横向跳动、深色主题下浅色文字的边缘显示异常，以及概况带底部出现细小彩色残影的问题。
- **运行稳定性**：修复显示时序异常或网卡地址枚举连续失败时程序退出，以及图形设备恢复与关闭窗口同时发生时界面卡死的问题。
- **大字号、进程规则与启动项**：修复大字号下性能页读数与规格信息重叠、程序名含非 ASCII 字母时从进程菜单重复添加规则，以及读取应用包启动任务时程序崩溃的问题。（[@hayxe1](https://github.com/hayxe1) [#59](https://github.com/Ray-lea/Argus/pull/59)）
- **版本类型**：设置页、关于页与状态栏按当前程序的实际构建显示“开发版”、“测试版”、“稳定版”，更新通道单独控制后续检查的版本来源。

### 升级提示

- **特权服务**：本版将服务通信协议升级至第 11 版。安装版通过安装程序或应用内更新升级时，同步更新已安装的服务与任务管理器替换副本；免安装版替换程序后，需在“设置 → 权限 → 特权服务”中单击“更新服务”并完成管理员确认。
- **设置与历史**：升级保留已有设置与历史记录。“窗口过渡动画”首次启动时沿用原“界面动画”对窗口过渡的设置。

## [0.4.0](https://github.com/Ray-lea/Argus/compare/v0.3.4...v0.4.0) - 2026-11-06

v0.4.0 将应用界面从 Tauri、SolidJS 与 WebView2 全面迁移至 Rust + GPUI Kit 原生技术栈，脱离浏览器内核开销，重做 DirectX 原生渲染与交互，并深度优化高刷新率动画、实时曲线绘制、列表采样刷新及后台常驻的资源占用。本版还新增自定义进程列、磁盘健康与 SMART 详情、更多 Intel 核显读数与窗口布局选项。[Argus 官网](https://argustask.com)现已上线并接入官方更新镜像。

### 新功能

- **自定义进程列**：涵盖基本信息、CPU、内存、磁盘与 I/O、网络、GPU 六大类共 40 列，新增专用与共享 GPU 内存、GPU 引擎、映像名称、虚拟地址空间、工作集峰值、缺页计数及累计 I/O 等参数。虚拟地址空间与工作集峰值按单进程展示。表头右键菜单提供分类子菜单并支持连续勾选，“选择列”对话框支持分类筛选、搜索与双栏排序；拖动表头或已选列时实时换位并平滑让位；自动列宽按数值格式预留宽度以防跳动，也支持手动调整列宽。平铺列表与进程树视图的“名称”列与按应用视图一致，优先显示应用名称或文件描述，可执行文件名作为次级文字或通过“映像名称”列查看。
- **磁盘健康与详情**：磁盘性能页新增“概览／详情”切换，按需单次读取 NVMe、ATA／SATA、USB-SAT 和 SCSI／SAS 设备信息，展示健康状况、剩余寿命、温度与阈值、通电时间与次数、读写总量、介质与读写错误统计、PCIe 链路及 SMART 属性，支持手动重新读取；序列号优先采用协议身份中的厂商序列号并默认隐藏。
- **系统概况与性能图表**：重做进程页顶部概况带，曲线贴边铺满卡片并在左侧数字下方渐隐，顶部标出量程上限，悬停时整张卡片高亮；卡片新增 CPU 温度、CPU 功耗与 GPU 功耗。性能页的 CPU 概览将封装功耗与核心功耗合并为单一项“功耗”（优先显示封装功耗，悬停说明来源，详情页仍保留双曲线）；磁盘与网络图表按固定档位调整量程；侧栏设备预览等紧凑小图表的次要序列改用半透明实线，提升小尺寸下的辨识度。
- **Intel 核显读数**：扩展驱动提供的温度、频率、电压与功耗信息，并通过内核传感器（IntelMCHBAR 模块）与 RAPL PP1 补充第 10 代酷睿（Comet Lake S/H）核显的温度、频率、共享内存频率、核心 VID、GT／媒体活动率与功耗。区分图形切片停钟状态，支持显示低于 1 W 的亚瓦级功耗，并将核显功耗归入对应的 GPU 页；有效的 RAPL 功耗读数优先于 Windows 功耗计数器的零值，硬件与驱动未提供的项目保持未知。
- **窗口与界面布局**：可在“设置 → 启动与后台”中选择启动时默认打开的页面；展开后的侧边导航栏支持拖动右边缘调整宽度（双击恢复默认）；详细信息面板新增“选中进程时显示”模式，选中进程即滑出、取消选中后自动收起；历史页切换时间范围后始终显示截至当前的最新时段；窗口最小尺寸调整为 1240×800 以保持完整布局，主屏幕可用区域不足时自动收缩适配。
- **关于页、更新内容与官方镜像**：“关于”独立为导航页面（快捷键 Ctrl+8），新增 Argus 官网与 GitHub 仓库双链接卡片；状态栏左端显示版本徽标，单击可查看本版本更新内容，右键可复制版本号；更新内容按类别分组展示，新功能以双列卡片列出；自动更新在连接 GitHub 失败时优先尝试 Argus 官方镜像，再回退至加速代理，安装包与更新说明同样校验签名。

### 性能

- **界面响应与高刷动画**：减少采样更新、文字测量与重复绘制的主线程开销，复用图表静态背景与合成图层，多线程并行绘制大尺寸曲线纹理，关闭硬件加速 GPU 计划（HAGS）时的图表 GPU 占用大幅下降；页面切换、详细信息面板、列表滚动与列重排动画按显示器刷新率流畅播放，窗口调整大小时多核网格与 GPU 引擎图同帧即时伸缩。
- **页面切换与后台常驻**：启动后在后台预读服务、启动项与连接列表，首次进入页面直接显示；界面偏好改为后台异步合并写盘，消除切换页面时的停顿；停留在无实时图表的页面时跳过重复构建以降低 CPU 占用；窗口最小化或隐藏到托盘后停止绘制，并按需回收曲线图层缓存、过期图标与纹理图集，减少后台内存与显存开销。
- **繁忙与低内存环境**：托盘更新由独立线程合并处理，优化高负载或外壳阻塞下的操作与采样响应；内存紧张时自动缩小图表缓冲、降低纹理精度以保留实时曲线，余量恢复后还原完整精度；增强激活窗口时应对大面积置顶遮挡的能力。

### 修复

- **进程网络流量**：修复部分机器读数持续为零，以及 0.5 秒刷新间隔下读数交替归零或更新延迟的问题。
- **特权服务**：修复客户端在管道接入前异常断开导致服务退出，以及高频读取时超时或误报无数据的问题。
- **应用名称与图标**：修复应用包（MSIX）程序显示可执行文件描述而非系统任务管理器应用名称，以及设备路径映射缺失或进程拒绝打开时图标与文件说明缺失的问题。
- **进程显存**：改用驻留计数并按进程与物理适配器去重，修正部分系统或驱动下显存读数偏高、重复累计的问题，并区分缺失读数与零用量。
- **Intel 核显功耗显示**：修复 CPU 概览中闲置核显功耗反复出现与消失的问题。
- **CPU 虚拟化状态**：修复已开启硬件虚拟化的 Hyper-V 宿主仍显示“未启用”的问题。
- **管理员启动授权**：修复用户名与计算机名相同时 SID 解析失败导致的授权失败，并改进同版本重建副本的识别。
- **长时间运行的内存占用**：对程序图标按内容去重并定期清理已退出程序的元数据缓存，限制解析器繁忙时的请求积压，修复频繁启动新路径程序后内存持续累积的问题。
- **外部链接**：单击打开官网、仓库与发布页等外部网页时直接交由系统外壳处理，消除经由新建资源管理器进程中转的打开延迟。

### 升级提示

- **系统要求**：Windows 10 22H2（内部版本 19045）及以上，含 Windows 11，仅支持 x64；需要支持 DirectX 11 的图形设备与驱动。应用界面不再依赖 WebView2 运行时。
- **设置与历史**：应用设置与历史文件保留。从 v0.3.3／v0.3.4 升级可继承独立保存的界面偏好；从 v0.3.2 及更早版本直接升级时，仅保存在旧 WebView2 缓存中的界面偏好（如布局、行备注与置顶标记）恢复默认值，需要重新设置。新版会在后台自动清理 Argus 遗留的 WebView2 数据。
- **特权服务**：本版将服务通信协议升级至第 10 版。安装版通过安装程序或应用内更新覆盖升级时，会同步更新已安装的服务与任务管理器替换副本；免安装版替换程序后，需在“设置 → 权限 → 特权服务”中单击“更新服务”并完成管理员确认。

## [0.3.4](https://github.com/Ray-lea/Argus/compare/v0.3.3...v0.3.4) - 2026-10-26

### 修复

- **资源管理器重启**：修复旧进程在退出清理或错误报告阶段卡住后，桌面与任务栏无法恢复的问题。正常退出超时后仅结束已确认的旧实例，确认其退出后再恢复桌面；Windows 已自动恢复桌面时使用现有实例，避免重复启动。([#20](https://github.com/Ray-lea/Argus/issues/20))

### 升级提示

- 从 v0.3.x 升级保留已有设置和历史记录。

## [0.3.3](https://github.com/Ray-lea/Argus/compare/v0.3.2...v0.3.3) - 2026-10-26

本版新增界面缩放与字体大小设置，完善窗口和列表偏好的保存，并调整 GPU 占用统计。

### 新功能

- **界面缩放**：在“设置 → 语言与外观”中自定义 80%–150% 的缩放比例，默认 100%，可输入 113% 等整数比例。
- **字体大小**：基础字号可在 11–20 px 范围内调整，默认 13 px；可与界面缩放组合使用，立即生效并自动保存，两项均可单独恢复默认值。

### 修复

- **GPU 统计**：尝试修复部分计算负载下整体占用偏低、采样恢复时出现异常尖峰，以及多显卡或多引擎汇总偏高的问题；补充进程引擎计数及可用的 NVIDIA 核心利用率，并显示统计来源。([#19](https://github.com/Ray-lea/Argus/issues/19))
- **窗口恢复**：退出后重新启动可恢复窗口大小、位置和最大化状态；最小化退出不会让下次启动停留在最小化状态，屏幕外窗口会移回可用显示区域。
- **列表偏好**：进程、服务、启动项和连接列表分别保存排序列与升降序，服务和连接页也会恢复已选筛选条件。
- **偏好保存**：界面偏好独立保存并兼容旧版缓存迁移，清理界面缓存后仍可恢复已保存的偏好。
- **布局与窗口按钮**：大字号或较高缩放下，工具栏和导航可适配窄窗口，并校正最大化按钮的响应区域。

### 升级提示

- 从 v0.3.x 升级保留现有设置和历史记录；旧版界面偏好在首次启动时自动迁移，无需手动重新设置。

## [0.3.2](https://github.com/Ray-lea/Argus/compare/v0.3.1...v0.3.2) - 2026-10-23

本版本替代已撤回的 v0.3.1，修复安装版通过管理员模式或任务管理器入口启动后，被误判为免安装版、无法应用内更新的问题。

### 升级提示

- 安装版若显示“免安装版不支持自动更新”，请从本版发布页下载并直接运行安装程序，无需先卸载 Argus。升级后，从管理员模式和任务管理器入口启动仍支持应用内更新。

### 修复

- **安装版更新**：正确识别管理员运行副本和任务管理器替换副本，恢复自动检查、下载和安装更新的能力。
- **免安装版识别**：程序旁存在卸载程序时也不会被误判为安装版，仍通过发布页手动下载更新。

### 包含的更新

- 包含 v0.3.1 的一次授权后管理员启动，以及资源管理器重启、CPU 占用统计、恢复窗口曲线、进程列表光标和更新安装相关修复。

## [0.3.1](https://github.com/Ray-lea/Argus/compare/v0.3.0...v0.3.1) - 2026-10-23

**此版本已撤回，其功能与修复已包含在 v0.3.2 中。**

新增一次授权后的管理员启动，统一登录启动、快捷方式和任务管理器入口的权限，并修复资源管理器重启、CPU 占用和更新安装问题。

### 升级提示

- **管理员运行**：默认关闭，可在“设置 → 权限”或首次使用引导中开启。仅具有管理员身份的账户支持；开启后 Argus 将重启，保留设置和历史。特权服务、内核传感器和任务管理器替换仍分别授权。
- **安装版**：通过安装程序或应用内更新升级，会同步更新已安装的特权服务和任务管理器替换副本。
- **免安装版**：先退出旧版，再替换程序文件。已安装特权服务时，在新版的“设置 → 权限”中单击“更新服务”。之后再次手动更新前，如已开启管理员运行，可先关闭并退出，替换后从新版程序文件启动并重新开启。

### 新功能

- **管理员启动**：授权一次后，登录启动、快捷方式、固定图标，以及已启用任务管理器替换的 Ctrl+Shift+Esc 和任务栏右键入口均可打开管理员权限的 Argus。设置与引导显示授权状态及当前权限，支持关闭和修复授权。([#13](https://github.com/Ray-lea/Argus/issues/13))

### 修复

- **资源管理器**：修复普通或管理员权限下重启失败、重启后桌面异常，以及再次重启时权限不足的问题；文件占用列表对当前桌面的资源管理器提供“重新启动”，避免直接结束导致桌面与任务栏消失。([#14](https://github.com/Ray-lea/Argus/issues/14)、[#15](https://github.com/Ray-lea/Argus/issues/15))
- **CPU 统计**：修复部分系统的空闲计数停止更新时，CPU 占用持续显示 100% 的问题。([#12](https://github.com/Ray-lea/Argus/issues/12))
- **曲线显示**：修复从最小化或托盘恢复窗口时，积压数据挤在一起形成密集尖峰的问题。
- **进程列表**：修复单击列表后出现闪烁文本光标的问题，保留直接键入搜索和中文输入法支持。([#16](https://github.com/Ray-lea/Argus/issues/16))
- **更新安装**：程序文件被占用时显示相关进程并支持重试，补充失败步骤与错误码，修复使用其他管理员账户授权后无法读取更新诊断日志的问题。

### 已知问题

- **代码签名**：发布程序尚无 Windows 代码签名，首次运行时 Windows SmartScreen 可能提示“未知发布者”；应用内更新仍使用更新签名校验。

## [0.3.0](https://github.com/Ray-lea/Argus/compare/v0.2.0...v0.3.0) - 2026-10-22

新增运行新任务、资源管理器重启和本机配置复制，完善进程分组与性能视图，并改善 Windows 10 兼容性。

### 破坏性变更

- **历史记录**：升级后历史页从新记录开始，当天旧文件会被替换。需保留旧记录时，请先[备份历史文件夹](https://github.com/Ray-lea/Argus/blob/main/docs/guide/README.md#历史)。

### 升级提示

- **安装版**：通过安装程序或应用内更新升级，会一并更新特权服务和任务管理器替换副本。
- **免安装版**：先退出旧版，再替换程序文件。已安装特权服务时，在“设置 → 权限”中单击“更新服务”并授权。

### 新功能

- **运行新任务**：工具栏新增入口，可打开程序、文件夹、文档或网址，支持以管理员权限运行。
- **重启资源管理器**：在进程页右键 Windows 资源管理器，即可选择“重新启动”。
- **快捷键**：按住 Ctrl 暂停刷新，松开后继续；进程页可用 Alt+E 结束所选进程。设置页可查看快捷键说明。
- **进程分组**：按应用视图分为应用、后台进程和 Windows 进程，组标题可折叠并显示合计占用。
- **快速搜索**：在进程页直接键入即可搜索，支持中文输入法；筛选状态以强调色标示。
- **本机配置**：详细信息面板默认常驻，可调整宽度。未选中进程时显示硬件配置，支持隐藏和复制为文字。
- **CPU 页面**：分为概览和详情，核心图表随窗口大小调整排列，重排带有平滑过渡。
- **GPU 页面**：自动显示有活动的引擎，也可自选引擎、切换图表布局和调整高度。
- **内存组成**：新增已修改内存，悬停各项图例图标可查看说明。
- **电池历史**：历史页新增电池电量曲线和充放电功率，可与资源占用对照查看。
- **置顶与备注**：服务、启动和连接页支持右键置顶条目并添加备注。
- **窗口动画**：最小化、恢复和托盘显隐采用原地淡入淡出。
- **更新内容**：设置页和弹窗采用统一排版，支持英文说明，弹窗高度随窗口调整。
- **诊断日志**：补充故障步骤、错误码、相关路径及 CPU、显卡型号，便于反馈问题。
- **关于页**：新增项目主页入口。

### 修复

- **CPU 统计**：修复整体、各逻辑处理器和进程 CPU 占用在短时负载下偏低的问题。
- **Windows 10**：修复窗口背景透出桌面、系统设置窗口空白，以及进程磁盘读写数据缺失的问题。
- **任务管理器替换**：修复部分环境下启用失败、误报程序正在启动或退出的问题，补充安全软件拦截提示。
- **内核传感器**：修复旧版 PawnIO 识别和升级失败，以及驱动异常时显示已启用的问题。
- **启动项**：补齐应用包启动项的显示、启用和禁用功能，修正名称与状态。
- **程序启动**：修复使用其他管理员账户授权，或资源管理器已退出时，Argus 窗口打开失败的问题。
- **进程识别**：修复 WebView2 所属应用识别、同名程序误合并和暂停排序时分组错误的问题。
- **中文输入**：修复切回进程页后输入的第一个字丢失的问题。
- **曲线显示**：修复左侧逐步截断、悬停圆点卡顿和暂停后曲线跳动的问题，改进曲线上限变化时的过渡。
- **页面布局**：修复滚动条出现时页面和弹窗的布局跳动。
- **历史保存**：修复读取当天记录失败时已记录数据丢失的问题。
- **安全加固**：更新基础组件，并加强内嵌页面对外部内容的加载限制。

### 性能

- 改进进程列表滚动，减少后台重复刷新和相关资源开销。

### 已知问题

- **代码签名**：正式证书正在申请中，首次运行时 Windows SmartScreen 可能提示“未知发布者”。

感谢 @kostyanp95 贡献电池历史记录功能。

## [0.2.0](https://github.com/Ray-lea/Argus/compare/v0.1.0...v0.2.0) - 2026-10-18

本版本新增每个进程的磁盘读写速率，可分别设置最小化和隐藏到托盘时的刷新间隔，改进了应用内更新与快捷键设置，并修复了部分电脑上运行一段时间后崩溃等问题。已安装特权服务时，请先阅读“破坏性变更”。

### 破坏性变更

- **特权服务需要更新**：本版本更改了 Argus 与特权服务之间的通信方式，0.1.0 的特权服务无法与新版配合使用。未安装特权服务时不受影响。
- **通过安装程序升级时**：应用内更新和直接运行安装程序都属于这种方式。安装程序会先关闭由任务管理器替换启动、仍在运行的旧版 Argus，并在同一次管理员授权中一并更新特权服务，无需另行操作。开启了“替换系统任务管理器”时，替换保持开启，更新成功后按 Ctrl+Shift+Esc 打开的即是新版。
- **免安装版升级须知**：已安装特权服务时，替换主程序后还需手动更新服务。在新版 Argus 的提示框或“设置 → 权限”中单击“更新服务”并授权即可。安装程序更新服务失败时，也按此方式处理。服务更新前，依赖服务的网络、磁盘读写和 CPU 传感器数据暂不可用，需提权的管理操作可能失败。已开启“替换系统任务管理器”时，Ctrl+Shift+Esc 仍可能打开旧版；更新服务会一并更新替换程序，并保持替换开启。

### 新功能

- **每个进程的磁盘读写**：进程页新增“磁盘读取”和“磁盘写入”两列，显示每个进程每秒读写磁盘的数据量，可以排序；按应用分组时显示组内合计，详细信息面板中也能看到。I/O 列还包含网络和设备的读写，与这两列分开统计。Windows 11 24H2 及以上无需额外权限；更早的系统需要启用特权服务或以管理员身份运行，特权服务的授权说明中已加入这一项。暂时没有读数时显示“—”，指针悬停可看到原因。窗口较窄时这两列始终保留，表格可左右滚动，名称列固定在左侧；为此，线程、句柄、PID 和 I/O 列会比以前更早隐藏。
- **应用内更新**：从本版本开始，新版本下载完成并通过签名校验后，标题栏右侧出现更新按钮，托盘图标上显示圆点，右下角也会提示一次，每个版本只提示一次。免安装版不自动下载，发现新版本时即提示。更新对话框按类别列出从当前版本到新版本之间各版本的更新内容，并注明每个版本的更改条数；更新内容与安装包一样经过签名校验。右键单击更新按钮可选择“此版本不再提醒”。已下载的更新在重启 Argus 后无需重新下载。
- **更新后显示更新内容**：更新完成后第一次打开窗口时，显示新版本的更新内容。如不需要，可在“设置 → 更新”中关闭“更新后显示更新内容”，之后只在右下角提示已更新。同一页的“查看本版本更新”可随时打开。
- **后台刷新间隔**：最小化时和隐藏到托盘时的刷新间隔可分别设置，可选 0.5 到 30 秒，默认 5 秒，在“设置 → 数据与历史”和首次启动引导中修改。设为短于 5 秒时，会先说明 CPU 占用和耗电将会增加；长于 5 秒时，历史记录也随之变稀。窗口回到前台时立即刷新；后台间隔比前台的刷新频率长时，右下角会提示一次，可直接转到设置调整，也可选择不再提醒。
- **快捷键设置**：可以只停用快捷键而保留组合，重新开启即恢复。录制时实时显示正按住的键，无法使用的组合会说明原因，也可单击“恢复默认”。Ctrl+字母、Alt+字母等容易与其他程序冲突的组合，确认后才会保存。组合被其他程序占用时可直接重试；占用它的程序退出后，再次显示窗口时也会自动重试。
- **CPU 正常运行时间**：精确到秒，例如“5天 14:03:07”，随每次刷新更新。

### 修复

- **崩溃**：部分没有可用 Intel 显卡的电脑上，Argus 运行一段时间后可能崩溃，现已修复。
- **设置丢失**：保存设置后不久遇到断电或强制重启，设置可能丢失，表现为首次启动引导再次出现、语言变回跟随系统，现已修复。
- **开机自启**：开机自启时不再抢走前台窗口。此前在单击其他位置之前，键盘输入都会进入看不见的 Argus 窗口。隐藏在托盘期间，界面不再在后台持续绘制，界面的 CPU 和 GPU 占用大幅降低，内存占用减少一半以上。
- **开机自启项**：在按 Ctrl+Shift+Esc 打开的 Argus 中开启“登录 Windows 时启动”，启动项会指向已安装的 Argus。已经指向任务管理器替换副本的启动项，在从开始菜单等处打开一次新版 Argus 后会自动改正。
- **后台刷新**：最小化或隐藏到托盘时，实际刷新间隔与设定一致。此前应每 5 秒刷新一次，实际常为 6 秒，有时达到 10 秒。以标准权限运行并使用特权服务时，从托盘或最小化恢复窗口后，进程页的网络列不再偶尔短暂消失。
- **窗口**：最大化时，右上角不再出现两组重叠的按钮；指针贴着屏幕顶边也能拖动窗口。
- **安装与卸载程序**：完成页的“关闭”、卸载确认页的“取消”以及复选框所在的一行居中显示，此前略偏左。
- **安装升级**：直接运行安装程序升级时，一并关闭由 Ctrl+Shift+Esc 或旧开机自启项打开、仍在运行的旧版 Argus，避免升级后的启动继续转交给旧版本，无需提前从托盘退出。
- **卸载**：卸载时一并关闭由 Ctrl+Shift+Esc 打开、仍在运行的 Argus。此前它会留在后台，勾选“同时删除设置、历史记录与日志”后重新安装，首次启动不显示引导，旧设置还会被写回。设置等数据未能全部删除时，卸载程序会列出剩下的文件夹。
- **首次启动引导**：按住 Ctrl+Shift+Esc 打开 Argus 时，按住的 Esc 不再直接关闭引导并记为已完成。
- **快捷键录制**：录制时按下当前的组合或按住按键稍久，不再意外隐藏窗口。使用非美式键盘布局时，录到的键与实际触发的键一致。按 Shift+Backspace 或 Win+Backspace 不再误清除快捷键。
- **快捷键的组合**：新设置的组合必须包含 Ctrl、Alt 或 Win，F13–F24 等少数按键除外；不再接受 Shift+字母这类会影响打字的组合，也不接受 Ctrl+C、Alt+F4 等常用的编辑和系统操作。已保存的组合不受影响。
- **快捷键**：部分小键盘按键不再被注册成别的键。更改快捷键时如果保存设置失败，不再多出一个无法取消的快捷键。注册失败的原因按界面语言显示。首次启动引导中，快捷键被占用或无法使用时，只显示原因并说明可在设置中更改。
- **替换系统任务管理器**：更新特权服务时替换保持开启，替换所用的 Argus 随之更新到新版本，不再先恢复 Windows 任务管理器、更新后再手动开启。开启失败时，会指出哪一步被拒绝以及可能的原因，例如安全软件拦截了注册表修改。状态显示“已有其他配置”时，会列出具体是哪些配置。关闭替换后，即使 Process Explorer 等其他工具接管了任务管理器，也不再妨碍更新或卸载特权服务。开启失败不再在服务目录中留下多余的 Argus 副本；以前留下的副本，会在升级、开启或关闭替换、更新或卸载特权服务时清理，正在运行的除外。
- **进程**：未选中任何项时单击“显示详细信息”，会提示先在列表中选择一项，此前单击没有反应。右键菜单或确认框打开时，状态栏不再显示“指针位于列表上，暂停重新排序”，列表也不会在确认框弹出的同时重新排序。指针停在列表上时用快捷键切换页面，这条提示不再留在其他页面的状态栏上。
- **曲线图**：指针停在曲线图右侧边缘附近时，读数圆点不再卡顿。
- **切换更新通道**：检查或下载更新的过程中切换稳定版或测试版，会按新的通道重新检查，不再给出原通道的版本。
- **诊断日志**：失败记录改为写明系统错误码，不再笼统地记为 operation failed，此前在非英文系统上几乎都是这样。启动时会记下特权服务无法连接的原因，例如版本不兼容或响应超时。

### 性能

- **进程页**：降低了系统概况中各逻辑处理器使用率小条的绘制开销。曲线流动时，界面每帧提交给显卡的数据减少约三分之一；I/O 列中 WebView2 的读写量主要来自这部分数据，因此也随之下降。

### 已知限制

- **磁盘读写**：Windows 11 24H2 及以上的读取方式只在内部版本 26300 上验证过；更早的系统改由特权服务或管理员权限读取，尚未在这些系统上验证。如果两列始终显示“—”，可附上诊断日志反馈，读取失败的原因会记在日志中。
- **代码签名**：程序尚未进行代码签名，首次运行时 Windows SmartScreen 可能提示“未知发布者”。
- **其他**：其余限制见 GitHub 上的[已知问题](https://github.com/Ray-lea/Argus/blob/main/docs/known-issues.md)文档。

## 0.1.0 - 2026-10-16

Argus 的首个公开版本。

### 功能

- **进程**：按应用、进程树或列表查看，按名称排序时分为“应用”和“后台进程”两段；显示每个进程的 CPU、内存、I/O 与 GPU 占用，启用特权服务或以管理员身份运行时另含网络流量；支持搜索、结束进程或整个进程树，详细信息面板显示命令行、用户、完整性级别等，按应用分组时显示整个应用的合计。
- **优先级与效率模式**：通过右键菜单设置，也可建立规则，在程序每次启动时自动应用。
- **性能**：CPU（每核心、性能核与能效核、频率、温度、功耗、空闲状态）、内存、磁盘、网络、GPU（NVIDIA、AMD 与 Intel 显卡另有功耗瓦数）与电池；曲线随屏幕刷新率连续流动，随窗口大小伸缩，不常用的信息收在可展开的卡片中。
- **内核传感器（可选）**：在设置或首次启动引导中启用后，经特权服务与官方 PawnIO 驱动读取 CPU 内部传感器，包括每核温度与电压、功耗与限制状态、AMD SMU 数据，以及支持的主板的风扇转速、电压与温度。
- **服务与启动项**：启动、停止服务及修改启动类型；启用或禁用启动项，与系统任务管理器使用同一开关。
- **连接与端口**：TCP 与 UDP 端点及其所属进程，支持按端口精确搜索和断开 IPv4 TCP 连接。
- **文件占用**：将文件或文件夹拖放到窗口，结合 Restart Manager 与句柄枚举查找占用进程，包括进程的当前目录。
- **历史回溯**：记录最近 7 天的资源占用，单击任意时刻即可查看当时占用最高的进程。
- **常驻托盘**：通过全局快捷键 Ctrl+Alt+Esc 显示或隐藏窗口，隐藏时资源占用极低。
- **可选特权服务**：经一次管理员授权后，以标准权限运行的界面同样可以管理系统进程、自动应用规则、统计每进程网络流量、控制服务及断开连接。
- **系统任务管理器替换**：可让 Ctrl+Shift+Esc 等入口打开 Argus，并附带不依赖界面与服务的独立恢复程序。
- **应用内更新**：提供稳定版与测试版两个通道，可选 GitHub 加速代理；仅安装通过签名校验的版本。
- **外观**：工具栏兼作标题栏，导航栏位于工具栏下方或窗口左侧；Mica 背景与系统强调色，浅色、深色主题默认跟随 Windows，也可在设置中指定。
- **安装与卸载**：单页安装界面，跟随 Windows 的浅色或深色模式；已安装旧版本时原地升级，卸载时可选同时删除设置、历史记录与日志。
- **多语言与首次启动引导**：界面、托盘与安装程序支持简体中文和英文，默认跟随 Windows 显示语言；首次启动时引导完成语言、显示与刷新、托盘常驻、更新等常用设置，并可直接安装可选的特权服务、启用内核传感器或替换系统任务管理器。

### 已知限制

- 程序尚未进行代码签名，首次运行时 Windows SmartScreen 可能提示“未知发布者”。
- CPU 内部传感器需要启用内核传感器（特权服务与 PawnIO 驱动）；支持的处理器与主板见[硬件数据](https://github.com/Ray-lea/Argus/blob/main/docs/guide/hardware-data.md#消费级硬件兼容范围)。
- 其他限制见[已知问题](https://github.com/Ray-lea/Argus/blob/main/docs/known-issues.md)。
