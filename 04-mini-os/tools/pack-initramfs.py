#!/usr/bin/env python3
"""Pack a staging directory into a Linux initramfs (newc cpio + gzip)."""

import gzip
import os
import stat
import sys
from pathlib import Path


def pad4(n: int) -> int:
    return (4 - (n % 4)) % 4


def cpio_newc_entry(
    ino: int,
    mode: int,
    filesize: int,
    name: str,
    data: bytes = b"",
    rdevmajor: int = 0,
    rdevminor: int = 0,
) -> bytes:
    name_bytes = name.encode("utf-8") + b"\x00"
    header = (
        f"070701"
        f"{ino:08x}"
        f"{mode:08x}"
        f"{0:08x}"  # uid
        f"{0:08x}"  # gid
        f"{1:08x}"  # nlink
        f"{0:08x}"  # mtime
        f"{filesize:08x}"
        f"{0:08x}"  # devmajor
        f"{0:08x}"  # devminor
        f"{rdevmajor:08x}"
        f"{rdevminor:08x}"
        f"{len(name_bytes):08x}"
        f"{0:08x}"  # check
    ).encode("ascii")

    out = bytearray(header + name_bytes)
    out.extend(b"\x00" * pad4(len(out)))
    if data:
        out.extend(data)
        out.extend(b"\x00" * pad4(len(data)))
    return bytes(out)


def main() -> int:
    if len(sys.argv) != 3:
        print("Usage: pack-initramfs.py <staging_dir> <output_cpio_gz>", file=sys.stderr)
        return 1

    staging = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve()
    output.parent.mkdir(parents=True, exist_ok=True)

    buf = bytearray()
    ino = 1

    # Essential device nodes so PID 1 always has valid stdin/stdout/stderr on any kernel
    buf.extend(cpio_newc_entry(ino, stat.S_IFDIR | 0o755, 0, "dev")); ino += 1
    buf.extend(cpio_newc_entry(ino, stat.S_IFCHR | 0o600, 0, "dev/console", rdevmajor=5, rdevminor=1)); ino += 1
    buf.extend(cpio_newc_entry(ino, stat.S_IFCHR | 0o666, 0, "dev/null", rdevmajor=1, rdevminor=3)); ino += 1
    buf.extend(cpio_newc_entry(ino, stat.S_IFCHR | 0o620, 0, "dev/tty0", rdevmajor=4, rdevminor=0)); ino += 1

    for root, dirs, files in os.walk(staging):
        dirs.sort()
        files.sort()
        rel_root = Path(root).relative_to(staging)

        # Symlink ke folder muncul di `dirs`; perlakukan sebagai symlink, bukan folder.
        links = [d for d in dirs if (Path(root) / d).is_symlink()]
        dirs[:] = [d for d in dirs if d not in links]

        for d in dirs:
            rel_path = (rel_root / d).as_posix()
            buf.extend(cpio_newc_entry(ino, stat.S_IFDIR | 0o755, 0, rel_path))
            ino += 1

        for f in sorted(files + links):
            full_path = Path(root) / f
            rel_path = (rel_root / f).as_posix()
            if full_path.is_symlink():
                data = os.readlink(full_path).encode("utf-8")
                mode = stat.S_IFLNK | 0o777
            else:
                data = full_path.read_bytes()
                executable = rel_path == "init" or full_path.stat().st_mode & 0o111
                mode = stat.S_IFREG | (0o755 if executable else 0o644)
            buf.extend(cpio_newc_entry(ino, mode, len(data), rel_path, data))
            ino += 1

    buf.extend(cpio_newc_entry(0, 0, 0, "TRAILER!!!"))

    with gzip.open(output, "wb", compresslevel=9) as gz:
        gz.write(buf)

    print(f"Packed {ino - 1} entries into {output} ({output.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
