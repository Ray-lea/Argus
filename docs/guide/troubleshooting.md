# 常见报错

本页汇总开启特权服务、管理员运行、内核传感器与任务管理器替换时的常见报错及处理方法。设置页或首次启动引导中，报错下方的**查看解决办法**会打开对应的小节。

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

### 目录允许其他账户写入

`icacls` 的输出中，TrustedInstaller、SYSTEM 与 Administrators 以外的账户或组带有 `F`、`M`、`W`、`WD`、`AD`、`D`、`DC`、`WDAC`、`WO` 等写入类权限时，检查不通过。`C:\Program Files` 或服务目录的输出中带 `(I)` 的条目表示开启了权限继承，也不是默认设置。常见原因是在文件夹属性中为 Users 或当前账户添加了“完全控制”，或开启了继承。

> [!CAUTION]
> 只修改报错中的目录本身：不要运行 `icacls /reset`、`icacls /t` 或 `takeown /r`，也不要勾选属性中替换所有子对象权限或所有者的选项。这些操作会改写其中每个程序的权限，且无法撤销。

报错中的目录为 `C:\Program Files` 时，依次运行以下命令。第一条把所有者设为 Administrators 组：所有者为 TrustedInstaller 时，管理员也无法修改该目录的权限，而 Argus 接受 Administrators 组作为所有者。第二条关闭继承并移除继承来的条目，第三条把 Users 恢复为默认的只读权限：

```powershell
takeown /f "C:\Program Files" /a
icacls "C:\Program Files" /inheritance:r
icacls "C:\Program Files" /remove:g "*S-1-5-32-545" /grant "*S-1-5-32-545:(RX)" "*S-1-5-32-545:(OI)(CI)(IO)(GR,GE)"
```

报错中的目录为服务目录时运行：

```powershell
icacls "C:\Program Files\Argus Privileged" /inheritance:r
icacls "C:\Program Files\Argus Privileged" /remove:g "*S-1-5-32-545" /grant "*S-1-5-32-545:(OI)(CI)(RX)"
```

输出中仍有其他账户或组带有写入权限时（如 Authenticated Users、Everyone 或当前账户），用以下命令逐个移除，`<账户或组>` 为 `icacls` 输出中冒号前的名称。再次运行 `icacls` 确认后，回到 Argus 重试：

```powershell
icacls "<目录>" /remove:g "<账户或组>"
```

### 目录的所有者不正确

`(Get-Acl "<目录>").Owner` 显示的不是 SYSTEM、Administrators 组或 TrustedInstaller 时检查不通过，常见于在属性的“高级”中把所有者改成了当前账户。名为 Administrator 的账户是单个用户，不等同于 Administrators 组。

> [!WARNING]
> `takeown` 必须带 `/a`，且不要加 `/r`：不带 `/a` 会把所有者设为当前账户，加 `/r` 会改写目录中所有文件的所有者。

运行以下命令，把所有者设为 Administrators 组后重试：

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

可在该工具中撤销对此目录的改动，或在文件夹属性的**安全 → 高级**中按[默认权限](#目录权限)逐项恢复。无法确定来源时，可在缺陷报告中附上 `icacls` 的输出与[诊断日志](README.md#日志)。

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

- Administrators 组失去了 `C:\Program Files` 的修改权限，常见于按其他方法修改过该目录的权限。正常时 `icacls "C:\Program Files"` 的输出中有 `BUILTIN\Administrators:(M)` 一行。
- 安全软件拦截了对 Program Files 的写入或服务的创建。可查看安全软件的拦截记录，并按[信任列表的路径](settings/task-manager.md#信任列表的路径)把 Argus 加入信任列表。

> [!WARNING]
> 以下命令只修改 `C:\Program Files` 本身，不要加 `/t` 或 `/r`。

缺少 `BUILTIN\Administrators:(M)` 一行时，运行以下命令后重试：

```powershell
takeown /f "C:\Program Files" /a
icacls "C:\Program Files" /grant "*S-1-5-32-544:(M)"
```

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

遇到启动慢、窗口未显示或显示后无响应时，请记下触发时间和打开方式。在[诊断日志](README.md#日志)中找到 `argus.log`，提交缺陷报告时一并附上同一目录中的 `taskmgr.log`（如有）。

`argus.log` 的启动行用 `entry=show` 标记任务管理器唤起，用 `entry=probe` 标记开启替换时的自检。`entry=invalid` 表示启动参数无效。自检进程通常保持隐藏，应答后退出。若自检期间打开 Argus 或收到登录时的隐藏启动请求，进程会继续运行。若请求由已有实例处理，原窗口继续运行。

任务管理器冷启动时，`startup timeline` 记录各步骤的时间，超时时用 `last` 标出最后完成的步骤。启动器完成唤起或自检用时超过 2 秒时，`taskmgr.log` 中会出现 `slow activation`。

窗口无响应后又恢复时，请保留 `ui thread stalled` 和 `ui thread recovered` 两行。前者记录当时正在处理的操作，后者记录持续时间。系统睡眠、休眠以及拖动窗口和打开菜单时等待操作的时间不计入卡顿。

## 其他页面中的报错

以下报错的处理方法写在各功能的页面中：

- 服务停止，或 Windows 拒绝启动服务：见[服务停止或无法启动](settings/permissions.md#服务停止或无法启动)。
- 服务显示“已损坏”：见[已损坏的服务](settings/permissions.md#已损坏的服务)。
- 服务版本不兼容：见[服务的启动与更新](settings/permissions.md#服务的启动与更新)。
- PawnIO 设备被禁用、待重启、加载失败、驱动包缺少文件或安装记录冲突时，见[驱动与设备的故障处理](settings/kernel-sensors.md#驱动与设备的故障处理)。
- 任务管理器替换的冲突、注册表操作被拒绝或程序文件被占用：见[替换系统任务管理器](settings/task-manager.md#开启替换)与[安全软件的拦截](settings/task-manager.md#安全软件的拦截)。
