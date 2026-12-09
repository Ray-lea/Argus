# 架构

本页概述 Argus 的分层、各目录的职责与数据流。

Argus 是 Windows（x64 与 ARM64）原生应用。`argus-core` 读取系统数据，`argus-app` 调度采样和管理设置，`src-gpui` 在桌面进程内以 GPUI Kit 绘制界面。GPUI 的平台边界见开发指南的 [GPUI 开发](../development/gpui.md)。

## 目录与职责

各目录的职责如下：

| 目录 | 职责 |
| --- | --- |
| `crates/argus-core` | 领域模型、Windows 原生采集、历史记录与系统操作 |
| `crates/argus-service` | 可选特权服务、固定传感器模块与任务管理器辅助程序 |
| `crates/argus-app` | 用例编排、端口边界、采样调度、设置、界面偏好、任务启动和安装辅助 |
| `crates/argus-view-logic` | 不依赖 GPUI、操作系统接口与 `argus-app` 的纯界面逻辑 |
| `crates/argus-update-signature` | 更新的 ML-DSA-65 后量子签名：客户端校验，签名工具生成 |
| `src-gpui` | GPUI 视图、窗口生命周期、托盘、快捷键、平台适配和更新 |
| `resources` | 应用元数据、图标、主题、动画参数与硬件指标定义 |
| `tools` | 独立窗口捕获探针和发布签名工具 |

`crates/argus-view-logic` 包含进程行与分组、进程列、显示筛选、界面偏好、区域格式、历史曲线分桶、磁盘健康排表、监控投影与任务栏监控排版。`argus-core` 领域层、`argus-view-logic` 与 `argus-app` 构成跨平台整洁依赖闭包，通过 `aarch64-apple-darwin` 目标编译检查。

## 数据流

采样线程按前台、最小化或托盘状态选择间隔，产出不可变的 `Arc<Snapshot>` 直接交给界面层。视图模型以零拷贝索引组织进程分组与树结构，不逐拍序列化 JSON 或逐行克隆进程，同时保留当前排序和行选择；连接列表与自动列宽的完整行在后台线程准备。曲线使用采样时间戳，动画按显示节拍绘制。

## 系统操作与权限

文件占用查询和进程操作由宿主分配给工作线程。修改进程前核对 PID 和创建时间。需要内核权限的传感器读数经特权服务和固定的 PawnIO 模块获取，缺失值标为未知。

## macOS 移植

`macos-mvp` 分支把同一套界面、采样调度与历史记录带到 macOS，作为自用版本维护，不提供签名与公证的发布包。`argus-core` 的 `mac.rs` 经 libproc、Mach、sysctl 与 IOKit 采集，`argus-app` 的采样调度、历史记录与设置不变。宿主使用 GPUI 的 macOS 后端，平台能力与前端仍然分离；`src-gpui/src` 下以 `_macos.rs` 结尾的同名模块对不可用的能力返回“不支持”，不模拟成功。

| 不可用的能力 | 原因 |
| --- | --- |
| 句柄查询、服务与启动项、连接列表、断开连接 | macOS 没有对等的系统接口 |
| 每进程网络、内核传感器、CPU 温度与电压 | 只由 Windows 特权服务提供 |
| 桌面与任务栏监控、全局快捷键、替换系统任务管理器、安装更新 | 尚未接入 macOS |

进程操作按同一用户的权限执行：结束、挂起、恢复与优先级经 `kill` 和 `setpriority`，修改前核对 PID 与启动时间；没有权限时返回“拒绝访问”。结束访达（Finder）由 launchd 重新启动，与资源管理器的“重新启动”走同一条流程。菜单栏图标显示 CPU 占用，单击显示或隐藏主窗口；关闭窗口按设置隐藏到菜单栏或退出。再次启动经 Unix 域套接字转交给已运行的实例。登录时启动写入用户的 LaunchAgent。窗口位置与大小保存在 `preferences.json`，按 AppKit 的屏幕坐标恢复。

采集口径与 Windows 不同。内存占用按活动监视器的口径：内部页减去可清除页，加上 wired 页与压缩页。登录会话的编号由用户编号推出；网络适配器只列 `en*` 与 `utun*`；磁盘只列物理卷，不列磁盘映像。GPU 利用率取自 IOAccelerator 的 `PerformanceStatistics`。

界面沿用同一套布局，控件改用 macOS 的样式：系统字体、系统蓝、6 px 圆角，开关与分段控件按 macOS 的尺寸绘制。主题底色取自 `resources/theme.json`，控件与强调色在 `theme.rs` 中按平台替换，Windows 构建保持 Fluent 外观。标题栏左侧是系统交通灯，右侧只保留置顶按钮。主题选择跟随系统时取主窗口的 AppKit 外观，系统切换浅色与深色后界面随之切换。
