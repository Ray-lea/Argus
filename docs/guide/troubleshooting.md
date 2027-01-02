# 常见报错

本页汇总开启特权服务、管理员运行、内核传感器与任务管理器替换时的常见报错，以及 NVIDIA 驱动配置引起的录制与启动问题的处理方法。设置页或首次启动引导中，报错下方的**查看解决办法**会打开对应的小节。

## 目录权限

特权服务与管理员启动以 SYSTEM 或管理员身份运行 `C:\Program Files\Argus Privileged`（下称服务目录）中的程序。为防止其他账户下的程序替换这些文件，Argus 在安装、更新、修复与启动前检查 `C:\Program Files`、服务目录及其中的文件，内核传感器同样检查 PawnIO 驱动所在的目录。检查不通过时，Argus 停止操作并在报错中写明该目录，不会自动修改它的权限。

这些目录只允许 SYSTEM、Administrators 与 TrustedInstaller 修改，所有者也须为三者之一。各目录的默认设置如下：

| 目录 | 所有者 | 继承上级目录的权限 | Users 的权限 |
| --- | --- | --- | --- |
| `C:\Program Files` | TrustedInstaller | 否 | 读取和执行 |
| 服务目录 | Administrators | 否 | 读取和执行 |
| PawnIO 驱动目录 | 随安装位置而定 | 随安装位置而定 | 不可写入 |

以下命令均在管理员终端中运行：右键单击**开始**按钮，选择**终端（管理员）**；Windows 10 中为 **Windows PowerShell（管理员）**。查看目录的权限与所有者，`<目录>` 替换为报错中的路径：

```powershell
icacls "<目录>"
(Get-Acl "<目录>").Owner
```

`C:\Program Files` 在英文版 Windows 中的默认输出如下。其他语言的系统中，部分账户名称显示为当地语言：

```text
C:\Program Files NT SERVICE\TrustedInstaller:(F)
                 NT SERVICE\TrustedInstaller:(CI)(IO)(F)
                 NT AUTHORITY\SYSTEM:(M)
                 NT AUTHORITY\SYSTEM:(OI)(CI)(IO)(F)
                 BUILTIN\Administrators:(M)
                 BUILTIN\Administrators:(OI)(CI)(IO)(F)
                 BUILTIN\Users:(RX)
                 BUILTIN\Users:(OI)(CI)(IO)(GR,GE)
                 CREATOR OWNER:(OI)(CI)(IO)(F)
                 APPLICATION PACKAGE AUTHORITY\ALL APPLICATION PACKAGES:(RX)
                 APPLICATION PACKAGE AUTHORITY\ALL APPLICATION PACKAGES:(OI)(CI)(IO)(GR,GE)
                 APPLICATION PACKAGE AUTHORITY\ALL RESTRICTED APPLICATION PACKAGES:(RX)
                 APPLICATION PACKAGE AUTHORITY\ALL RESTRICTED APPLICATION PACKAGES:(OI)(CI)(IO)(GR,GE)
```

### 恢复默认权限

以下命令把 `C:\Program Files` 或服务目录的所有者与权限恢复为默认设置，其他账户额外获得的权限随之移除。继承该目录权限的子文件夹同步更新，单独设置过权限的子文件夹保持不变。

> [!CAUTION]
> 只修改报错中的目录本身：不要运行 `icacls /reset`、`icacls /t` 或 `takeown /r`，也不要勾选属性中替换所有子对象权限或所有者的选项。这些操作会改写其中每个程序的权限，且无法撤销。

命令须在 PowerShell 中运行，命令提示符不支持。它们先把当前的所有者与权限保存到用户目录，再写入默认设置。报错中的目录为 `C:\Program Files` 时运行：

```powershell
$folder = "C:\Program Files"
$acl = Get-Acl $folder
$acl.Sddl | Set-Content "$HOME\Argus-permissions-$(Get-Date -Format yyyyMMdd-HHmmss).txt"
$acl.SetSecurityDescriptorSddlForm("O:S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464D:PAI(A;OICIIO;GA;;;CO)(A;OICIIO;GA;;;SY)(A;;0x1301bf;;;SY)(A;OICIIO;GA;;;BA)(A;;0x1301bf;;;BA)(A;OICIIO;GXGR;;;BU)(A;;0x1200a9;;;BU)(A;CIIO;GA;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)(A;;FA;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)(A;;0x1200a9;;;AC)(A;OICIIO;GXGR;;;AC)(A;;0x1200a9;;;S-1-15-2-2)(A;OICIIO;GXGR;;;S-1-15-2-2)", "Owner, Access")
Set-Acl $folder $acl
```

报错中的目录为服务目录时运行：

```powershell
$folder = "C:\Program Files\Argus Privileged"
$acl = Get-Acl $folder
$acl.Sddl | Set-Content "$HOME\Argus-permissions-$(Get-Date -Format yyyyMMdd-HHmmss).txt"
$acl.SetSecurityDescriptorSddlForm("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)", "Owner, Access")
Set-Acl $folder $acl
```

目录中的文件较多时耗时较长，完成前不要关闭终端。完成后再次查看该目录的权限与所有者，确认已恢复默认设置，然后回到 Argus 重试。需要撤销时运行以下命令，`<目录>` 为修改过的目录，`<备份文件>` 为用户目录中保存的 `Argus-permissions-` 开头的文件：

```powershell
$acl = Get-Acl "<目录>"
$acl.SetSecurityDescriptorSddlForm((Get-Content "<备份文件>"), "Owner, Access")
Set-Acl "<目录>" $acl
```

### 修改权限后程序无法打开或安装

用 `icacls /inheritance:r` 修改 `C:\Program Files` 后，程序可能提示拒绝访问，安装程序可能无法写入文件。按[恢复默认权限](#恢复默认权限)处理 `C:\Program Files` 即可恢复。

该目录继承 `C:\` 的权限时，这一参数会移除 SYSTEM 与 Administrators 的权限。此后 `icacls` 无法更新所有者为 SYSTEM 或 TrustedInstaller 的子文件夹，但仍显示处理成功。

### 目录允许其他账户写入

`icacls` 的输出中，TrustedInstaller、SYSTEM 与 Administrators 以外的账户或组带有 `F`、`M`、`W`、`WD`、`AD`、`D`、`DC`、`WDAC`、`WO` 等写入类权限时，检查不通过。`C:\Program Files` 或服务目录的输出中带 `(I)` 的条目表示开启了权限继承，也不是默认设置。常见原因是在文件夹属性中为 Users 或当前账户添加了“完全控制”，或开启了继承。

报错中的目录为 `C:\Program Files` 或服务目录时，按[恢复默认权限](#恢复默认权限)处理。

其他目录用以下命令逐个移除这些账户或组，`<账户或组>` 为 `icacls` 输出中冒号前的名称。带 `(I)` 的条目继承自上级目录，须在上级目录中移除。再次运行 `icacls` 确认后，回到 Argus 重试：

```powershell
icacls "<目录>" /remove:g "<账户或组>"
```

### 目录的所有者不正确

`(Get-Acl "<目录>").Owner` 显示的不是 SYSTEM、Administrators 组或 TrustedInstaller 时检查不通过，常见于在属性的“高级”中把所有者改成了当前账户。名为 Administrator 的账户是单个用户，不等同于 Administrators 组。

报错中的目录为 `C:\Program Files` 或服务目录时，按[恢复默认权限](#恢复默认权限)处理，所有者与权限一并恢复。

> [!WARNING]
> `takeown` 必须带 `/a`，且不要加 `/r`：不带 `/a` 会把所有者设为当前账户，加 `/r` 会改写目录中所有文件的所有者。

其他目录运行以下命令，把所有者设为 Administrators 组后重试：

```powershell
takeown /f "<目录>" /a
```

### 目录是符号链接或目录联接

报错中的路径是符号链接或目录联接时，实际的文件位于其他位置，Argus 无法确认其权限，因此停止操作。这种情况常见于用“C 盘搬家”一类的工具把文件夹迁移到其他磁盘。

路径为 `C:\Program Files` 时，需先用原来的迁移工具还原。路径为服务目录时，可用以下命令只删除联接本身，迁移目标处的文件保留。之后在**特权服务**卡片中单击**修复服务**（未安装时单击**安装并启用**），Argus 会重新创建服务目录；已开启管理员运行的，再在**管理员运行**卡片中单击**修复授权**：

```powershell
cmd /c rmdir "C:\Program Files\Argus Privileged"
```

删除联接时不要给 `rmdir` 加 `/s`，也不要改用 `Remove-Item`：它们可能连同原位置中的文件一起删除。

### 目录缺少有效的权限配置

目录没有权限列表（所有账户均可完全控制），或含有 Argus 无法判断的条目（如带条件的权限条目）时，检查不通过。这类设置多由第三方的权限管理或安全工具写入。

可在该工具中撤销对此目录的改动。无法撤销时，`C:\Program Files` 与服务目录按[恢复默认权限](#恢复默认权限)处理，其他目录在文件夹属性的**安全 → 高级**中移除异常的条目。无法确定来源时，可在缺陷报告中附上 `icacls` 的输出与[诊断日志](README.md#日志)。

### 目录中的文件或子文件夹权限异常

报错中的目录本身通过了检查，但其中文件或子文件夹的所有者或权限不符合要求，或其中含有符号链接或目录联接。

报错中的目录为服务目录时，在**特权服务**卡片中单击**卸载**，再单击**安装并启用**：卸载会删除服务文件与授权记录，重新安装时以正确的权限重新写入。其他目录可用以下命令找出其中的文件与链接，再按上文的方法处理：

```powershell
icacls "<目录>\*"
cmd /c dir /al /s "<目录>"
```

## 特权服务与管理员运行

以下报错出现在**特权服务**与**管理员运行**卡片中，与目录权限无关，或需先排除目录权限以外的原因。

### 拒绝访问

安装、更新或卸载特权服务时，Windows 可能返回“拒绝访问”。常见原因如下：

- Administrators 组失去了 `C:\Program Files` 的修改权限，常见于按其他方法修改过该目录的权限。
- 安全软件拦截了对 Program Files 的写入或服务的创建。可查看安全软件的拦截记录，并按[信任列表的路径](settings/task-manager.md#信任列表的路径)把 Argus 加入信任列表。

`icacls "C:\Program Files"` 的输出中，`BUILTIN\Administrators` 应有一行带 `(M)` 或 `(F)`，且同一行没有 `(IO)`：带 `(IO)` 的条目只对子文件夹生效。没有这样的一行时，按[恢复默认权限](#恢复默认权限)处理后重试。

### 当前账户不是管理员

管理员运行要求当前 Windows 账户属于 Administrators 组，标准账户无法开启。可改用[特权服务](settings/permissions.md#特权服务)：安装时输入管理员账户的密码完成一次授权，此后本账户即可通过服务执行进程与服务管理等操作。

### 无法创建管理员启动任务

Windows 任务计划程序未能创建管理员启动任务时，管理员运行保持关闭。常见原因是 360 等安全软件的计划任务防护：在安全软件的拦截记录中找到对应的 Argus 操作，允许后重试。没有对应记录时，可在缺陷报告中附上[诊断日志](README.md#日志)。

### 管理员启动需要修复

管理员运行已开启、但 Argus 未以管理员身份启动时，**管理员运行**卡片提示修复，常见情况如下：

- 更新 Argus 后，管理员启动所用的副本仍是旧版本：退出 Argus，从新版程序打开后单击**修复授权**。
- 自动管理员启动未完成，当前仍以普通权限运行：单击**修复授权**，并完成 Windows 授权。

修复时提示目录问题的，按[目录权限](#目录权限)处理。

### 服务已授权给另一个账户

特权服务一次只授权一个 Windows 账户。服务已由另一个账户安装时，本账户无法使用、更新或修复它。

如需改由本账户使用，单击**卸载**并完成管理员授权，再单击**安装并启用**。卸载后，原账户不能再使用该服务；已开启的任务管理器替换会先恢复为 Windows 任务管理器。

### 同名服务不属于 Argus

Windows 中已有名为 `ArgusPrivileged` 的服务，但其服务类型、运行账户或程序路径与 Argus 安装的服务不一致，例如在**服务**管理单元中改过它的登录身份，或其他工具改写了它的程序路径。Argus 不会更新、卸载或覆盖这样的服务。可运行以下命令查看它的配置：

```powershell
sc.exe qc ArgusPrivileged
```

Argus 安装的服务中，`TYPE` 为 `WIN32_OWN_PROCESS`，`SERVICE_START_NAME` 为 `LocalSystem`。`BINARY_PATH_NAME` 为服务目录中的 `argus-service.exe` 加 `--argus-service` 参数；指向其他软件时，该服务属于其他软件，不要删除。

> [!CAUTION]
> 删除前确认程序路径位于服务目录中：删除的服务注册无法恢复。

程序路径位于服务目录中时，运行以下命令停止并删除该服务注册，再在 Argus 中单击**安装并启用**。服务仍在运行时，Windows 只把它标记为待删除，无法重新安装；服务未运行时，第一条命令提示服务未启动，可忽略：

```powershell
sc.exe stop ArgusPrivileged
sc.exe delete ArgusPrivileged
```

## 任务管理器启动慢或窗口无响应

遇到启动慢、窗口未显示或显示后无响应时，记下触发时间和打开方式，在[诊断日志](README.md#日志)中找到 `argus.log`，提交缺陷报告时一并附上同一目录中的 `taskmgr.log`（如有）。日志中各启动与卡顿诊断字段的含义见[启动与卡顿诊断](../architecture/host.md#启动与卡顿诊断)。

## NVIDIA 即时回放自动录制或启动即崩溃

NVIDIA 显示驱动预置的应用配置“GOM - Optical Measuring Techniques”只按文件名 `argus.exe` 识别 GOM 公司的同名测量软件，不检查所在文件夹，因此任何位置的 Argus 主程序都会被当作该软件。NVIDIA App 随之把 Argus 视为游戏，可能出现以下现象：

- 开启**即时回放**时，Argus 窗口获得焦点后屏幕角落出现即时回放的指示，保存的回放位于以“GOM - Optical Measuring Techniques”命名的文件夹中。`argus.exe` 退出后录制停止。
- 0.9.0 之前的版本启动后立即退出，Windows 事件查看器的应用程序错误记录中，故障模块为 `NvPresent64.dll`，异常代码为 `0x80000003`。

这条配置只匹配主程序 `argus.exe`。经任务管理器替换打开的 `argus-taskmgr-ui.exe` 与管理员运行的 `argus-admin.exe` 不受影响，因此同一台电脑上的录制可能随打开方式出现或消失。

使用 NVIDIA 显卡时，[诊断日志](README.md#日志)中的 `argus.log` 在启动时记下驱动为 Argus 选用的应用配置，以 `NVIDIA application profile` 开头。其中出现“GOM - Optical Measuring Techniques”时，即属本节的情况。

### 停止自动录制

以下操作在 NVIDIA App 中进行，需由用户自行完成，Argus 不修改驱动配置。在 NVIDIA App 的叠加层（默认快捷键 Alt+Z）中关闭**即时回放**后，显示 Argus 窗口不再启动录制；需要录制游戏时再开启。

不要通过重命名 `argus.exe` 规避：安装程序与应用内更新只替换 `argus.exe`，改名后的程序不再随之更新，开始菜单的快捷方式也仍指向原文件。

### 启动即崩溃

同样的崩溃记录曾在 NVIDIA Smooth Motion（AI 插帧）对 Argus 生效时出现，关闭 Smooth Motion 后恢复正常。0.9.0 及之后的版本检测到 Smooth Motion 生效时，先在独立进程中测试显卡的绘制，测试失败时临时改用其他显卡或 CPU 绘制，见[硬件加速](settings/animation.md#硬件加速)。

仍使用 0.9.0 之前的版本时，更新到最新版本。暂时无法更新时，在 NVIDIA App 中关闭 Smooth Motion 后再启动 Argus。更新后仍出现同样的崩溃时，记下崩溃时间，提交缺陷报告并附上[诊断日志](README.md#日志)中的 `argus.log`。

## 开启 RTX 动态鲜艳度后窗口闪烁或偏橙

在 NVIDIA App 中开启 **RTX 动态鲜艳度**，且 Argus 由 NVIDIA 显卡绘制时，0.10.0 之前的版本可能每隔约一秒闪烁一次，颜色逐渐偏橙、偏黄。该滤镜直接改写窗口已绘制的像素，Argus 复用这些像素时，滤镜的效果随之叠加。

0.10.0 及之后的版本检测到像素被改写时，改用不经过该滤镜的方式显示画面，Argus 窗口因此不呈现动态鲜艳度的效果。[诊断日志](README.md#日志)中的 `argus.log` 会出现 `Back buffer changed during presentation`。

更新后仍出现闪烁或偏色时，在 NVIDIA App 中关闭 RTX 动态鲜艳度，或在 Argus 的**设置** > **动画**中把**渲染 GPU** 改为核显，并提交缺陷报告，附上 `argus.log`。

## 其他页面中的报错

以下报错的处理方法写在各功能的页面中：

- 服务停止，或 Windows 拒绝启动服务：见[服务停止或无法启动](settings/permissions.md#服务停止或无法启动)。
- 服务显示“已损坏”：见[已损坏的服务](settings/permissions.md#已损坏的服务)。
- 服务版本不兼容：见[服务的启动与更新](settings/permissions.md#服务的启动与更新)。
- PawnIO 设备被禁用、待重启、加载失败、驱动包缺少文件或安装记录冲突时，见[驱动与设备的故障处理](settings/kernel-sensors.md#驱动与设备的故障处理)。
- 任务管理器替换的冲突、注册表操作被拒绝或程序文件被占用：见[替换系统任务管理器](settings/task-manager.md#开启替换)与[安全软件的拦截](settings/task-manager.md#安全软件的拦截)。
