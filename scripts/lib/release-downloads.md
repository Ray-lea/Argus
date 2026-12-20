## 下载文件说明 / Download files

### 简体中文

日常使用建议选择安装版，便于更新和维护。

| | 安装版（推荐） | 免安装版 |
|---|---|---|
| **文件** | x64：`Argus_{{version}}_x64-setup.exe`<br>ARM64：`Argus_{{version}}_arm64-setup.exe` | x64：`Argus_{{version}}_x64.exe`<br>ARM64：`Argus_{{version}}_arm64.exe` |
| **使用方式** | 安装至 `Program Files`，安装与更新需管理员授权 | 单文件，下载后直接运行 |
| **版本更新** | 应用内下载并安装 | 仅提示新版本，需手动下载并替换 EXE |
| **快捷方式与卸载入口** | 安装时自动创建，卸载时自动清理服务、计划任务、自启与任务管理器替换 | 无；若启用了特权服务、管理员运行、任务管理器替换或开机自启，删除 EXE 前须先在“设置 → 权限”或“关于”中清理系统组件 |
| **特权服务与任务管理器替换**（如已启用） | 随版本更新自动同步 | 替换 EXE 后，需在“设置 → 权限”中单击“更新服务” |

- 两个版本共用当前 Windows 账户的设置与历史数据。
- 特权服务和 PawnIO 均为可选组件，可在设置中按需安装或启用；日常使用或需要特权服务、任务管理器替换时，建议优先选择安装版。

### English

The installer is recommended for everyday use, as it is easier to update and maintain.

| | Installer (recommended) | Portable version |
|---|---|---|
| **File** | x64: `Argus_{{version}}_x64-setup.exe`<br>ARM64: `Argus_{{version}}_arm64-setup.exe` | x64: `Argus_{{version}}_x64.exe`<br>ARM64: `Argus_{{version}}_arm64.exe` |
| **Setup** | Installs to `Program Files`; installing and updating require administrator permission | Single executable; runs directly after download |
| **Updates** | Downloaded and installed in the app | Notification only; download and replace the EXE manually |
| **Shortcuts and uninstall entry** | Created during installation; uninstaller removes the service, scheduled task, autostart and Task Manager replacement | None; if you enable the privileged service, administrator startup, Task Manager replacement or autostart, clean them up in Settings → Permissions or About before deleting the EXE |
| **Privileged service and Task Manager replacement** (if enabled) | Updated together with Argus | After replacing the EXE, click **Update service** in Settings → Permissions |

- Both versions share the settings and history of the current Windows account.
- The privileged service and PawnIO are optional components that can be installed or enabled in Settings as needed; the installer is recommended for everyday use or when using the privileged service or Task Manager replacement.
