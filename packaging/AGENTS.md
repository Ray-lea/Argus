# 安装程序的代理须知

沿用仓库根目录的规则（含禁止在开发机运行打包安装程序、Git Bash 参数改写处理）。

- 安装与卸载验证靠 `release.yml` 静默测试和虚拟机实测；卸载钩子的分支逻辑可用 NSIS `makensis` 编一个替换了服务注册表项和 Program Files 路径的测试包验证，产物只写临时目录。
- 安装程序钩子（`windows/installer-hooks.nsh`）读不到 JSON 目录：提示文字在各语言 `locales/<语言标签>/installer.json` 中维护，打包时生成 NSIS `LangString`，钩子通过 `ARGUS_TEXT` 宏引用文案键。
