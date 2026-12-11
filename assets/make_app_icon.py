import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageFilter


def flat_data(img):
    try:
        return list(img.get_flattened_data())
    except AttributeError:
        return list(img.getdata())


def teams_foreground(img):
    w, h = img.size
    data = flat_data(img)
    cand = bytearray(w * h)
    for i, (r, g, b, a) in enumerate(data):
        if a < 250 or max(r, g, b) - min(r, g, b) < 28:
            cand[i] = 1
    seen = bytearray(w * h)
    stack = []
    for x in range(w):
        for y in (0, h - 1):
            if cand[y * w + x]:
                stack.append(y * w + x)
    for y in range(h):
        for x in (0, w - 1):
            if cand[y * w + x]:
                stack.append(y * w + x)
    while stack:
        i = stack.pop()
        if seen[i] or not cand[i]:
            continue
        seen[i] = 1
        x = i % w
        if x > 0:
            stack.append(i - 1)
        if x < w - 1:
            stack.append(i + 1)
        if i >= w:
            stack.append(i - w)
        if i < w * (h - 1):
            stack.append(i + w)
    out = [(0, 0, 0, 0) if seen[i] else p for i, p in enumerate(data)]
    fg = Image.new("RGBA", (w, h))
    fg.putdata(out)
    fg.putalpha(fg.split()[3].filter(ImageFilter.MinFilter(3)))
    return fg


def clean_background(img):
    w, h = img.size
    px = img.load()
    minx, miny, maxx, maxy = w, h, 0, 0
    for y in range(h):
        for x in range(w):
            r, g, b, a = px[x, y]
            if a > 200 and r > 238 and g > 238 and b > 238:
                minx = min(minx, x)
                maxx = max(maxx, x)
                miny = min(miny, y)
                maxy = max(maxy, y)
    x0 = max(0, minx - 28)
    x1 = min(w - 1, maxx + 28)
    y0 = max(0, miny - 44)
    y1 = min(h - 1, maxy + 40)

    def median_color(samples):
        return tuple(sorted(s[c] for s in samples)[len(samples) // 2] for c in range(3))

    def row_interp(y, x):
        left = median_color([px[sx, y] for sx in range(max(0, x0 - 72), x0 - 8, 8)])
        right = median_color([px[sx, y] for sx in range(x1 + 16, min(w, x1 + 72), 8)])
        t = (x - x0) / max(1, x1 - x0)
        return tuple(int(left[c] + (right[c] - left[c]) * t) for c in range(3))

    for y in range(y0, y1 + 1):
        for x in range(x0, x1 + 1):
            a = px[x, y][3]
            base = row_interp(y, x)
            px[x, y] = (base[0], base[1], base[2], a)

    def line_pixel(x, y):
        base = row_interp(y, x)
        return tuple(int(c + (255 - c) * 0.5) for c in base)

    def draw_point(x, y):
        if x0 <= x <= x1 and y0 <= y <= y1:
            a = px[x, y][3]
            c = line_pixel(x, y)
            px[x, y] = (c[0], c[1], c[2], a)

    for gx in range(1, 8):
        lx = w * gx // 8
        if x0 <= lx <= x1:
            for y in range(y0, y1 + 1):
                for dx in (-2, -1, 0, 1, 2):
                    draw_point(lx + dx, y)

    lo = w // 8
    hi = w - lo
    steps = max(x1 - x0, y1 - y0) * 2
    for i in range(steps + 1):
        t = i / steps
        x = int(lo + (hi - lo) * t)
        y = int(lo + (hi - lo) * t)
        for dx in (-1, 0, 1):
            draw_point(x + dx, y)
            draw_point(x + dx, int(lo + hi - (lo + (hi - lo) * t)))
            draw_point(int(lo + (hi - lo) * t), y + dx)

    cx = w // 2
    cy = h // 2
    radius = int(w * 0.352)
    for x in range(x0, x1 + 1):
        dx = x - cx
        if abs(dx) > radius:
            continue
        dy = int((radius * radius - dx * dx) ** 0.5)
        for yy in (cy - dy, cy + dy):
            for ddx in (-1, 0, 1):
                for ddy in (-1, 0, 1):
                    draw_point(x + ddx, yy + ddy)
    return img


def compose(teams_png, opencode_png, out_dir):
    teams = Image.open(teams_png).convert("RGBA")
    bg_src = Image.open(opencode_png).convert("RGBA")
    if teams.size != bg_src.size:
        teams = teams.resize(bg_src.size, Image.LANCZOS)
    fg = teams_foreground(teams)
    bg = clean_background(bg_src.copy())
    alpha = fg.split()[3].filter(ImageFilter.GaussianBlur(8))
    shadow_data = [(0, 0, 0, int(a * 0.28)) for a in flat_data(alpha)]
    shadow = Image.new("RGBA", fg.size)
    shadow.putdata(shadow_data)
    shifted = Image.new("RGBA", fg.size, (0, 0, 0, 0))
    shifted.paste(shadow, (0, 10))
    out = Image.alpha_composite(bg, shifted)
    out = Image.alpha_composite(out, fg)
    out_dir.mkdir(parents=True, exist_ok=True)
    master = out_dir / "icon-1024.png"
    out.save(master)
    sizes = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ]
    with tempfile.TemporaryDirectory() as td:
        iconset = Path(td) / "AppIcon.iconset"
        iconset.mkdir()
        for name, size in sizes:
            out.resize((size, size), Image.LANCZOS).save(iconset / name)
        icns = out_dir / "AppIcon.icns"
        subprocess.run(["iconutil", "-c", "icns", "-o", str(icns), str(iconset)], check=True)
    print(f"wrote {master} and {out_dir / 'AppIcon.icns'}")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        print("usage: make_app_icon.py <teams-icon.png> <opencode-icon.png> <out-dir>", file=sys.stderr)
        raise SystemExit(2)
    compose(Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]))
