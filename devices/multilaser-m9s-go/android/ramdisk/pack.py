"""Make a boot image with the stock kernel, a new ramdisk and more command line.

usage: pack.py <stock boot.img> <out.img> "<command line to append>" <name>=<file> ...
"""

import gzip
import hashlib
import struct
import sys

HEADER = "<8s10I16s512s32s1024s"  # Android boot image v0


def pad(data, size):
    return data + b"\0" * (-len(data) % size)


def cpio(entries):
    """A newc archive, which is what the kernel unpacks as initramfs."""
    out = b""
    for inode, (name, mode, data, rdev) in enumerate(entries + [("TRAILER!!!", 0, b"", (0, 0))], 1):
        fields = (inode, mode, 0, 0, 1, 0, len(data), 0, 0, *rdev, len(name) + 1, 0)
        out = pad(out + ("070701" + "".join("%08x" % f for f in fields) + name + "\0").encode(), 4)
        out = pad(out + data, 4)
    return out


def image_id(kernel, ramdisk, second):
    sha = hashlib.sha1()
    for part in (kernel, ramdisk, second):
        sha.update(part + struct.pack("<I", len(part)))
    return sha.digest().ljust(32, b"\0")


def main(stock, out, append, files):
    data = open(stock, "rb").read()
    header = list(struct.unpack_from(HEADER, data))
    magic, kernel_size, ramdisk_size, second_size, page = header[0], header[1], header[3], header[5], header[8]
    assert magic == b"ANDROID!" and header[9] == 0, "not a v0 boot image"
    at = page
    parts = []
    for size in (kernel_size, ramdisk_size, second_size):
        parts.append(data[at : at + size])
        at += size + -size % page
    kernel, old_ramdisk, second = parts
    # the packer's own check: it has to agree with the stock image's id
    assert image_id(kernel, old_ramdisk, second) == header[13], "cannot reproduce the stock id"

    entries = [(d, 0o040755, b"", (0, 0)) for d in ("dev", "proc", "sys")]
    entries.append(("dev/console", 0o020600, b"", (5, 1)))  # init's first stdout
    for item in files:
        name, path = item.split("=", 1)
        entries.append((name, 0o100755, open(path, "rb").read(), (0, 0)))
    ramdisk = gzip.compress(cpio(entries), 9, mtime=0)

    cmdline = header[12].split(b"\0")[0] + b" " + append.encode()
    assert len(cmdline) < 512, "command line too long"
    header[3], header[12], header[13] = len(ramdisk), cmdline, image_id(kernel, ramdisk, second)
    image = b"".join(pad(p, page) for p in (struct.pack(HEADER, *header), kernel, ramdisk, second) if p)
    open(out, "wb").write(image)
    print(f"{out}: {len(image)} bytes, ramdisk {len(ramdisk)} bytes, command line: {cmdline.decode()}")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:])
