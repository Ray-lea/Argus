# argus-app 的代理须知

沿用仓库根目录的规则。模块职责见 `docs/architecture/host.md`。

- 本 crate 在非 Windows 目标上同样参与编译检查（`pnpm check:portable`，`pnpm verify` 与 CI 都运行它）：跨平台命令编排（`src/commands.rs`）、宿主端口特征（`src/ports.rs` 的 `ShellPort`、`PrivilegeRouter`、`GraphicsPort`）、设置与偏好（`src/settings.rs`、`src/settings/{graphics,monitors,store}.rs`、`src/preferences.rs`）及采样控制类型（`src/sampler.rs`）保持平台无关，Win32 实现加 `#[cfg(windows)]`，不在非 Windows 目标上返回模拟成功。
- 从管理员权限的进程以普通权限启动程序，经 `argus_app::tasks`：辅助进程作为桌面外壳的子进程创建，继承账户原有的标准令牌，创建时传入按外壳账户令牌生成的环境块（不传创建者的环境，它可能属于另一账户），辅助进程启动后仍自行重建环境变量。`CreateRestrictedToken(LUA_TOKEN)` 过滤出的令牌仍属于提升的登录会话，`QueryDosDevice` 会拒绝访问、网络驱动器也不同，只作没有外壳时的回退。
- `src/tasks/` 拆分为 `options.rs`、`tokens.rs`、`credentials.rs`、`command_line.rs` 与 `uac_pipe.rs`。凭据以按值传递的 `SecretString`（`options.rs`，析构清零、`Debug` 脱敏）和宽字符 `WideSecret`（`credentials.rs`）保存；管理员、其他用户、`SYSTEM`、`TrustedInstaller` 及“开启全部特权”启动绝不经后台 `ArgusPrivileged` 服务执行，标准权限宿主通过一次性 `--argus-run-task-elevated` UAC 助手与校验客户端 PID 的单实例命名管道（`uac_pipe.rs`）传递请求；工作线程模拟 `SYSTEM` 使用 `ImpersonationScope`（`tokens.rs`），调用 Secondary Logon（`CreateProcessWithTokenW`）前须先 `revert_now`；`RUNNING` 互斥只串行化提权或多身份任务（`launch_with` 与 `launch(..., true)`），普通权限启动不占锁。
- 排查时：日志里 `standard user (elevated split token)` 或 `(no split token)` 与各盘符的 `paths.device_mapping` 拒绝访问同时出现，说明该实例运行在过滤令牌下；经外壳启动的实例记为 `standard user (limited split token)`，没有这些警告。
- `Sampler`（`src/sampler.rs`）在窗口隐藏或最小化时向采集器同步 `set_background`，定期触发 `history::sweep_index_cache` 与 `services::sweep_caches`，并经 `WatchSlot`（配合 `PauseHistory` / `ResumeWatch` 与 `HistoryLocation` 读写锁）串行化进程观察命令与历史目录暂停或迁移，防止过期命令重新打开旧目录。
- 加速代理预设只在 `src/config.rs` 的 `PROXY_PRESETS` 定义，更新器与设置页共用；加入新的代理前，用真实的 Release 文件实测它返回的内容与直连逐字节一致。
