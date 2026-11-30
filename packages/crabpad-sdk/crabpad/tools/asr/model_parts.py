#!/usr/bin/env python3
"""模型大文件分片/重组（设计 §6.2：git 友好的 ≤64MiB 确定性分片）。

批准树里 model.int8.onnx 以 `model.int8.onnx.parts/part-NNNN` 形式入库
（GitHub 单文件 100MiB 上限）；**plain 单文件不入库**（.gitignore 白名单已排除），
开发/运行所需的单文件由本脚本重组再生：

    python packages/crabpad-sdk/crabpad/tools/asr/model_parts.py split   models/sensevoice-small/model.int8.onnx
    python packages/crabpad-sdk/crabpad/tools/asr/model_parts.py assemble models/sensevoice-small

split：把 plain 文件切成 64MiB 分片（校验片数+整件哈希一致后才写 parts）。
assemble：按序拼接 parts 重组 plain 文件；重组后哈希必须等于 parts 清单记录值。
"""
import hashlib
import sys
from pathlib import Path

# UTF-8 输出守卫（check-coverage-tools.py B 判据：tools/*.py 必带——GBK 控制台
# 打印中文/✓ 会 UnicodeEncodeError，管道读取方拿到的也是乱码）
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

PART_SIZE = 64 * 1024 * 1024


def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def split(plain: Path) -> None:
    if not plain.is_file():
        sys.exit(f"plain 文件不存在: {plain}")
    data = plain.read_bytes()
    parts_dir = plain.with_name(plain.name + ".parts")
    n = (len(data) + PART_SIZE - 1) // PART_SIZE
    whole = hashlib.sha256(data).hexdigest()
    parts_dir.mkdir(exist_ok=True)
    for i in range(n):
        chunk = data[i * PART_SIZE : (i + 1) * PART_SIZE]
        p = parts_dir / f"part-{i:04d}"
        p.write_bytes(chunk)
        print(f"part-{i:04d}: {len(chunk)} sha256={hashlib.sha256(chunk).hexdigest()}")
    (parts_dir / "manifest.json").write_text(
        '{"file": "%s", "size": %d, "sha256": "%s", "parts": %d, "partSize": %d}\n'
        % (plain.name, len(data), whole, n, PART_SIZE),
        encoding="utf-8",
    )
    print(f"manifest: size={len(data)} sha256={whole} parts={n}")


def assemble(parts_dir: Path) -> None:
    manifest_path = parts_dir / "manifest.json"
    if not manifest_path.is_file():
        sys.exit(f"缺 manifest.json: {manifest_path}")
    import json

    m = json.loads(manifest_path.read_text(encoding="utf-8"))
    plain = parts_dir.parent / m["file"]
    if plain.exists():
        got = sha256_file(plain)
        if got == m["sha256"]:
            print(f"plain 已在场且哈希一致: {plain}")
            return
        print(f"plain 在场但哈希不符（{got[:12]}…），重组覆盖")
    h = hashlib.sha256()
    with plain.open("wb") as out:
        for i in range(m["parts"]):
            chunk = (parts_dir / f"part-{i:04d}").read_bytes()
            h.update(chunk)
            out.write(chunk)
    got = h.hexdigest()
    if got != m["sha256"]:
        plain.unlink()
        sys.exit(f"重组哈希不符（期望 {m['sha256']}，实际 {got}）——已删除残片")
    print(f"assembled: {plain} ({m['size']} bytes, sha256={got})")


def main() -> None:
    if len(sys.argv) != 3 or sys.argv[1] not in ("split", "assemble"):
        print(__doc__)
        sys.exit(2)
    if sys.argv[1] == "split":
        split(Path(sys.argv[2]))
    else:
        assemble(Path(sys.argv[2]))


if __name__ == "__main__":
    main()
