"""Procedurally generate an 'ant on a glowing P2P node' icon for ant-browser.

No external deps. Draws into raw RGBA buffers and writes PNGs by hand.
"""
import math, os, struct, zlib

OUT = "/home/riddim/projekte/ant-browser/src-tauri/icons"
os.makedirs(OUT, exist_ok=True)

# ---------- color palette (matches the chrome) -------------------------
BG_TOP    = (0x14, 0x16, 0x1c)
BG_BOT    = (0x0a, 0x0b, 0x12)
NODE      = (0x6c, 0x8c, 0xff)   # accent blue
NODE_GLOW = (0xa4, 0xb2, 0xff)
ANT       = (0x10, 0x12, 0x18)   # silhouette
ANT_HI    = (0x32, 0x36, 0x44)   # rim light

# ---------- low-level PNG writer ---------------------------------------
def write_png(path, pixels, w, h):
    raw = bytearray()
    for y in range(h):
        raw.append(0)  # filter byte
        row = pixels[y * w * 4 : (y + 1) * w * 4]
        raw += row

    def chunk(typ, data):
        return (struct.pack(">I", len(data)) + typ + data
                + struct.pack(">I", zlib.crc32(typ + data) & 0xFFFFFFFF))

    sig  = b"\x89PNG\r\n\x1a\n"
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)  # 8-bit RGBA
    idat = zlib.compress(bytes(raw), 9)
    with open(path, "wb") as f:
        f.write(sig + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b""))

# ---------- canvas helpers ---------------------------------------------
def make_canvas(w, h):
    return bytearray(w * h * 4)

def putpx(buf, w, h, x, y, rgb, alpha=255):
    if 0 <= x < w and 0 <= y < h:
        i = (y * w + x) * 4
        # Alpha blend onto existing.
        a = alpha / 255.0
        for k, c in enumerate(rgb):
            buf[i + k] = int(buf[i + k] * (1 - a) + c * a)
        buf[i + 3] = max(buf[i + 3], alpha)

def lerp_rgb(a, b, t):
    return tuple(int(a[k] + (b[k] - a[k]) * t) for k in range(3))

def fill_gradient(buf, w, h):
    cx, cy = w / 2, h / 2
    for y in range(h):
        for x in range(w):
            # Vertical gradient + soft radial vignette.
            t = y / max(1, h - 1)
            base = lerp_rgb(BG_TOP, BG_BOT, t)
            d = math.hypot(x - cx, y - cy) / (w * 0.7)
            d = min(1.0, d)
            base = lerp_rgb(base, BG_BOT, d * 0.5)
            i = (y * w + x) * 4
            buf[i + 0] = base[0]
            buf[i + 1] = base[1]
            buf[i + 2] = base[2]
            buf[i + 3] = 255

def disk(buf, w, h, cx, cy, r, color, alpha_center=255, alpha_edge=0, soft=0.0):
    """Filled disk with optional soft (alpha) falloff."""
    r = float(r)
    x0 = max(0, int(cx - r - soft))
    x1 = min(w, int(cx + r + soft + 1))
    y0 = max(0, int(cy - r - soft))
    y1 = min(h, int(cy + r + soft + 1))
    for y in range(y0, y1):
        for x in range(x0, x1):
            d = math.hypot(x - cx, y - cy)
            if d <= r:
                a = alpha_center
            elif soft > 0 and d <= r + soft:
                t = 1.0 - (d - r) / soft
                a = int(alpha_edge + (alpha_center - alpha_edge) * t)
            else:
                continue
            putpx(buf, w, h, x, y, color, a)

def ellipse(buf, w, h, cx, cy, rx, ry, angle_deg, color, alpha=255):
    """Filled ellipse rotated by angle_deg."""
    rx = max(0.5, float(rx))
    ry = max(0.5, float(ry))
    a = math.radians(angle_deg)
    cos_a, sin_a = math.cos(a), math.sin(a)
    pad = int(max(rx, ry)) + 1
    for y in range(int(cy - pad), int(cy + pad) + 1):
        for x in range(int(cx - pad), int(cx + pad) + 1):
            dx = x - cx
            dy = y - cy
            xr =  cos_a * dx + sin_a * dy
            yr = -sin_a * dx + cos_a * dy
            if (xr / rx) ** 2 + (yr / ry) ** 2 <= 1.0:
                putpx(buf, w, h, x, y, color, alpha)

def line(buf, w, h, x0, y0, x1, y1, color, thickness=2, alpha=255):
    steps = int(max(abs(x1 - x0), abs(y1 - y0)) * 1.5) + 1
    for s in range(steps + 1):
        t = s / max(1, steps)
        x = x0 + (x1 - x0) * t
        y = y0 + (y1 - y0) * t
        disk(buf, w, h, x, y, thickness, color, alpha_center=alpha)

def curve(buf, w, h, x0, y0, cx, cy, x1, y1, color, thickness=2, alpha=255, samples=80):
    """Quadratic Bezier curve."""
    px, py = x0, y0
    for s in range(1, samples + 1):
        t = s / samples
        u = 1 - t
        nx = u * u * x0 + 2 * u * t * cx + t * t * x1
        ny = u * u * y0 + 2 * u * t * cy + t * t * y1
        line(buf, w, h, px, py, nx, ny, color, thickness=thickness, alpha=alpha)
        px, py = nx, ny

# ---------- ant ---------------------------------------------------------
def draw_ant(buf, w, h, cx, cy, scale=1.0, body_color=ANT, hi_color=ANT_HI):
    s = scale
    # Body parts (top-down view)
    head_r        = int(60 * s)
    head_y        = cy - int(160 * s)
    thorax_r      = int(45 * s)
    thorax_y      = cy
    abdomen_rx    = int(95 * s)
    abdomen_ry    = int(140 * s)
    abdomen_y     = cy + int(190 * s)

    # Subtle shadow under the ant
    disk(buf, w, h, cx + int(8 * s), cy + int(220 * s), int(220 * s),
         (0, 0, 0), alpha_center=140, alpha_edge=0, soft=int(60 * s))

    # Abdomen
    ellipse(buf, w, h, cx, abdomen_y, abdomen_rx, abdomen_ry, 0, body_color)
    # Highlight on abdomen
    ellipse(buf, w, h, cx - int(24 * s), abdomen_y - int(40 * s),
            int(28 * s), int(50 * s), 0, hi_color, alpha=180)

    # Thorax
    disk(buf, w, h, cx, thorax_y, thorax_r, body_color)
    disk(buf, w, h, cx - int(10 * s), thorax_y - int(8 * s),
         int(12 * s), hi_color, alpha_center=160)

    # Head
    disk(buf, w, h, cx, head_y, head_r, body_color)
    disk(buf, w, h, cx - int(15 * s), head_y - int(10 * s),
         int(16 * s), hi_color, alpha_center=170)
    # Eyes (tiny)
    disk(buf, w, h, cx - int(20 * s), head_y - int(5 * s), int(6 * s),
         (0xff, 0xff, 0xff), alpha_center=220)
    disk(buf, w, h, cx + int(20 * s), head_y - int(5 * s), int(6 * s),
         (0xff, 0xff, 0xff), alpha_center=220)

    # Antennae (curved)
    th = max(2, int(6 * s))
    curve(buf, w, h,
          cx - int(20 * s), head_y - int(40 * s),
          cx - int(80 * s), head_y - int(110 * s),
          cx - int(110 * s), head_y - int(180 * s),
          body_color, thickness=th, alpha=255)
    disk(buf, w, h, cx - int(110 * s), head_y - int(180 * s),
         int(8 * s), body_color)
    curve(buf, w, h,
          cx + int(20 * s), head_y - int(40 * s),
          cx + int(80 * s), head_y - int(110 * s),
          cx + int(110 * s), head_y - int(180 * s),
          body_color, thickness=th, alpha=255)
    disk(buf, w, h, cx + int(110 * s), head_y - int(180 * s),
         int(8 * s), body_color)

    # Legs — 6 (3 per side), all attached to thorax
    leg_th = max(2, int(7 * s))
    leg_anchors = [
        (cx, thorax_y - int(20 * s)),  # front pair
        (cx, thorax_y),                # mid pair
        (cx, thorax_y + int(22 * s)),  # rear pair
    ]
    for i, (ax, ay) in enumerate(leg_anchors):
        spread = (i + 1) * 35  # increasing reach for visual rhythm
        # Left leg with knee
        knee_x_l = ax - int((140 + spread * 0.5) * s)
        knee_y_l = ay + int((spread * 0.6) * s)
        foot_x_l = ax - int((220 + spread) * s)
        foot_y_l = ay + int((spread + 60) * s)
        line(buf, w, h, ax, ay, knee_x_l, knee_y_l, body_color, leg_th)
        line(buf, w, h, knee_x_l, knee_y_l, foot_x_l, foot_y_l, body_color, leg_th)
        # Right leg with knee
        knee_x_r = ax + int((140 + spread * 0.5) * s)
        knee_y_r = ay + int((spread * 0.6) * s)
        foot_x_r = ax + int((220 + spread) * s)
        foot_y_r = ay + int((spread + 60) * s)
        line(buf, w, h, ax, ay, knee_x_r, knee_y_r, body_color, leg_th)
        line(buf, w, h, knee_x_r, knee_y_r, foot_x_r, foot_y_r, body_color, leg_th)

# ---------- compose & emit -------------------------------------------------
def render(size):
    """Render an ant icon at the given square size."""
    w = h = size
    buf = make_canvas(w, h)
    fill_gradient(buf, w, h)

    cx, cy = w // 2, h // 2

    # Soft P2P node glow behind the ant.
    glow_r = int(size * 0.46)
    disk(buf, w, h, cx, cy, glow_r, NODE,
         alpha_center=80, alpha_edge=0, soft=int(size * 0.18))
    # Inner brighter halo.
    disk(buf, w, h, cx, cy, int(size * 0.28), NODE_GLOW,
         alpha_center=110, alpha_edge=0, soft=int(size * 0.06))

    # Connecting nodes ("peers")
    peer_r = max(4, size // 90)
    import random
    rng = random.Random(7)
    for _ in range(8):
        ang = rng.random() * math.tau
        rad = size * (0.36 + rng.random() * 0.07)
        px = cx + math.cos(ang) * rad
        py = cy + math.sin(ang) * rad
        # Line from center to peer.
        line(buf, w, h, cx, cy, px, py, NODE,
             thickness=max(1, size // 600), alpha=70)
        disk(buf, w, h, px, py, peer_r, NODE_GLOW, alpha_center=200)

    # Main ant.
    scale = size / 1024.0
    draw_ant(buf, w, h, cx, cy + int(20 * scale), scale=scale)

    return buf, w, h

def main():
    for name, sz in [
        ("32x32.png",       32),
        ("128x128.png",     128),
        ("128x128@2x.png",  256),
        ("icon.png",        1024),
    ]:
        buf, w, h = render(sz)
        path = os.path.join(OUT, name)
        write_png(path, buf, w, h)
        print(f"wrote {path}  ({w}x{h}, {os.path.getsize(path) // 1024} KB)")

if __name__ == "__main__":
    main()
