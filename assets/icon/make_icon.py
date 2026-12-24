import math
import os
import struct
import sys
import zlib

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.abspath(__file__))

CARD_W = 31.0
CARD_H = 38.0
CHAMFER = 10.0
FILLET = 2.5
GAP = 2.4
STEP_X = 7.0
STEP_Y = -7.0
FRONT_X = 9.5
FRONT_Y = 20.0

TAN_22_5 = math.tan(math.pi / 8.0)


def palette(colors):
    return tuple(
        tuple(int(color[at : at + 2], 16) / 255 for at in (1, 3, 5))
        for color in colors.split()
    )


# The front card, its edge, the middle card and the back one, per icon file name.
RELEASE_PALETTE = (
    (0.929, 0.929, 0.929),
    (0.78, 0.78, 0.81),
    (0.588, 0.588, 0.627),
    (0.314, 0.314, 0.345),
)
DEV_PALETTE = palette("#3b8cff #2f74dd #2459b0 #1a3a72")
LOCAL_PALETTE = palette("#ff9a2e #de8020 #b3611a #6e3b12")


def fmt(value):
    text = f"{value:.3f}".rstrip("0").rstrip(".")
    return "0" if text == "-0" else text


def front_card_path(ox, oy, pins=3):
    w, h, c, r = CARD_W, CARD_H, CHAMFER, FILLET
    t = r * TAN_22_5
    s = t / math.sqrt(2.0)

    x0, y0 = ox, oy
    x1, y1 = ox + w, oy + h
    cx, cy = x1 - c, y0

    outer = (
        f"M{fmt(x0 + r)} {fmt(y0)}"
        f" H{fmt(cx - t)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(cx + s)} {fmt(y0 + s)}"
        f" L{fmt(x1 - s)} {fmt(y0 + c - s)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(x1)} {fmt(y0 + c + t)}"
        f" V{fmt(y1 - r)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(x1 - r)} {fmt(y1)}"
        f" H{fmt(x0 + r)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(x0)} {fmt(y1 - r)}"
        f" V{fmt(y0 + 16.5)}"
        f" L{fmt(x0 + 2.8)} {fmt(y0 + 15.0)}"
        f" V{fmt(y0 + 10.0)}"
        f" L{fmt(x0)} {fmt(y0 + 8.5)}"
        f" V{fmt(y0 + r)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(x0 + r)} {fmt(y0)} Z"
    )

    if pins == 2:
        pin_specs = [(5.8, 4.8, 4.2, 8.4, 0.8), (13.0, 4.8, 4.2, 8.4, 0.8)]
    else:
        pin_specs = [
            (5.4, 4.5, 3.0, 7.5, 0.7),
            (10.5, 4.5, 3.0, 7.5, 0.7),
            (15.6, 4.5, 3.0, 7.5, 0.7),
        ]

    holes = []
    for px, py, pw, ph, pr in pin_specs:
        ax, ay = ox + px, oy + py
        bx, by = ax + pw, ay + ph
        holes.append(
            f"M{fmt(ax + pr)} {fmt(ay)}"
            f" H{fmt(bx - pr)}"
            f" A{fmt(pr)} {fmt(pr)} 0 0 1 {fmt(bx)} {fmt(ay + pr)}"
            f" V{fmt(by - pr)}"
            f" A{fmt(pr)} {fmt(pr)} 0 0 1 {fmt(bx - pr)} {fmt(by)}"
            f" H{fmt(ax + pr)}"
            f" A{fmt(pr)} {fmt(pr)} 0 0 1 {fmt(ax)} {fmt(by - pr)}"
            f" V{fmt(ay + pr)}"
            f" A{fmt(pr)} {fmt(pr)} 0 0 1 {fmt(ax + pr)} {fmt(ay)} Z"
        )
    return outer + " " + " ".join(holes)


def gapped_slice_path(ox, oy):
    w, h, c, r, g = CARD_W, CARD_H, CHAMFER, FILLET, GAP
    t = r * TAN_22_5
    s = t / math.sqrt(2.0)

    ri = r + g
    ti = ri * TAN_22_5
    si = ti / math.sqrt(2.0)

    x0, y0 = ox, oy
    x1, y1 = ox + w, oy + h
    cx = x1 - c

    # Occluding card sits at (ox - STEP_X, oy - STEP_Y) = (ox - 7, oy + 7)
    occ_x0 = ox - STEP_X
    occ_y0 = oy - STEP_Y
    occ_x1 = occ_x0 + w
    occ_cx = occ_x1 - c

    # Offset top edge & right edge of occluding card
    top_cut_y = occ_y0 - g
    right_cut_x = occ_x1 + g

    # Offset chamfer corner intersections (exact concentric arcs of radius r + g)
    # Top-chamfer vertex of offset polygon:
    # Line y = occ_y0 - g intersects x - y = (occ_cx - occ_y0) + g * sqrt(2)
    d_offset = (occ_cx - occ_y0) + g * math.sqrt(2.0)
    ic1_x = top_cut_y + d_offset
    ic1_y = top_cut_y
    # Chamfer-right vertex of offset polygon:
    ic2_x = right_cut_x
    ic2_y = right_cut_x - d_offset

    # Outer contour clockwise from top-left fillet start to bottom-right fillet end,
    # then across bottom edge to right_cut_x, then up along the offset occluder contour
    # counter-clockwise back to (x0, top_cut_y), then up left edge to top-left fillet.
    return (
        f"M{fmt(x0 + r)} {fmt(y0)}"
        f" H{fmt(cx - t)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(cx + s)} {fmt(y0 + s)}"
        f" L{fmt(x1 - s)} {fmt(y0 + c - s)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(x1)} {fmt(y0 + c + t)}"
        f" V{fmt(y1 - r)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(x1 - r)} {fmt(y1)}"
        f" H{fmt(right_cut_x)}"
        f" V{fmt(ic2_y + ti)}"
        f" A{fmt(ri)} {fmt(ri)} 0 0 0 {fmt(ic2_x - si)} {fmt(ic2_y - si)}"
        f" L{fmt(ic1_x + si)} {fmt(ic1_y + si)}"
        f" A{fmt(ri)} {fmt(ri)} 0 0 0 {fmt(ic1_x - ti)} {fmt(ic1_y)}"
        f" H{fmt(x0)}"
        f" V{fmt(y0 + r)}"
        f" A{fmt(r)} {fmt(r)} 0 0 1 {fmt(x0 + r)} {fmt(y0)} Z"
    )


def build_svg(back_fill, mid_fill, front_fill, pins=3):
    front = front_card_path(FRONT_X, FRONT_Y, pins=pins)
    mid = gapped_slice_path(FRONT_X + STEP_X, FRONT_Y + STEP_Y)
    back = gapped_slice_path(FRONT_X + 2 * STEP_X, FRONT_Y + 2 * STEP_Y)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none">\n'
        f'  <path d="{back}" fill="{back_fill}"/>\n'
        f'  <path d="{mid}" fill="{mid_fill}"/>\n'
        f'  <path fill-rule="evenodd" clip-rule="evenodd" d="{front}" fill="{front_fill}"/>\n'
        "</svg>\n"
    )


def write_svgs():
    files = {
        "photorig.svg": build_svg("#505058", "#9696a0", "#ededed"),
        "photorig-light.svg": build_svg("#b2b2ba", "#66666e", "#141416"),
        "photorig-mono.svg": build_svg("currentColor", "currentColor", "currentColor"),
    }
    for name, content in files.items():
        with open(os.path.join(OUT, name), "w", encoding="utf-8") as handle:
            handle.write(content)


# --- Pure-Python SDF rasterizer for exact PNG / ICO output ---

INV_SQRT2 = 1.0 / math.sqrt(2.0)


def sd_round_box(px, py, x, y, w, h, r):
    cx, cy = x + w * 0.5, y + h * 0.5
    qx = abs(px - cx) - (w * 0.5 - r)
    qy = abs(py - cy) - (h * 0.5 - r)
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def sd_chamfered_card(px, py, ox, oy, w=CARD_W, h=CARD_H, c=CHAMFER, r=FILLET):
    # Exact rounded polygon SDF for a box [ox, ox+w] x [oy, oy+h] with top-right 45-deg chamfer
    # Computed by offsetting an inner shrunk polygon outward by radius r.
    t = r * TAN_22_5
    # Distance to the 5 half-planes of the unfilleted card, shrunk inward by r:
    # Left: x >= ox + r
    # Bottom: y <= oy + h - r
    # Top: y >= oy + r
    # Right: x <= ox + w - r
    # Chamfer: (x - ox) - (y - oy) <= (w - c) - r * sqrt(2)
    lx = px - ox
    ly = py - oy
    d_left = r - lx
    d_right = lx - (w - r)
    d_top = r - ly
    d_bottom = ly - (h - r)
    d_chamfer = ((lx - ly) - (w - c)) * INV_SQRT2 + r

    # Exact Euclidean distance to the convex inner polygon (intersection of 5 half-planes)
    # For a convex polygon with 5 edges, outside distance is max of edge distances or distance to vertices
    # Check if inside all 5 shrunk half-planes first
    d_max = max(d_left, d_right, d_top, d_bottom, d_chamfer)
    if d_max <= 0.0:
        return d_max - r

    # Compute exact distance to the 5 edges of the inner shrunk polygon
    # Vertices of inner shrunk polygon (clockwise):
    # v0: (r, r)
    # v1: (w - c - t, r)
    # v2: (w - r, c + t)  -- wait: verify vertex!
    # Line top: ly = r; Line chamfer: lx - ly = (w - c) - r*sqrt(2)
    # => lx = w - c + r - r*sqrt(2) = w - c - r*(sqrt(2)-1) = w - c - t. Exact!
    # Line right: lx = w - r; Line chamfer: ly = lx - (w - c) + r*sqrt(2) = c - r + r*sqrt(2) = c + t. Exact!
    verts = (
        (r, r),
        (w - c - t, r),
        (w - r, c + t),
        (w - r, h - r),
        (r, h - r),
    )
    best_sq = float("inf")
    for idx in range(5):
        ax, ay = verts[idx]
        bx, by = verts[(idx + 1) % 5]
        ex, ey = bx - ax, by - ay
        el2 = ex * ex + ey * ey
        proj = ((lx - ax) * ex + (ly - ay) * ey) / el2
        proj = 0.0 if proj < 0.0 else (1.0 if proj > 1.0 else proj)
        dx = lx - (ax + proj * ex)
        dy = ly - (ay + proj * ey)
        d2 = dx * dx + dy * dy
        if d2 < best_sq:
            best_sq = d2
    return math.sqrt(best_sq) - r


def sd_notch(px, py, ox, oy, deep=False):
    # Write-lock trapezoid cutout on left edge of front card
    lx = px - ox
    ly = py - oy
    depth = 3.4 if deep else 2.8
    top_y = 8.0 if deep else 8.5
    bot_y = 17.0 if deep else 16.5
    in_top_y = 9.8 if deep else 10.0
    in_bot_y = 15.2 if deep else 15.0

    # Left boundary is open (extends to -inf); right boundary x <= depth;
    # top bevel from (0, top_y) to (depth, in_top_y);
    # bottom bevel from (depth, in_bot_y) to (0, bot_y).
    d_right = lx - depth
    # Top bevel normal pointing up-right: (in_top_y - top_y, -depth) normalized
    nx1, ny1 = in_top_y - top_y, -depth
    n1 = math.hypot(nx1, ny1)
    d_top = ((lx - 0.0) * nx1 + (ly - top_y) * ny1) / n1
    # Bottom bevel normal pointing down-right: (bot_y - in_bot_y, depth) normalized
    nx2, ny2 = bot_y - in_bot_y, depth
    n2 = math.hypot(nx2, ny2)
    d_bot = ((lx - depth) * nx2 + (ly - in_bot_y) * ny2) / n2
    return max(d_right, d_top, d_bot)


def sample_icon(px, py, small_mode, colors):
    # Returns (r, g, b, a) in 0..1 at coordinates in 0..64 space
    front, front_edge, middle, back = colors
    gap = 3.0 if small_mode else GAP
    fx, fy = FRONT_X, FRONT_Y
    mx, my = fx + STEP_X, fy + STEP_Y
    bx, by = fx + 2 * STEP_X, fy + 2 * STEP_Y

    d_front_outer = sd_chamfered_card(px, py, fx, fy)
    d_front_notch = sd_notch(px, py, fx, fy, deep=small_mode)

    if small_mode:
        pins = ((5.8, 4.8, 4.2, 8.4, 0.8), (13.0, 4.8, 4.2, 8.4, 0.8))
    else:
        pins = (
            (5.4, 4.5, 3.0, 7.5, 0.7),
            (10.5, 4.5, 3.0, 7.5, 0.7),
            (15.6, 4.5, 3.0, 7.5, 0.7),
        )
    d_pins = min(sd_round_box(px, py, fx + a, fy + b, pw, ph, pr) for a, b, pw, ph, pr in pins)
    d_front = max(d_front_outer, -d_front_notch, -d_pins)

    # Subtle dark hairline edge on front card only (keeps light taskbars crisp without showing on dark)
    if d_front <= 0.0:
        if d_front >= -0.9 and not small_mode:
            return (*front_edge, 1.0)
        return (*front, 1.0)

    d_mid_outer = sd_chamfered_card(px, py, mx, my)
    d_mid = max(d_mid_outer, gap - d_front_outer)
    if d_mid <= 0.0:
        return (*middle, 1.0)

    d_back_outer = sd_chamfered_card(px, py, bx, by)
    d_back = max(d_back_outer, gap - d_mid_outer, gap - d_front_outer)
    if d_back <= 0.0:
        return (*back, 1.0)

    return (0.0, 0.0, 0.0, 0.0)


def render(size, colors, ss=6):
    small_mode = size <= 24
    scale = 64.0 / size
    rows = []
    inv_n = 1.0 / (ss * ss)
    for j in range(size):
        row = bytearray()
        for i in range(size):
            ar = ag = ab = aa = 0.0
            for sj in range(ss):
                py = (j + (sj + 0.5) / ss) * scale
                for si in range(ss):
                    px = (i + (si + 0.5) / ss) * scale
                    r, g, b, a = sample_icon(px, py, small_mode, colors)
                    ar += r * a
                    ag += g * a
                    ab += b * a
                    aa += a
            alpha = aa * inv_n
            if alpha > 0.0:
                row.append(round(min(1.0, (ar * inv_n) / alpha) * 255))
                row.append(round(min(1.0, (ag * inv_n) / alpha) * 255))
                row.append(round(min(1.0, (ab * inv_n) / alpha) * 255))
                row.append(round(alpha * 255))
            else:
                row.extend((0, 0, 0, 0))
        rows.append(bytes(row))
    return rows


def png(size, rows):
    raw = b"".join(b"\x00" + r for r in rows)

    def chunk(tag, data):
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def dib(size, rows):
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b"".join(
        bytes(
            b
            for i in range(size)
            for b in (row[4 * i + 2], row[4 * i + 1], row[4 * i], row[4 * i + 3])
        )
        for row in reversed(rows)
    )
    mask_stride = ((size + 31) // 32) * 4
    return header + pixels + bytes(mask_stride * size)


def write_ico(name, colors):
    sizes = [16, 20, 24, 32, 40, 48, 64, 256]
    images = []
    for size in sizes:
        ss = 3 if size == 256 else (6 if size >= 48 else 8)
        rows = render(size, colors, ss=ss)
        data = png(size, rows)
        images.append((size, data if size >= 256 else dib(size, rows)))

    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = b""
    blobs = b""
    for size, data in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack(
            "<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset + len(blobs)
        )
        blobs += data
    with open(os.path.join(OUT, f"{name}.ico"), "wb") as handle:
        handle.write(header + entries + blobs)


def write_png(path, size, colors):
    ss = 3 if size >= 256 else (6 if size >= 48 else 8)
    with open(path, "wb") as handle:
        handle.write(png(size, render(size, colors, ss=ss)))


def write_hicolor_icons(name, colors):
    for size in [16, 22, 24, 32, 48, 64, 128, 256, 512]:
        folder = os.path.join(OUT, "hicolor", f"{size}x{size}", "apps")
        os.makedirs(folder, exist_ok=True)
        write_png(os.path.join(folder, f"{name}.png"), size, colors)


if __name__ == "__main__":
    write_svgs()
    write_png(os.path.join(OUT, "photorig-256.png"), 256, RELEASE_PALETTE)
    write_ico("photorig", RELEASE_PALETTE)
    write_hicolor_icons("photorig", RELEASE_PALETTE)
    write_ico("photorig-dev", DEV_PALETTE)
    write_hicolor_icons("photorig-dev", DEV_PALETTE)
    # A local build has no package, so only its executable needs an icon.
    write_ico("photorig-local", LOCAL_PALETTE)
    print("ok")
