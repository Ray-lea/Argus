# 在构建机上编译与测试

本页说明如何把 Clippy、Rust 测试与构建交给局域网内的另一台 Windows 机器（下称构建机），以及哪些检查仍在本机进行，供贡献者与维护者查阅。

未配置构建机时，所有命令照常在本机运行。

## 配置构建机

构建机需要满足以下条件：

- x64 的 Windows 10、Windows 11 或 Windows Server 2025，磁盘至少有 60 GiB 可用空间。
- 已启用 Windows OpenSSH 服务器，本机可用 SSH 别名以密钥登录其管理员账户。虚拟机可用 `scripts/configure-vm-ssh.ps1` 配置。
- 同一账户已在虚拟机控制台或远程桌面登录。Rust 测试会创建窗口并使用 GPU，SSH 会话没有桌面。

构建机上无需安装开发工具，工具链由本机复制：

1. 在用户目录的 `.config/argus-lab/config.json` 中加入 `builder`，`host` 为 SSH 别名，`root` 为构建机上的目录，路径不含空格：

   ```json
   {
     "builder": { "host": "argus-builder", "root": "C:/argus-build" }
   }
   ```

2. 运行以下命令，把本机的 Rust、MSVC、Windows SDK、Git、Node.js 与依赖包复制到构建机：

   ```powershell
   node scripts/remote.mjs setup
   ```

3. 查看构建机的工具链版本、剩余空间与登录状态：

   ```powershell
   node scripts/remote.mjs status
   ```

`setup` 在构建机的 `root` 目录之外只写入两处：`C:\Program Files (x86)\Windows Kits\10`，以及注册表中指向该目录的 `KitsRoot10`。

本机升级 Rust 后，运行 `node scripts/remote.mjs setup rust` 更新构建机的工具链；两边版本不同时，每次运行都会提示。其他部分的名称为 `node`、`git`、`msvc`、`sdk` 与 `cargo`。

## 运行命令

配置构建机后，`pnpm verify` 与 `pnpm check` 自动在构建机运行 Clippy 与 Rust 测试。构建机无法连接时，改在本机运行并给出提示。`pnpm verify --local` 全部在本机运行。

其他命令用 `scripts/remote.mjs` 运行：

| 命令 | 用途 |
| --- | --- |
| `node scripts/remote.mjs run <命令>` | 在构建机运行命令，输出与退出码传回本机 |
| `node scripts/remote.mjs run --or-here <命令>` | 同上；没有构建机或无法连接时在本机运行 |
| `node scripts/remote.mjs run --desktop <命令>` | 在构建机已登录的桌面会话中运行命令 |
| `node scripts/remote.mjs fetch <文件> [目标]` | 把构建机检出目录中的文件复制到本机 |

`cargo test` 默认在桌面会话中运行，`--no-desktop` 改为在 SSH 会话中运行。按 Ctrl+C 时，构建机上的命令一并停止。

以下示例在构建机上完成发布构建，再取回程序：

```powershell
node scripts/remote.mjs run node scripts/build.mjs
node scripts/remote.mjs fetch target/release/argus.exe target/remote/argus.exe
```

本机的 `ARGUS_*` 与 `RUST_*` 环境变量随命令传给构建机。脚本排除签名密钥（`ARGUS_SIGNING_*` 和 `ARGUS_PQ_SIGNING_*`）、实验环境配置（`ARGUS_LAB_*`）和官网私有策略（`ARGUS_EDGE_POLICY`）。

## 本机与构建机的分工

下表列出各项工作适合的位置：

| 工作 | 位置 | 原因 |
| --- | --- | --- |
| Clippy、Rust 测试 | 构建机 | 编译时间长，结果与机器无关 |
| 发布构建、快速构建 | 构建机或本机 | 程序可复制到本机运行 |
| 开发构建 | 本机 | 运行时从源码目录读取着色器，仅能在编译它的机器上运行 |
| 界面步骤、截图与对照 | 本机 | 需要真实的显示器、显卡与系统界面 |
| 性能测量 | 本机 | 虚拟机的调度与软件渲染会改变结果 |
| 真实硬件的传感器与驱动 | 本机 | 虚拟机没有对应的硬件 |

构建机上的测试以管理员身份运行，与 CI 相同。验证普通权限下的行为时，在本机运行对应的测试。

## 同步方式

每次运行前，脚本把工作区制成一个 Git 提交并推送到构建机，其中包括未提交与未跟踪的文件，不包括被忽略的文件。本机的分支、暂存区与工作区不变。首次推送包含完整的提交历史，之后只传送改动。

构建机只改写内容有变化的文件，Cargo 据此只重新编译受影响的部分。构建机的 `HEAD` 指向本机当前的提交，因此版本号与本机构建一致。

构建机同一时间只运行一项命令，后到的命令等待前一项完成。各工作树共用构建机的同一个检出目录与 `target/`，交替使用时会重新编译有差异的部分。

`Cargo.lock` 中新增的依赖由本机补传，本机没有的依赖由构建机自行下载。

## 清理磁盘

可用空间低于 15 GiB 时，运行命令会给出提示。以下命令按[构建缓存的规则](build.md#回收旧缓存)预览构建机上可回收的内容，加 `--apply` 执行：

```powershell
node scripts/remote.mjs run node scripts/build-cache.mjs --profile check
```

停用构建机时，删除 `builder` 配置与构建机上的 `root` 目录。
