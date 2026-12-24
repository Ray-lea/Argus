# 技术栈

本页列出 Argus 各层采用的语言、框架、平台接口与工具。各目录的职责见[架构](README.md)。

| 层 | 技术 | 说明 |
| --- | --- | --- |
| 桌面界面 | Rust、GPUI Kit、`argus-view-logic`、D3D11、DirectComposition、DirectWrite、WARP | 纯逻辑位于 `argus-view-logic`；D3D11/DirectComposition 合成，关闭硬件加速由 WARP 绘制 |
| 进程表与实时图表 | `DataTable`、`TimePlot`、tiny-skia | `DataTable` 提供表头与列框架，可见行由 Argus 自行虚拟化绘制；`TimePlot` 用 tiny-skia 栅格化曲线并在滚动时平移缓存纹理 |
| 采集与系统操作 | `argus-core`、`argus-app`、`argus-service`，NT 与 Win32 接口 | `argus-core` 经 NT/Win32 采集（见[采集层](core.md)），`argus-app` 编排用例与调度，可选的[特权服务](privileged-service.md)执行已授权操作 |
| 本地存储 | `settings.json`、`preferences.json`、按日历史文件 | 分别保存非默认设置、界面偏好与窗口位置，以及本地数据目录中的按日历史与观察文件 |
| 应用内更新 | reqwest、系统 TLS、Minisign、ML-DSA-65 | 系统 TLS 下载清单与程序包，内置公钥校验 Minisign 版本签名及 ML-DSA-65 后量子签名（见[后量子签名](../development/release.md#后量子签名)） |
| 构建与发布 | Rust stable（MSVC）、NSIS、Node.js、pnpm | 构建 Windows x64/ARM64 程序与安装包（跨平台层检查 macOS），Node/pnpm 运行开发与发布脚本 |

Rust 依赖版本见 [Cargo.lock](../../Cargo.lock)，脚本依赖见 [pnpm-lock.yaml](../../pnpm-lock.yaml)，构建命令见[开发指南](../development/README.md)。
