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
| `crates/argus-gpui` | 连接 GPUI Kit 组件与 Windows 平台层，统一应用初始化和窗口根视图 |
| `crates/argus-update-signature` | 更新的 ML-DSA-65 后量子签名：客户端校验，签名工具生成 |
| `crates/argus-plugin` | 语言插件的文件格式、解析与校验，不访问文件、网络与系统接口 |
| `crates/argus-fuzz` | 仅供测试使用的模糊测试工具，见[模糊测试](../development/README.md#模糊测试) |
| `src-gpui` | GPUI 视图、窗口生命周期、托盘、快捷键、平台适配和更新 |
| `resources` | 应用元数据、图标、主题、动画参数与硬件指标定义 |
| `tools` | 独立窗口捕获探针、发布签名工具与语言插件的命令行工具 |

`crates/argus-view-logic` 包含进程行与分组、进程列、显示筛选、界面偏好、区域格式、历史曲线分桶、磁盘健康排表、监控投影与任务栏监控排版。`argus-plugin`、`argus-core` 领域层、`argus-view-logic` 与 `argus-app` 构成跨平台整洁依赖闭包，通过 `aarch64-apple-darwin` 目标编译检查。

## 数据流

采样线程按前台、最小化或托盘状态选择间隔，产出不可变的 `Arc<Snapshot>` 直接交给界面层。视图模型以零拷贝索引组织进程分组与树结构，不逐拍序列化 JSON 或逐行克隆进程，同时保留当前排序和行选择；连接列表与自动列宽的完整行在后台线程准备。曲线使用采样时间戳，动画按显示节拍绘制。

## 系统操作与权限

文件占用查询和进程操作由宿主分配给工作线程。修改进程前核对 PID 和创建时间。需要内核权限的传感器读数经特权服务和固定的 PawnIO 模块获取，缺失值标为未知。
