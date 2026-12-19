# 在 Argus 中查看雷神 aibook 15 的风扇

适用于 **ThundeRobot aibook 15-MTL，BIOS R07BB09**。采集脚本复用雷神控制中心已安装的 BOEKernelService 和 hwinterface.dll。它只调用调优项目的 `Get-EcFanStatus`，不会启动服务、改风扇曲线或切换电源模式。

## 启动

1. 准备 PowerShell 7.2 或更高版本，并确认已有的[调优项目](https://github.com/cssn12333/thunderobot-aibook15-tuning/tree/603445898fd1462f6363441882db9e5a1e2b0e94)能正常读取风扇状态。采集脚本会检查机型、BIOS 和风扇脚本的 SHA-256。若版本不匹配，可把链接中的版本单独解压，保留原来的调优目录。
2. 双击本目录的 [Start.cmd](Start.cmd)，选择包含“核心脚本”的调优项目根目录。保留采集窗口，按 Ctrl+C 停止。无需配置开机自启。
3. 以同一 Windows 账号运行支持此功能的 Argus。若从源码试用，先退出已有实例（包括托盘），再按[构建说明](../../docs/development/build.md)构建并运行。
4. 打开 **性能 → CPU → 详情**，等待几秒查看 **aibook 15 · EC**。在组件设置中可单独选择 **EC 风扇 1** 和 **EC 风扇 2**。启用历史记录中的传感器采集后，可在 CPU 分组中对照实测转速、目标转速和温度曲线。

如需单次诊断，在本仓库根目录打开 PowerShell，按实际位置修改下方路径。请先关闭持续采集窗口，以免两个采集进程同时运行。

```powershell
pwsh -NoProfile -File .\integrations\aibook\Watch-Aibook.ps1 -TuningRoot 'D:\thunderobot-aibook15-tuning' -Once
```

组件设置只在收到有效样本后才提供两项 EC 风扇读数。已经选中的读数在采集暂停时保留，等待新样本。

如果要退回不支持 EC 风扇的旧版，先备份 `settings.json`。旧版保存设置时会忽略这两项读数和它们的排列顺序。再次升级后，可恢复备份，或在桌面和任务栏组件中重新选择并排序。

## 如何读数

- **风扇 1、2** 按固件编号显示。实测转速与目标转速均以 RPM 为单位。风扇停转时保留 0 RPM，采集断开时显示缺失。
- **CPUT、CPUS、WLAS、CHIS** 为四个 EC 温度通道，单位为 °C。不要把它们当作 CPU 封装或 GPU 核心温度。
- **模式和档位** 取自 EC。调度策略来自同一调优目录下的 `核心脚本\daemon_state.json`。该文件缺失或超过 25 秒未刷新时，卡片会省略策略名，其余读数仍可使用。

## 数据存放与故障排查

[采集脚本](Watch-Aibook.ps1)每隔约 2 秒替换一次 `%USERPROFILE%\.argus-aibook\telemetry.json`，其中只保留最近一条样本。Argus 检查版本、时间戳、数值和长度。超过 7 秒的样本会在下一次读取时失效。关闭脚本后无需手动清理文件。

如果替换文件时遇到短暂占用，采集脚本会保留上一条完整样本，最多重试 5 次。若仍然无法替换文件，脚本会报错退出。请检查文件占用和目录写入权限，排除问题后重新启动采集脚本。

如果缺少卡片，先检查单次诊断能否输出 JSON，再确认 Argus 与采集脚本使用同一 Windows 账号。若雷神接口读取失败，先检查原调优项目能否正常显示状态。
