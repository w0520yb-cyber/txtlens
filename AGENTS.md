# TxtLens 项目规则（给所有 agent）

定位：像记事本一样简单，但大文件秒开、能搜、能改。规格见 docs/SPEC.md，计划见 docs/PLAN.md。

GUI：`crates/txtlens-gpui` 为正式版（0.4.0 起，Windows 安装包来源）；
`crates/txtlens-app`（egui）为 legacy，macOS/Linux 在 GPUI 真机验证前继续用它。
新功能优先加 GPUI 版，egui 版只做必要修复。

## 命令

- 测试：cargo test --workspace
- 检查：cargo clippy --workspace -- -D warnings
- 格式：cargo fmt --all

## 硬规则

- 禁止把整个文件读成一个 String 或 Vec 全量解码；大文件路径必须 mmap/分块。
- 跨平台：Windows 先行，macOS/Linux 必须能编译；核心 crate 禁止平台专有代码，路径/换行/编码处理不得假设 Windows。注意 Windows 下 mmap 文件保存替换需先解除映射。
- 只改自己任务独占的目录；接口契约变更先报告负责人。
- 先写失败测试再实现（TDD），不许削弱断言让测试变绿。
- 不做规格非目标：插件、项目树、设置中心。（多标签 0.1.9、SQL 语法高亮 0.2.1、最近文件/查找替换/日志尾随/设置持久化/可自定义快捷键 0.3.0 应发起人要求加入；高亮只扫可见行。）
- 不发布、不推送远程、不删除用户文件、不安装与任务无关的软件。
- 报告格式：完成什么 / 改了哪些文件 / 跑了什么命令及结果 / 下一步 / 风险与阻塞。没验证的写“未验证”，不许谎报。
