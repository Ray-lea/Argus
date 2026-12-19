# argus-app 的代理须知

沿用仓库根目录的规则。模块职责与采样/任务机制见 `docs/architecture/host.md`；本文件只列本 crate 的约束与排查要点。

- 跨平台门控（`pnpm check:portable`）：命令编排（`src/commands.rs`）、宿主端口特征（`src/ports.rs`）、设置与偏好及采样控制类型保持平台无关；Win32 实现加 `#[cfg(windows)]`，不在非 Windows 目标上返回模拟成功。
- 从管理员进程以普通权限启动程序只经 `argus_app::tasks`（经桌面外壳继承标准令牌并重建环境）：`CreateRestrictedToken(LUA_TOKEN)` 过滤令牌仍属提升会话（`QueryDosDevice` 拒绝访问、网络驱动器不同），仅作无外壳时的回退。
- 管理员、其他用户、`SYSTEM`、`TrustedInstaller` 及“开启全部特权”启动绝不经后台 `ArgusPrivileged` 服务执行；工作线程模拟 `SYSTEM` 用 `ImpersonationScope`，调用 `CreateProcessWithTokenW` 前须先 `revert_now`；`RUNNING` 互斥仅串行化提权或多身份任务，普通权限启动不占锁。
- 排查令牌来源：日志同时出现 `standard user (elevated split token)`（或 `(no split token)`）与 `paths.device_mapping` 拒绝访问，说明运行在过滤令牌下；经外壳启动的实例记为 `standard user (limited split token)`。
- 加速代理预设只在 `src/config.rs` 的 `PROXY_PRESETS` 定义；新增代理前用真实 Release 文件实测返回内容与直连逐字节一致。
