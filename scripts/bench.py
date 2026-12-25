#!/usr/bin/env python3
"""对 txtlens-cli 的 info / search 计时，输出 Markdown 表格。

用法示例：
    python3 scripts/bench.py /tmp/txtlens-200mb.log
    python3 scripts/bench.py /tmp/txtlens-200mb.log --cli target/release/txtlens-cli --needle ERROR --runs 3
    TXTLENS_CLI=target/release/txtlens-cli python3 scripts/bench.py /tmp/txtlens-200mb.log

CLI 形态（按 docs/PLAN.md）：txtlens-cli info <file> / txtlens-cli search <file> <needle>
CLI 不存在时明确报错并以退出码 2 结束，不输出任何假装的计时结果。
"""

from __future__ import annotations

import argparse
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

DEFAULT_CLI = "target/release/txtlens-cli"


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="计时 txtlens-cli 的 info 与 search")
    parser.add_argument("file", type=Path, help="要测的样本文件")
    parser.add_argument(
        "--cli",
        default=os.environ.get("TXTLENS_CLI", DEFAULT_CLI),
        help=f"txtlens-cli 路径（默认环境变量 TXTLENS_CLI 或 {DEFAULT_CLI}）",
    )
    parser.add_argument("--needle", default="ERROR", help="search 的关键词，默认 ERROR")
    parser.add_argument("--runs", type=int, default=3, help="每项重复次数，默认 3，取中位数")
    args = parser.parse_args(argv)
    if args.runs < 1:
        parser.error("--runs 至少为 1")
    return args


def resolve_cli(raw: str) -> Path | None:
    path = Path(raw)
    if path.is_file() and os.access(path, os.X_OK):
        return path
    # 允许只给命令名、走 PATH 查找的情况。
    for entry in os.environ.get("PATH", "").split(os.pathsep):
        candidate = Path(entry) / raw
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    return None


def run_timed(command: list[str], runs: int) -> tuple[list[float], subprocess.CompletedProcess[str]]:
    times_ms: list[float] = []
    last: subprocess.CompletedProcess[str] | None = None
    for _ in range(runs):
        start = time.perf_counter()
        last = subprocess.run(command, capture_output=True, text=True)
        times_ms.append((time.perf_counter() - start) * 1000)
    assert last is not None
    return times_ms, last


def summarize(result: subprocess.CompletedProcess[str]) -> str:
    output = (result.stdout or result.stderr or "").strip()
    if not output:
        return "（无输出）"
    first_line = output.splitlines()[0].strip()
    line_count = len(output.splitlines())
    suffix = f"（共 {line_count} 行输出）" if line_count > 1 else ""
    return (first_line[:80] + suffix).replace("|", "\\|")


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)

    if not args.file.is_file():
        print(f"错误：样本文件不存在：{args.file}", file=sys.stderr)
        print(
            "先生成样本：python3 scripts/gen_big_log.py --size-mb 200 "
            f"--out {args.file}",
            file=sys.stderr,
        )
        return 2

    cli = resolve_cli(args.cli)
    if cli is None:
        print(f"错误：找不到可执行的 txtlens-cli：{args.cli}", file=sys.stderr)
        print("CLI 尚未构建或路径不对，未运行任何基准。", file=sys.stderr)
        print("构建后重试（路径按实际产物调整）：", file=sys.stderr)
        print("  cargo build --release", file=sys.stderr)
        print(
            f"  python3 scripts/bench.py {args.file} --cli target/release/txtlens-cli",
            file=sys.stderr,
        )
        return 2

    size_mb = args.file.stat().st_size / 1024 / 1024
    operations = [
        ("info（打开+索引+统计）", [str(cli), "info", str(args.file)]),
        (f"search（关键词 {args.needle!r}）", [str(cli), "search", str(args.file), args.needle]),
    ]

    print(f"样本：`{args.file}`（{size_mb:.2f} MiB），CLI：`{cli}`，每项跑 {args.runs} 次取中位数")
    print()
    print("| 操作 | 中位数 (ms) | 最快 (ms) | 退出码 | 输出摘要 |")
    print("|---|---:|---:|---:|---|")

    exit_code = 0
    for label, command in operations:
        times_ms, result = run_timed(command, args.runs)
        if result.returncode != 0:
            exit_code = 1
        print(
            f"| {label} | {statistics.median(times_ms):.1f} | {min(times_ms):.1f} "
            f"| {result.returncode} | {summarize(result)} |"
        )
    if exit_code:
        print()
        print("注意：有命令非零退出，上表计时不可作为性能结论，先修 CLI 再测。", file=sys.stderr)
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
