# 工作流的代理须知

沿用仓库根目录的规则。触发方式与发布流程见 `docs/development/release.md`。

- 不要给 CI 加 push 触发的检查。定时工作流只保留 `workflows/nightly.yml` 一个，定期检查加进它（nightly 仅指每晚运行，不指 Rust 的 nightly 工具链）。
- Rust 的版本固定在根目录 `.rust-version`，各工作流从该文件读取，不写 `stable`；升级步骤见 `docs/development/release.md#升级-rust`。发布配置的程序经 `scripts/build.mjs` 构建（它指定 `link.exe`），步骤中不直接运行 `cargo build --release`。
- nightly 运行器为管理员、关闭 UAC 的一次性环境（`ARGUS_DISPOSABLE_MACHINE=1` 门禁见 `docs/development/environment.md`），安装程序、特权服务与实机测试在此运行。新增 `#[ignore]` 实机测试须在 `scripts/lib/live-tests.mjs` 登记完整路径（仅作子进程调用的不登记），移动模块后同步更新。
- nightly 的 x64 开发构建、窗口探针与实机测试程序只在 `programs` 任务编译一次，`live` 与 `ui` 任务下载使用，不安装 Rust。检查需要新的程序时，加进该任务的制品。
- nightly 失败时先查看制品（保留 7 天）中的 `report.json`、`summary.json` 与日志，再改脚本。
- `workflows/check.yml` 把 `pnpm check` 拆成了并行任务（`audit`、`lint`、`clippy`、`test`）中的独立步骤，改动任一边须同步另一边。只改文档、官网或 issue 表单的拉取请求跳过 `clippy` 与 `test`，规则在 `scripts/lib/ci-scope.mjs`；Rust 代码或测试新读取这些位置的文件时，在其中登记。`lint` 任务不下载 crate 源码：脚本测试不能依赖它们。
- 工作流中的 action 固定到提交 SHA 并在行尾注版本号；升级用 `gh api repos/<owner>/<repo>/git/ref/tags/<tag>` 解析（附注标签需再解一层），不改回版本标签。
- rust-cache 步骤都写 `shared-key` 与 `save-if: ${{ github.ref == 'refs/heads/main' }}`，不用 `cache-on-failure: true`，改在编译成功后写 `CACHE_ON_FAILURE=true`（原因见 `docs/development/release.md#构建缓存`）。新增任务先复用现有的键，不另占 10 GB 额度。
- 调用带 `/` 参数的 Windows 程序（如 NSIS `/S`、`/D=…`）的步骤须写 `shell: pwsh`。
- Windows 运行器为英文系统、默认 1024×768：测试不断言具体文案，也不请求更大真实窗口（nightly 界面检查先用 `Set-DisplayResolution` 调至 1920×1080）。运行器上 WGC 捕获测试窗口返回 `E_INVALIDARG`，静态截图改用 `PrintWindow` 并跳过录制；`windows-2022` 上 EcoQoS 查询/设置返回参数错误只记事件不中止。
- 运行器使用软件渲染（WARP），滚动后表格有不超过 2 的色差，nightly 步骤文件以 `--parity-tolerance 2` 运行。
- 工作流中的 `cargo test` 带 `--no-fail-fast`，一次运行列出全部失败的测试程序。本地不带该参数时在首个失败的测试程序处停止，须看到整个命令通过，才算验证过其余测试。
- 发布工作流在 “Publish release” 之前失败时，经用户同意可修复后覆盖该标签重发，覆盖前用 `gh release view <标签>` 确认未发布；已发布标签不得移动或删除，也不得为此强推 `main`。
