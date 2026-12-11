# 按需内存清理后端

`argus_core::memory_cleanup` 提供显式调用的系统级内存维护接口，返回结构化结果与前后观测。本模块不提供界面、自动策略或服务请求，也不改变既有服务授权与 IPC 协议。

## 操作与结果

`execute(CleanupOperation)` 支持工作集修剪（`WorkingSets`）、低优先级待机页清理（`LowPriorityStandby`）及按顺序执行两项（`Both`）。底层分别使用 `SystemMemoryListInformation` 的 `MemoryEmptyWorkingSets` 与 `MemoryPurgeLowPriorityStandbyList` 命令，不接受任意信息类、缓冲区或路径。

返回 `CleanupReport`，包含请求范围、总状态、每项状态、耗时与可选的前后内存观测。总状态保留第一项失败，逐项状态用于识别部分成功；Windows 成功状态不表示回收量非零或性能改善。观测包含可用内存、系统提交量、待机与空闲页，查询失败保持未知。`observe()` 为只读接口。

## 权限与执行边界

调用使用当前进程已有权限，不提权、不启动服务、不加载驱动。原生操作在临时线程令牌中启用 `SeProfileSingleProcessPrivilege`，离开作用域即撤销模拟；已有线程模拟令牌时拒绝操作，避免覆盖调用方的安全上下文。撤销模拟失败时终止进程，避免线程池继续携带错误令牌。

同一进程内共享非阻塞执行锁及 30 秒冷却期，进入执行阶段后的原生失败也计入冷却。已有线程模拟令牌等执行前检查拒绝不读取观测、不执行维护，也不启动冷却。该限制不是跨进程的系统全局限制，外部调用者不能据此假设其他程序也被限制。Windows 调用没有取消保证，调用方应安排独立工作线程，不在界面或采样线程同步执行。非 Windows 返回 `Unsupported`，不模拟成功。

工作集修剪仅改变页面驻留，不解除应用的提交承诺、不修复泄漏；再次访问页面可能引起缺页、读盘和停顿。待机页本已可被系统回收，清理可能只改变页面列表分布。前后数值受到其他系统活动影响，不等于精确回收量。

## 验证入口

`cargo run -p argus-core --example memory_cleanup` 默认只读取观测。带 `working-sets`、`low-priority-standby` 或 `both` 参数时执行相应操作，须在一次性实验环境中设置 `ARGUS_DISPOSABLE_MACHINE=1` 并已有相应 Windows 权限；该环境变量本身不授予权限。失败输出结构化结果并返回非零退出码。
