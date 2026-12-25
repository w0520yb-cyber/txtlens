# TxtLens 实施计划（里程碑 1）

流程：规格 -> 计划 -> 子agent并行实现（TDD）-> 规格审查 -> 质量审查 -> 负责人独立验证。

## 任务 A：核心引擎（子agent A，独占 crates/txtlens-core/**）

- A1 mmap 打开 + 编码探测（BOM/UTF-8/GB18030/UTF-16 启发式）
- A2 行索引（后台/分块扫描均可，第一版可同步建索引但 API 预留进度）
- A3 按行取文本、字面量搜索
- A4 piece table 编辑 + 另存为（流式写出）
- A5 CLI 示例或 bin：info/head/tail/search
- 验证：cargo test -p txtlens-core；cargo clippy -p txtlens-core -- -D warnings

## 任务 B：GUI 骨架（子agent B，独占 crates/txtlens-app/**）

- B1 egui/eframe 窗口，极简布局：文本区+行号+状态栏+查找框
- B2 虚拟滚动：只渲染可见行，数据来自 txtlens-core 公开 API
- B3 打开文件（命令行参数/拖放二选一先做参数）
- 验证：cargo check -p txtlens-app；环境缺系统库时报告原文

## 任务 C：测试数据、基准与文档（子agent C，独占 docs/**、scripts/**、README.md）

- C1 大日志生成脚本（可调大小，含中文行、ERROR 行、超长行）
- C2 基准脚本：计时 info/search，输出可贴进 README 的表格
- C3 README 草稿：定位、与记事本/Notepad-- 对比、构建方法、路线图；不编造未测数字
- 验证：脚本实际运行一遍（小尺寸），贴出输出

## 接口契约（A/B 共同遵守，改动须经负责人）

txtlens-core 公开 API 至少包含：
- `Document::open(path) -> Result<Document>`
- `doc.line_count() -> usize`，`doc.file_size() -> u64`，`doc.encoding_name() -> &str`
- `doc.line_text(line: usize) -> Option<String>`（0 基）
- `doc.search(needle: &str, limit: usize) -> Vec<SearchHit>`，SearchHit 含 line、byte_offset
- 编辑：`doc.insert(byte_pos, text)`、`doc.delete(range)`、`doc.save_as(path)`（API 细节 A 可微调，但须在报告中写明最终签名，B 以 A 报告为准做适配——B 先用占位数据层隔离）

## 集成与审查（负责人）

1. 规格审查：逐条对照 SPEC 里程碑 1 验收清单。
2. 质量审查：cargo fmt --check、clippy、测试是否被削弱、是否整份读入内存。
3. 独立验证：亲自跑测试与基准（至少 200MB 样本），记录真实数字。
4. 向发起人汇报：已验证结果、未验证项、下一里程碑、需要拍板的事项。
