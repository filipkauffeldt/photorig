import math, struct, sys, zlib, os

OUT = sys.argv[1]
TILE = (0x16, 0x16, 0x16)
EDGE = (0x2c, 0x2c, 0x2c)
WHITE = (255, 255, 255)

def sd_round_rect(px, py, x, y, w, h, r):
    cx, cy = x + w / 2, y + h / 2
    qx, qy = abs(px - cx) - (w / 2 - r), abs(py - cy) - (h / 2 - r)
    return math.hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - r

def tile(size):
    shapes = [("fill", (0.5, 0.5, size - 1, size - 1, size * 14 / 64), TILE, 1.0)]
    if size >= 32:
        shapes.append(("stroke", (1, 1, size - 2, size - 2, size * 14 / 64 - 0.5), EDGE, 1.0, 1.0))
    return shapes

SMALL_GRID = {16: (3, 4, 2, 1.0), 20: (4, 5, 2, 1.0), 24: (5, 6, 2, 1.5)}

def small(size):
    margin, cell, gap, radius = SMALL_GRID[size]
    shapes = tile(size)
    for row in range(2):
        for col in range(2):
            x, y = margin + col * (cell + gap), margin + row * (cell + gap)
            picked = (row, col) == (0, 0)
            shapes.append(("fill", (x, y, cell, cell, radius), WHITE, 1.0 if picked else 0.3))
    return shapes

def large(size):
    cell = round(size * 10 / 64)
    gap = round(size * 4 / 64)
    width = max(1, round(size * 2.2 / 64))
    margin = (size - 3 * cell - 2 * gap) // 2
    radius = max(1.0, size * 2 / 64)
    grow = max(1, round(size / 64))
    shapes = tile(size)
    for row in range(3):
        for col in range(3):
            x, y = margin + col * (cell + gap), margin + row * (cell + gap)
            if (row, col) == (1, 1):
                shapes.append(("fill", (x - grow, y - grow, cell + 2 * grow, cell + 2 * grow, radius + grow / 2), WHITE, 1.0))
                continue
            shapes.append(("stroke", (x + width / 2, y + width / 2, cell - width, cell - width, max(0.5, radius - width / 2)), WHITE, 0.4, width))
    return shapes

def render(size, shapes, ss=6):
    rows = []
    for j in range(size):
        row = bytearray()
        for i in range(size):
            acc = [0.0, 0.0, 0.0, 0.0]
            for sj in range(ss):
                for si in range(ss):
                    px = i + (si + 0.5) / ss
                    py = j + (sj + 0.5) / ss
                    r = g = b = a = 0.0
                    for shape in shapes:
                        kind, geom, color, alpha = shape[:4]
                        d = sd_round_rect(px, py, *geom)
                        inside = d <= 0 if kind == "fill" else abs(d) <= shape[4] / 2
                        if not inside:
                            continue
                        r = color[0] / 255 * alpha + r * (1 - alpha)
                        g = color[1] / 255 * alpha + g * (1 - alpha)
                        b = color[2] / 255 * alpha + b * (1 - alpha)
                        a = alpha + a * (1 - alpha)
                    acc[0] += r; acc[1] += g; acc[2] += b; acc[3] += a
            n = ss * ss
            alpha = acc[3] / n
            if alpha > 0:
                row += bytes(round(min(1, c / n / alpha) * 255) for c in acc[:3]) + bytes([round(alpha * 255)])
            else:
                row += bytes(4)
        rows.append(bytes(row))
    return rows

def png(size, rows):
    raw = b"".join(b"\x00" + r for r in rows)
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")

def dib(size, rows):
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b"".join(
        bytes(b for i in range(size) for b in (row[4 * i + 2], row[4 * i + 1], row[4 * i], row[4 * i + 3]))
        for row in reversed(rows)
    )
    mask_stride = ((size + 31) // 32) * 4
    return header + pixels + bytes(mask_stride * size)

sizes = [16, 20, 24, 32, 40, 48, 64, 256]
images = []
for size in sizes:
    rows = render(size, small(size) if size <= 24 else large(size), ss=4 if size == 256 else 8)
    data = png(size, rows)
    images.append((size, data if size >= 256 else dib(size, rows)))
    if size == 256:
        open(os.path.join(OUT, "cull-256.png"), "wb").write(data)

header = struct.pack("<HHH", 0, 1, len(images))
offset = 6 + 16 * len(images)
entries = b""
blobs = b""
for size, data in images:
    dim = 0 if size >= 256 else size
    entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset + len(blobs))
    blobs += data
open(os.path.join(OUT, "cull.ico"), "wb").write(header + entries + blobs)
print("ok")
