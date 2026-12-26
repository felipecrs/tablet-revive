#!/usr/bin/env python3
"""Make libcamera's tuning file for the M9S-Go's camera from its stock firmware.

    gc030a-tuning.py LIBISP_INI > files/gc030a.yaml

LIBISP_INI is the stock firmware's /vendor/lib/libisp_ini.so, which stays out of the repository.
Its symbol gc030a_mipi_isp_tuning_settings holds what Allwinner's ISP was tuned with: the colour
matrices and the lens shading tables are converted here. The layout is struct isp_tunning_param
of Allwinner's isp520 libisp (isp_tuning_priv.h).

`--test` checks the arithmetic on made-up numbers, without a firmware.
"""
import struct
import sys

SYMBOL = b"gc030a_mipi_isp_tuning_settings"
SIZE = 59628
CENTER, LSC_TBL, LSC_TRIG, CCM, CCM_TRIG = 84, 92, 18524, 28786, 28858
WIDTH, HEIGHT = 640, 480  # the sensor, and what stock's tables were made for
GRID = 17  # libcamera's shading grid (DebayerParams::kLscGridSize)


def symbol(elf):
    """The bytes of SYMBOL in a 32-bit little-endian ELF library."""
    assert elf[:6] == b"\x7fELF\x01\x01", "not a 32-bit little-endian ELF file"
    shoff, = struct.unpack_from("<I", elf, 0x20)
    entsize, count = struct.unpack_from("<HH", elf, 0x2E)
    sections = [struct.unpack_from("<10I", elf, shoff + i * entsize) for i in range(count)]
    for _, kind, _, _, offset, size, link, _, _, step in sections:
        if kind not in (2, 11):  # SHT_SYMTAB, SHT_DYNSYM
            continue
        strings = sections[link][4]
        for at in range(offset, offset + size, step):
            name, value, length, _, _, index = struct.unpack_from("<IIIBBH", elf, at)
            if elf[strings + name:].split(b"\0", 1)[0] != SYMBOL:
                continue
            assert length == SIZE, f"{SYMBOL.decode()} is {length} bytes, not {SIZE}"
            start = sections[index][4] + value - sections[index][3]
            return elf[start:start + SIZE]
    raise SystemExit(f"no {SYMBOL.decode()} in this library")


def shading(table, center):
    """Stock's radial table as a function of the pixel: the ISP indexes it with the squared
    distance from the centre, shifted right until the farthest corner fits in its 256 entries
    (libisp's config_lens_center)."""
    cx, cy = center
    far = max((x - cx) ** 2 + (y - cy) ** 2 for x in (0, WIDTH) for y in (0, HEIGHT))
    shift = next(s for s in range(20) if int(far) >> s <= 255)

    def gain(x, y):
        at = ((x - cx) ** 2 + (y - cy) ** 2) / (1 << shift)
        i = min(int(at), 254)
        return (table[i] + (table[i + 1] - table[i]) * (at - i)) / 1024

    return gain


def grids(gains):
    """libcamera's r, g and b grids. Its statistics are taken before the shading is corrected, so
    grey world does not see the correction: red and blue are scaled by what the correction does to
    their ratio to green over a grey frame, or the corrected picture would take a red cast."""
    pixels = [(x + 0.5, y + 0.5) for y in range(0, HEIGHT, 8) for x in range(0, WIDTH, 8)]
    raw = [sum(1 / gain(x, y) for x, y in pixels) for gain in gains]  # a grey frame, as read
    return [[gain(i * WIDTH / (GRID - 1), j * HEIGHT / (GRID - 1)) * mean / raw[1]
             for j in range(GRID) for i in range(GRID)]
            for gain, mean in zip(gains, raw)]


def quantize(gain):
    """libcamera copies a table's numbers into bytes as they are (LscAlgorithm::configure), and
    its shader reads a byte as 1/64 (UQ<2,6>)."""
    value = round(gain * 64)
    assert 0 < value <= 255, "outside libcamera's shading gains"
    return value


def tuning(blob):
    center = [c * size / 4096 for c, size in
              zip(struct.unpack_from("<2i", blob, CENTER), (WIDTH, HEIGHT))]
    # 12 tables of 256 red, 256 green and 256 blue gains, in 1/1024: two sets of six temperatures
    tables = [struct.unpack_from("<768H", blob, LSC_TBL + n * 1536) for n in range(12)]
    assert tables[:6] == tables[6:], "the two shading sets differ: find out which one stock uses"

    yield "version: 1"
    yield "algorithms:"
    yield "  - BlackLevel:"
    yield "  - Awb:"
    yield "  - Ccm:"
    yield "      ccms:"
    for n, ct in enumerate(struct.unpack_from("<3H", blob, CCM_TRIG)):
        # a matrix of 3x3 in 1/256, a row for each output colour, then three offsets
        matrix = struct.unpack_from("<9h", blob, CCM + n * 24)
        rows = [", ".join(f"{v / 256:.4f}" for v in matrix[row:row + 3]) for row in (0, 3, 6)]
        assert not any(struct.unpack_from("<3h", blob, CCM + n * 24 + 18)), "stock has offsets"
        yield f"        - ct: {ct}"
        yield f"          ccm: [ {(',' + chr(10) + ' ' * 17).join(rows)} ]"
        yield "          offsets: [ 0, 0, 0 ]"
    yield "  - Lsc:"
    yield "      sets:"
    for table, ct in zip(tables, struct.unpack_from("<6H", blob, LSC_TRIG)):
        yield f"        - ct: {ct}"
        gains = [shading(table[c * 256:(c + 1) * 256], center) for c in range(3)]
        for name, grid in zip("rgb", grids(gains)):
            yield f"          {name}: ["
            fixed = [quantize(v) for v in grid]
            for row in range(0, GRID * GRID, GRID):
                yield " " * 12 + ", ".join(map(str, fixed[row:row + GRID])) + ","
            yield "          ]"
    yield "  - Adjust:"
    yield "  - Agc:"


HEADER = """# libcamera's tuning file for the GC030A of the Multilaser M9S-Go: stock's colour matrices and
# lens shading. Made by ../gc030a-tuning.py from the numbers in the tablet's stock
# /vendor/lib/libisp_ini.so (gc030a_mipi_isp_tuning_settings): change the script, not this file.
%YAML 1.1
---"""


def test():
    flat = [1024] * 256
    assert shading(flat, (320, 240))(0, 0) == 1
    # 160000 >> 10 is the first to fit in the table, so the corner is at entry 156.25
    ramp = [1024 + 4 * i for i in range(256)]
    assert shading(ramp, (320, 240))(0, 0) == (1024 + 4 * 156.25) / 1024
    # red shaded more than green: its centre gain drops below 1, green and blue keep theirs
    gains = [shading([1024 + 8 * i for i in range(256)], (320, 240)),
             shading(ramp, (320, 240)), shading(ramp, (320, 240))]
    r, g, b = grids(gains)
    middle = GRID * GRID // 2
    assert r[middle] < 1 and g[middle] == 1 and b[middle] == 1
    assert quantize(1) == 64 and quantize(r[middle]) < 64
    print("ok")


if __name__ == "__main__":
    if sys.argv[1:] == ["--test"]:
        test()
    elif len(sys.argv) == 2:
        with open(sys.argv[1], "rb") as f:
            lines = [HEADER, *tuning(symbol(f.read())), "..."]
        sys.stdout.buffer.write(("\n".join(lines) + "\n").encode())
    else:
        raise SystemExit(__doc__)
