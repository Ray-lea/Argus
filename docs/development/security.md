# 依赖与安全维护

本页说明工具链与依赖的版本管理和漏洞检查，列出进程操作、特权服务、更新签名与诊断日志的安全边界，并记录停维护依赖的后续迁移。

## 工具链与依赖

`Cargo.toml`、`.rust-version`、`.node-version` 与 `package.json` 声明工具链版本，`Cargo.lock` 和 `pnpm-lock.yaml` 锁定依赖。`pnpm check:security` 检查依赖漏洞，其中 Rust 依赖只检查 Windows 目标，见[Rust 依赖审计](release.md#rust-依赖审计)。

升级依赖后，依次完成以下步骤：

1. 运行 `node scripts/notices.mjs`，更新第三方声明。
2. 运行 `start.bat check`。

## 安全边界

以下各节说明进程操作、特权服务、更新签名、诊断日志与验证环境的规则。

### 进程操作

进程操作按 PID 与创建时间核对目标身份并拦截关键进程，规则见[进程操作与会话](../architecture/core/operations.md)。以其他账户运行新任务时，密码以按值传递的 `SecretString` 进入 `argus_app::tasks`，`TaskOptions` 调试输出遮蔽命令与凭据，UTF-8 与 UTF-16 缓冲区释放时清零。

### 特权服务

特权服务根据调用账户和命令类型授权，内核传感器通过固定的 PawnIO 模块读取。权限边界见[特权服务](../architecture/privileged-service.md)。

### 更新签名

客户端使用 `resources/app.json` 中的公钥，分别校验安装包和更新说明的 Minisign（Ed25519）与 ML-DSA-65 签名。两种签名都必须有效且绑定目标版本。安装包校验失败时拒绝安装，更新说明校验失败时隐藏该说明。密钥管理与签名流程见[更新签名密钥](release.md#更新签名密钥)。

### 语言插件

[语言插件](../guide/settings/language-plugins.md)来自第三方，用户在添加文件时确认一次来源。确认后，插件可替换全部界面文字，但仍只是数据，边界如下：

- **只有数据**：`crates/argus-plugin` 把字节解析为校验过的文字，不访问文件、网络与系统接口，禁止 `unsafe`。依赖范围由 `scripts/tests/plugin-policy.test.mjs` 固定。
- **每次加载完整校验**：文件大小、条数、字段与每条译文在每次读取时重新检查，不信任此前的结果。
- **翻译范围**：不限制译文的内容。占位符、标记与控制字符的规则用于防止丢失进程名、数量等由 Argus 填入的内容，见[译文的规则](plugins.md#译文的规则)。
- **文件位置**：插件保存在 Argus 的本地数据目录中，文件名由标识的摘要生成，不使用插件提供的文字。本地数据目录本身可以是链接，其中的插件目录与文件为链接时拒绝使用。
- **恢复**：切换后的通知以之前的语言显示，可恢复之前的语言；语言选项始终使用原生名称。使用插件启动时未能完成，下次启动跳过该插件。
- **其他进程**：特权服务、安装程序与 AI 只读查询不使用插件的文字。日志只记录语言标签与数量。

### 诊断日志

诊断日志仅记录失败阶段、系统错误码与直接参与失败的路径并按类限频，机制见[采集层](../architecture/core.md)。

### 验证环境

安装、卸载和服务变更在隔离环境中验证。

## 停维护依赖的后续迁移

2026-11-06 核对了以下 Windows 构建中的间接依赖。当时暂缓替换，保留常规审计中的维护提示。后续迁移需复核组件接口、文字与图标绘制、输入交互及资源开销。

| 依赖 | 当前引入路径 | 维护公告 | 后续方向 |
| --- | --- | --- | --- |
| `paste 1.0.15` | `gpui-component` | [RUSTSEC-2024-0436](https://rustsec.org/advisories/RUSTSEC-2024-0436.html) | 评估维护中的 `pastey`，复核宏展开 |
| `ttf-parser 0.25.1` | `gpui` | [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192.html) | 跟进上游迁移直接字体查询，评估 Skrifa／Fontations，保留字体覆盖检查 |

2026-12-18 迁移到 GPUI Kit 1.0 与官方 `gpui` 0.3.0 后，`instant 0.1.13`（[RUSTSEC-2024-0384](https://rustsec.org/advisories/RUSTSEC-2024-0384.html)）与 `chrono 0.4.45`（[RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)）已不在依赖树中。上表只余 GPUI Kit 引入的 `paste` 与 vendored GPUI 引入的 `ttf-parser`。

2026-12-05 升级到 GPUI Kit 0.12.0 后，GPUI Kit 仍引入 `instant` 与 `paste`，vendored GPUI 引入 `chrono` 与 `ttf-parser`。SVG 依赖 `usvg` 0.49 改用 HarfRust，`rustybuzz`（[RUSTSEC-2026-0206](https://rustsec.org/advisories/RUSTSEC-2026-0206.html)）已不在依赖树中。迁移需与现有的本地 GPUI 补丁一并评估。

GPUI Kit 1.1 的基础库通过 `ashpd` 0.14 使用 `zbus` 6.x。Windows 宿主[直接接入组件与平台层](gpui/vendor.md#升级上游)后，锁文件中仅保留 `zbus` 6.12.0，已修复 [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html)、[RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740.html) 与 [RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752.html)。`zbus` 仅用于 Linux，不进入 Windows 构建，审计不再检查它。增加平台时，需将新目标加入 `deny.toml` 并复核审计结果。

每次发版以最新的审计数据库与实际的目标依赖树为准，相关的检查命令如下，`<包名>` 为要核对的依赖：

```powershell
pnpm check:security
cargo tree --target x86_64-pc-windows-msvc -i <包名>
```
