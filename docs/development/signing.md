# Windows 代码签名

本页说明 Argus 的 Windows Authenticode 签名配置、构建与验证顺序，以及安装后各运行副本的来源。

## 签名配置

GitHub Actions 从[签名脚本](../../scripts/lib/evsign.mjs)指定的版本地址下载 `evsign` 客户端，校验客户端的 Authenticode 签名。仅客户端自身的签名允许省略时间戳，Argus 的所有签名文件仍须带有时间戳。脚本在下载后和每次调用前核对客户端文件的 SHA-256。升级客户端时，核实新文件后同时更新版本地址与摘要。

工作流读取以下仓库 Secrets 与 Variables：

| 名称 | 类型 | 默认值 | 作用 |
| --- | --- | --- | --- |
| `EVSIGN_KEY` | Secret | 无（必需） | 账户密钥 UUID，传给 `--key` |
| `EVSIGN_PASSWORD` | Secret | 空 | 签名密码，非空时传给 `-p`，未设置时不传 |
| `EVSIGN_CERT_ID` | Variable | `0` | 证书编号，传给 `--cert`，`0` 表示自动选择 |
| `EVSIGN_TIMESTAMP` | Variable | `auto` | 时间戳模式，支持 `auto`、`cloud` 或 `digicert` |
| `EVSIGN_NETWORK` | Variable | 自动回退 | 网络通道；未设置时先走 `direct`，网络超时回退 `cdn` |
| `EVSIGN_CLI_URL` | Variable | 脚本中指定的版本地址 | 同一客户端文件的备用下载地址，下载和重定向仅允许 `mc.evsign.cn` 与 `down.evsign.cn` 的 HTTPS 链接 |

机密隔离遵循以下边界：

- **分步隔离**：`EVSIGN_KEY` 与 `EVSIGN_PASSWORD` 仅注入单独的 `scripts/evsign.mjs sign` 步骤，不与编译、打包或应用内更新私钥共处同一步骤。
- **日志脱敏**：脚本以无 Shell 模式调用客户端，自动注册 GitHub Actions 掩码并在内存中抹除标准输出与错误输出中的密钥和密码字面量。
- **外部触发隔离**：由外部拉取请求或评论触发的工作流均不访问任何仓库机密，`scripts/tests/release-workflow.test.mjs` 对全仓工作流执行该检查。

## 签名范围与派生程序

每个目标架构（x64 与 ARM64）在构建打包阶段签署 5 类自有 PE 文件，不重新签署第三方组件。下表列出构建期直接提交签名的文件。

| 文件 | 来源 | 说明 |
| --- | --- | --- |
| `argus-taskmgr-launcher.exe` | `crates/argus-service` | 阶段 1 签名，随后编译嵌入 `argus.exe` |
| `argus-taskmgr-recover.exe` | `crates/argus-service` | 阶段 1 签名，随后编译嵌入 `argus.exe` |
| `argus.exe` | `src-gpui` | 阶段 2 签名一次，同时供安装包与免安装版复用 |
| `uninstall.exe` | NSIS 动态生成 | 阶段 2 以固定文件名签名后回填至安装包 |
| `Argus_<版本>_<架构>-setup.exe` | NSIS 最终输出 | 阶段 3 签名，完成后再生成应用内更新签名 |

运行期落盘的其余可执行文件均由上述已签文件按原字节复制或释放，完整保留嵌入式 Authenticode 签名：

- **特权服务程序**：`C:\Program Files\Argus Privileged\argus-service.exe` 由已签名的 `argus.exe` 整文件流式复制生成。
- **管理员专用副本**：`runtime\dev.argus.taskmanager\<账户 SID>\argus-admin.exe` 由已签名的 `argus.exe` 整文件复制生成，并按整文件 SHA-256 与源程序核对一致性。
- **管理员普通权限引导器**：同目录下的 `argus-launcher.exe` 从 `argus.exe` 内嵌的已签名 `argus-taskmgr-launcher.exe` 原字节写出。
- **任务管理器替换组件**：启动器、恢复程序与自检临时文件 `argus-taskmgr-probe.exe` 取自阶段 1 已签资产；界面副本 `argus-taskmgr-ui.exe` 整文件复制自 `argus.exe`。
- **免安装版与安装临时程序**：免安装版 `Argus_<版本>_<架构>.exe` 及安装期释放到 `%TEMP%` 的 `argus-version.exe`、`argus-installer.exe` 均取自同一份已签名的 `argus.exe`，不得二次重签。
- **第三方组件**：按需下载的 `PawnIO_setup.exe`、内嵌的 PawnIO 模块与 NSIS 标准插件 DLL 保持上游原有状态，不予重签。

## 验证工作流

[`signing.yml`](../../.github/workflows/signing.yml) 供[正式发布](release.md#release)和手动验证共用。发布工作流在核对标签后构建两个架构，与代码检查同时进行；检查未通过时，已签名的程序不会进入更新签名与发布。手动验证在 `main` 上运行 **Code signing verification**，可选择 `all`、`x64` 或 `arm64`。手动验证的制品保留 14 天，包含文件名带提交短编号的免安装程序和安装包、SHA-256 校验值与签名报告。

### 签名顺序

工作流在隔离的 Windows 运行器上按以下顺序构建并签署产物：

1. 编译并签署两个任务管理器辅助程序。
2. 核对辅助程序签名，将其嵌入并编译主程序 `argus.exe`，再生成 NSIS 脚本并第一遍捕获未签名的 `uninstall.exe`。
3. 批量签署 `argus.exe` 与固定文件名的 `uninstall.exe`。
4. 核对两者签名，第二遍调用 NSIS 校验卸载器字节未变后回填已签卸载器，生成最终安装包并完成安装包签名。

每次签名返回后，`scripts/evsign.mjs` 逐字节比对未签名原件与签名后文件，只允许 PE 校验和、安全目录、8 字节对齐零填充与末尾追加的证书表变化。随后 `scripts/verify-authenticode.ps1` 在未导入额外根证书的系统环境中校验公信链状态为 `Valid`、证书非自签名、含时间戳签名且摘要算法属于 SHA-2。签名报告记录各文件的证书指纹，允许同一批次的证书轮换。

### 安装与特权副本检查

安装包签名通过后，工作流在一次性运行器上执行静默安装，并依次安装特权服务、开启当前账户的管理员运行授权、启用系统任务管理器替换。

脚本逐一核对以下 8 个落盘文件的 SHA-256 与对应已签输入一致，且 `Get-AuthenticodeSignature` 状态均为 `Valid`：

- 安装目录中的 `argus.exe` 与 `uninstall.exe`
- 特权目录中的 `argus-service.exe`
- 管理员运行目录中的 `argus-admin.exe` 与 `argus-launcher.exe`
- 任务管理器替换组件 `argus-taskmgr-launcher.exe`、`argus-taskmgr-recover.exe` 与 `argus-taskmgr-ui.exe`

核对通过后，脚本依次恢复任务管理器、撤销管理员授权、移除服务，并调用 `scripts/uninstall-smoke.mjs` 验证静默卸载。

## 正式发布与更新签名

Windows Authenticode 向操作系统标识可执行文件的发布者；Minisign 与 ML-DSA 供已安装的 Argus 客户端校验更新安装包与更新说明。

客户端应用内更新仅校验 `resources/app.json` 内置的更新公钥与版本号，不绑定 Authenticode 证书的主体名称或指纹。因此云端代码签名证书轮换不会影响存量客户端的自动更新。

正式发布在新的运行器上按本次运行、架构与提交编号取回已签名的安装包和免安装程序，再次验证两者的 Authenticode 签名。`argus-update-signer` 随后对最终安装包与更新说明生成 `.sig`，配置后量子密钥时还会生成 `.pqsig`。发布工作流核验更新签名并生成 `SHA256SUMS.txt`。任一签名或验证步骤失败都会中止发布。密钥配置见[更新签名密钥](release.md#更新签名密钥)。
