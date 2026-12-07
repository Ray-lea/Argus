# 依赖与安全维护

本页说明工具链与依赖的版本管理和漏洞检查，列出进程操作、特权服务、更新签名与诊断日志的安全边界，并记录停维护依赖的后续迁移。

## 工具链与依赖

`Cargo.toml`、`.node-version` 与 `package.json` 声明工具链版本，`Cargo.lock` 和 `pnpm-lock.yaml` 锁定依赖。`pnpm check:security` 检查依赖漏洞。

升级依赖后，依次完成以下步骤：

1. 运行 `node scripts/notices.mjs`，更新第三方声明。
2. 运行 `start.bat check`。

## 安全边界

以下各节说明进程操作、特权服务、更新签名、诊断日志与验证环境的规则。

### 进程操作

涉及进程的操作按 PID 与创建时间核对目标身份。

结束操作在同一个已核对身份的句柄上检查关键进程标志，使用 [`IsProcessCritical`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-isprocesscritical)，不另外要求完整的查询权限。成功的否定结果、关键进程和检查失败分别处理；检查失败时拒绝执行，即使请求了强制结束。

以其他账户运行新任务时，密码以按值传递的 `SecretString` 进入 `argus_app::tasks`，`TaskOptions` 的调试输出遮蔽命令与凭据，UTF-8 与 UTF-16 密码缓冲区在释放时清零。

### 特权服务

特权服务根据调用账户和命令类型授权，内核传感器通过固定的 PawnIO 模块读取。权限边界见[特权服务](../architecture/privileged-service.md)。

### 更新签名

> [!IMPORTANT]
> 保留已安装客户端信任的公钥（包括 `updater.pqPubkeys` 中的后量子公钥），以及签名对版本号的校验。

客户端使用 `resources/app.json` 中的公钥验证更新包和更新说明的签名与版本。列有后量子公钥时，客户端另校验 ML-DSA-65 签名，见[后量子签名](release.md#后量子签名)。签名工作流从 GitHub Secrets 读取私钥，具体流程见[提交与发布](release.md)。

### 诊断日志

诊断日志记录失败阶段、系统错误码及直接参与失败的路径，重复错误按类别限频。

### 验证环境

安装、卸载和服务变更在隔离环境中验证。

## 停维护依赖的后续迁移

2026-11-06 核对了以下 Windows 构建中的间接依赖。v0.4.0 暂缓替换，保留常规审计中的维护提示；后续迁移需复核组件接口、文字与图标绘制、输入交互及资源开销。

| 依赖 | 当前引入路径 | 维护公告 | 后续方向 |
| --- | --- | --- | --- |
| `instant 0.1.13` | `gpui-base`、`gpui-component` | [RUSTSEC-2024-0384](https://rustsec.org/advisories/RUSTSEC-2024-0384.html) | 跟进上游，评估改用 `web-time`，核对动画、光标与撤销记录的计时行为 |
| `paste 1.0.15` | `gpui-component` | [RUSTSEC-2024-0436](https://rustsec.org/advisories/RUSTSEC-2024-0436.html) | 评估维护中的 `pastey`，复核宏展开 |
| `chrono 0.4.45` | `gpui-pre`、`gpui-pre-scheduler` | [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) | 跟进上游改用 `jiff` 或 `time`，本地补丁不新增对 `chrono` 的使用 |
| `ttf-parser 0.25.1` | `gpui-pre` | [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192.html) | 跟进上游迁移直接字体查询，评估 Skrifa／Fontations，保留字体覆盖检查 |

2026-12-05 升级到 GPUI Kit 0.12.0 后，GPUI Kit 仍引入 `instant` 与 `paste`，vendored GPUI 引入 `chrono` 与 `ttf-parser`。SVG 依赖 `usvg` 0.49 改用 HarfRust，`rustybuzz`（[RUSTSEC-2026-0206](https://rustsec.org/advisories/RUSTSEC-2026-0206.html)）已不在依赖树中。迁移需与现有的本地 GPUI 补丁一并评估。

锁文件中的 `rustls-pemfile`、`zbus_names`、`zvariant`、`zvariant_derive` 另有停维护提示，当前 Windows 目标的依赖树未使用这些包。扩展平台时重新核对。

每次发版以最新的审计数据库与实际的目标依赖树为准，相关的检查命令如下，`<包名>` 为要核对的依赖：

```powershell
pnpm check:security
cargo tree --target x86_64-pc-windows-msvc -i <包名>
```
