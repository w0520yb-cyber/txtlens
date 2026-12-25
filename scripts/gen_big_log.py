#!/usr/bin/env python3
"""生成 TxtLens 基准用的大日志样本（流式写入，不把整个文件放进内存）。

用法示例：
    python3 scripts/gen_big_log.py --size-mb 5 --out /tmp/txtlens-5mb.log
    python3 scripts/gen_big_log.py --size-mb 200 --out /tmp/txtlens-200mb.log --encoding gbk

样本包含：时间戳行、中文行、ERROR 行、偶发超长行（模拟一行 JSON 日志）。
同一 --seed 生成内容可复现，方便基准对比。
"""

from __future__ import annotations

import argparse
import sys
from datetime import datetime, timedelta
from pathlib import Path

MODULES = ["order", "payment", "inventory", "auth", "report", "sync", "cache", "api"]
MESSAGES = [
    "request handled",
    "cache lookup finished",
    "database query completed",
    "task scheduled",
    "connection pool stats collected",
    "file export chunk written",
]
CHINESE_MESSAGES = [
    "订单状态已更新，等待仓库确认",
    "对账批次处理完成，差异已标记",
    "用户登录成功，权限校验通过",
    "报表生成完成，文件已写入输出目录",
    "库存数量不足，已触发补货提醒",
]
ERROR_MESSAGES = [
    "database connection timeout after 3000ms",
    "upstream service returned 502",
    "failed to parse payload: unexpected token",
    "deadlock detected, transaction rolled back",
]


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="生成 TxtLens 大日志基准样本")
    parser.add_argument("--size-mb", type=float, default=200.0,
                        help="目标大小（MiB），默认 200")
    parser.add_argument("--out", type=Path, required=True,
                        help="输出文件路径")
    parser.add_argument("--seed", type=int, default=42,
                        help="确定性种子，默认 42（同种子内容可复现）")
    parser.add_argument("--encoding", choices=["utf-8", "gbk"], default="utf-8",
                        help="输出编码，默认 utf-8；gbk 用于测中文编码探测")
    parser.add_argument("--error-every", type=int, default=97,
                        help="每 N 行出现一行 ERROR，默认 97；0 表示不生成")
    parser.add_argument("--chinese-every", type=int, default=7,
                        help="每 N 行出现一行中文，默认 7；0 表示不生成")
    parser.add_argument("--long-line-every", type=int, default=5000,
                        help="每 N 行出现一行超长行，默认 5000；0 表示不生成")
    parser.add_argument("--long-line-chars", type=int, default=20000,
                        help="超长行的字符数，默认 20000")
    args = parser.parse_args(argv)
    if args.size_mb <= 0:
        parser.error("--size-mb 必须大于 0")
    if args.long_line_chars < 100:
        parser.error("--long-line-chars 至少 100")
    return args


class Lcg:
    """小号确定性伪随机，避免为每行调用 random 的开销与状态。"""

    def __init__(self, seed: int) -> None:
        self.state = (seed * 2654435761 + 1) & 0xFFFFFFFF

    def next(self, bound: int) -> int:
        self.state = (self.state * 1664525 + 1013904223) & 0xFFFFFFFF
        return self.state % bound


def make_line(index: int, base_time: datetime, rng: Lcg, args: argparse.Namespace) -> str:
    timestamp = (base_time + timedelta(milliseconds=index * 37)).strftime(
        "%Y-%m-%d %H:%M:%S.%f"
    )[:-3]
    module = MODULES[rng.next(len(MODULES))]
    request_id = f"{(index * 2654435761 + args.seed) & 0xFFFFFFFF:08x}"

    if args.long_line_every and index > 0 and index % args.long_line_every == 0:
        # 模拟压缩成一行的 JSON：无换行、超长，是行索引与渲染的压力点。
        payload = ",".join(
            f'"item_{i}":"value_{i}_{request_id}"'
            for i in range(args.long_line_chars // 32)
        )
        return (
            f"{timestamp} INFO  [{module}] req={request_id} "
            f'payload={{"items":{{{payload}}}}}\n'
        )
    if args.error_every and index % args.error_every == 0 and index > 0:
        message = ERROR_MESSAGES[rng.next(len(ERROR_MESSAGES))]
        return f"{timestamp} ERROR [{module}] req={request_id} {message}\n"
    if args.chinese_every and index % args.chinese_every == 0 and index > 0:
        message = CHINESE_MESSAGES[rng.next(len(CHINESE_MESSAGES))]
        return f"{timestamp} INFO  [{module}] req={request_id} {message}\n"
    message = MESSAGES[rng.next(len(MESSAGES))]
    elapsed = rng.next(900) + 1
    return (
        f"{timestamp} INFO  [{module}] req={request_id} "
        f"{message} elapsed_ms={elapsed} user_id={100000 + rng.next(900000)}\n"
    )


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    target_bytes = int(args.size_mb * 1024 * 1024)
    rng = Lcg(args.seed)
    base_time = datetime(2026, 12, 24, 0, 0, 0)

    args.out.parent.mkdir(parents=True, exist_ok=True)
    written = 0
    lines = 0
    # 流式写入：一次只构造一行，内存占用与文件大小无关。
    with args.out.open("wb", buffering=1024 * 1024) as fh:
        while written < target_bytes:
            encoded = make_line(lines, base_time, rng, args).encode(
                args.encoding, errors="replace"
            )
            fh.write(encoded)
            written += len(encoded)
            lines += 1

    print(
        f"generated {args.out}: {written} bytes "
        f"({written / 1024 / 1024:.2f} MiB), {lines} lines, encoding={args.encoding}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
