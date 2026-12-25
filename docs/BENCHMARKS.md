# TxtLens 基准方法

目的：用可复现的样本和命令记录真实数字。没有实测的数字一律写「待基准填入」，不写估计值。

## 样本生成

`scripts/gen_big_log.py` 流式生成日志样本（不占大内存），同一种子内容可复现。
样本包含时间戳行、中文行（默认每 7 行）、ERROR 行（默认每 97 行）、
超长行（默认每 5000 行一行约 20000 字符，模拟压缩成一行的 JSON）。

```bash
# 小样本（冒烟验证脚本本身）
python3 scripts/gen_big_log.py --size-mb 5 --out /tmp/txtlens-5mb.log

# 正式样本
python3 scripts/gen_big_log.py --size-mb 200 --out /tmp/txtlens-200mb.log
python3 scripts/gen_big_log.py --size-mb 1024 --out /tmp/txtlens-1gb.log

# GBK 编码样本（测中文编码探测与解码）
python3 scripts/gen_big_log.py --size-mb 200 --out /tmp/txtlens-200mb-gbk.log --encoding gbk
```

常用参数：`--seed`（默认 42）、`--error-every`、`--chinese-every`、
`--long-line-every`、`--long-line-chars`（设为 0 可关闭对应行型）。

## 计时命令

CLI 形态按 `docs/PLAN.md`：`txtlens-cli info/head/tail/search <file> [args]`。
基准只测两项：

- `info <file>`：打开 + 建行索引 + 报告大小/编码/行数（代表「打开」成本）
- `search <file> ERROR`：字面量搜索（代表「查找」成本）

用 `scripts/bench.py` 计时，输出可直接贴进 README 的 Markdown 表格：

```bash
cargo build --release
python3 scripts/bench.py /tmp/txtlens-200mb.log
# CLI 路径非默认位置时：
python3 scripts/bench.py /tmp/txtlens-200mb.log --cli path/to/txtlens-cli --runs 5
# 或用环境变量：
TXTLENS_CLI=path/to/txtlens-cli python3 scripts/bench.py /tmp/txtlens-200mb.log
```

CLI 不存在时脚本明确报错并以退出码 2 结束，不输出任何计时结果；
样本文件不存在时同样报错并给出生成命令。

## 记录规范

每次记录必须写清以下上下文，缺一项数字就没有可比性：

- 机器：CPU、内存、磁盘类型（SSD/HDD）、操作系统
- 构建：`cargo build --release` 的 commit/日期，debug 构建数字不得入表
- 样本：大小、编码、生成参数（种子、行型密度）
- 缓存状态：冷缓存（重启后或清缓存的首次运行）与热缓存分开记录；
  `bench.py` 每项默认跑 3 次取中位数，属于热缓存口径，冷缓存需单独跑 `--runs 1` 并注明
- 关键词与命中数：search 必须记录关键词和 CLI 报告的命中数

## 记录表模板

| 日期 | 样本 | 操作 | 中位数 (ms) | 最快 (ms) | 命中/行数 | 机器 | 构建 | 缓存 |
|---|---|---|---:|---:|---|---|---|---|
| 2026-12-24 | 200 MiB UTF-8 | info | 89.7 | 76.7 | 1,969,942 行 | Linux 虚拟机 | release | 热 |
| 2026-12-24 | 200 MiB UTF-8 | search ERROR | 77.3 | 77.0 | 输出前 100 条命中 | Linux 虚拟机 | release | 热 |
| 待填 | 1 GiB UTF-8 | info | 待基准填入 | 待基准填入 | 待填 | 待填 | 待填 | 热 |
| 待填 | 1 GiB UTF-8 | search ERROR | 待基准填入 | 待基准填入 | 待填 | 待填 | 待填 | 热 |
| 待填 | 200 MiB GBK | info | 待基准填入 | 待基准填入 | 待填 | 待填 | 待填 | 热 |

## 对比口径（可选，发布演示用）

与系统记事本、Notepad-- 对比时，只记录可观察事实：同一文件、同一机器上
「从双击到首屏可读」的时间、是否无响应、内存占用峰值。不估算、不挑样本；
对方打不开就如实写打不开及等待时长。

## 0.2.2 渲染性能（2026-12-25）

样本：`gen_big_log.py --size-mb 40`（40.00 MiB、394,105 行、UTF-8、含每 5000 行一条约 20000 字符超长行），Linux 虚拟机 release 热缓存：

| 操作 | 中位数 (ms) |
|---|---:|
| info（打开+索引） | 13.8 |
| search ERROR | 16.0 |

打开本身不慢，真机卡顿在每帧渲染：优化前每帧对约 40 可见行全量解码+布局，
超长行整行布局（20000 字符），且光标闪烁每 500ms 全窗重绘。
优化后：可见行布局缓存（LRU 512），滚动命中缓存时每帧布局行数 = 新进入视口行数
（匀速滚动约 1~3 行/帧，静止/闪烁重绘 0 行）；超长行只布局 1200 字符窗口片段。
布局行数由 `layout_count` 计数器与单元测试（缓存淘汰、窗口截断）锁定。
