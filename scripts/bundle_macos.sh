#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-$(sed -n 's/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' crates/loupers-ui/Cargo.toml | head -n 1)}"
ARCH="$(uname -m)"
OUT_DIR="${OUT_DIR:-$ROOT/target/release}"
APP="$OUT_DIR/Loupers.app"
ZIP="$OUT_DIR/Loupers-${VERSION}-macos-${ARCH}.zip"

echo "==> Building release binary (Loupers v${VERSION}, ${ARCH})..."
cargo build --release --locked -p loupers-ui

echo "==> Assembling $APP..."
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/target/release/loupers" "$APP/Contents/MacOS/Loupers"
chmod +x "$APP/Contents/MacOS/Loupers"

ICONSET="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET"
BASE_PNG="$(dirname "$ICONSET")/icon_1024.png"

python3 - "$BASE_PNG" <<'PY'
import math, struct, sys, zlib

out = sys.argv[1]
N = 512

def clamp(x, lo=0.0, hi=1.0):
    return lo if x < lo else (hi if x > hi else x)

def smoothstep(e0, e1, x):
    t = clamp((x - e0) / (e1 - e0))
    return t * t * (3.0 - 2.0 * t)

def blend(dst, src, a):
    return (
        dst[0] * (1.0 - a) + src[0] * a,
        dst[1] * (1.0 - a) + src[1] * a,
        dst[2] * (1.0 - a) + src[2] * a,
    )

def sd_rounded_box(px, py, bx, by, r):
    qx = abs(px) - bx + r
    qy = abs(py) - by + r
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r

def sd_segment(px, py, ax, ay, bx, by):
    pax, pay = px - ax, py - ay
    bax, bay = bx - ax, by - ay
    h = clamp((pax * bax + pay * bay) / (bax * bax + bay * bay))
    return math.hypot(pax - bax * h, pay - bay * h)

rows = bytearray()
inv = 2.0 / N
for y in range(N):
    rows.append(0)
    ny = (y + 0.5) * inv - 1.0
    for x in range(N):
        nx = (x + 0.5) * inv - 1.0
        # macOS rounded icon tile with slight inset margin
        d_bg = sd_rounded_box(nx, ny, 0.84, 0.84, 0.22)
        bg_a = 1.0 - smoothstep(-0.008, 0.008, d_bg)
        if bg_a <= 0.0:
            rows.extend((0, 0, 0, 0))
            continue

        # Deep charcoal-indigo studio backdrop gradient
        g = clamp((ny + 0.84) / 1.68)
        col = (
            26.0 + 18.0 * (1.0 - g),
            30.0 + 22.0 * (1.0 - g),
            38.0 + 28.0 * (1.0 - g),
        )
        # Subtle inner rim highlight
        rim = smoothstep(-0.028, -0.006, d_bg) * (1.0 - smoothstep(-0.006, 0.004, d_bg))
        col = blend(col, (120.0, 145.0, 180.0), rim * 0.28)

        # Viewfinder corner brackets (subtle photography cue)
        for sx in (-1.0, 1.0):
            for sy in (-1.0, 1.0):
                cx, cy = sx * 0.52, sy * 0.52
                d1 = sd_segment(nx, ny, cx, cy, cx - sx * 0.14, cy)
                d2 = sd_segment(nx, ny, cx, cy, cx, cy - sy * 0.14)
                ba = 1.0 - smoothstep(0.014, 0.024, min(d1, d2))
                if ba > 0.0:
                    col = blend(col, (126.0, 148.0, 178.0), ba * 0.45)

        # Loupe handle (lower-right diagonal)
        d_handle = sd_segment(nx, ny, 0.20, 0.20, 0.46, 0.46) - 0.058
        ha = 1.0 - smoothstep(-0.007, 0.007, d_handle)
        if ha > 0.0:
            col = blend(col, (215.0, 224.0, 236.0), ha)

        # Loupe glass interior (cool optical blue tint + specular arc)
        lx, ly = nx + 0.08, ny + 0.08
        r_lens = math.hypot(lx, ly)
        glass_a = 1.0 - smoothstep(0.325, 0.34, r_lens)
        if glass_a > 0.0:
            glow = clamp(1.0 - r_lens / 0.34)
            glass_col = (
                48.0 + 46.0 * glow,
                110.0 + 78.0 * glow,
                195.0 + 55.0 * glow,
            )
            # Crisp upper-left lens sheen
            sheen_r = math.hypot(lx + 0.11, ly + 0.12)
            sheen = (1.0 - smoothstep(0.04, 0.19, sheen_r)) * 0.55
            glass_col = blend(glass_col, (235.0, 246.0, 255.0), sheen)
            col = blend(col, glass_col, glass_a * 0.92)

        # Loupe metallic ring
        d_ring = abs(r_lens - 0.355) - 0.052
        ring_a = 1.0 - smoothstep(-0.007, 0.007, d_ring)
        if ring_a > 0.0:
            shade = clamp(0.65 - 0.35 * (lx + ly))
            ring_col = (
                195.0 + 55.0 * shade,
                205.0 + 48.0 * shade,
                220.0 + 35.0 * shade,
            )
            col = blend(col, ring_col, ring_a)

        rows.extend((
            int(clamp(col[0], 0.0, 255.0)),
            int(clamp(col[1], 0.0, 255.0)),
            int(clamp(col[2], 0.0, 255.0)),
            int(clamp(bg_a * 255.0, 0.0, 255.0)),
        ))

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

ihdr = struct.pack(">IIBBBBB", N, N, 8, 6, 0, 0, 0)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")
with open(out, "wb") as f:
    f.write(png)
PY

for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" "$BASE_PNG" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
  dbl=$((sz * 2))
  sips -z "$dbl" "$dbl" "$BASE_PNG" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
done

iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$ICONSET")"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Loupers</string>
    <key>CFBundleExecutable</key>
    <string>Loupers</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.specialhua.loupers</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Loupers</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.photography</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Image</string>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.image</string>
                <string>public.camera-raw-image</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
EOF

plutil -lint "$APP/Contents/Info.plist"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

rm -f "$ZIP"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"

echo "==> Done:"
echo "    App: $APP ($(du -sh "$APP" | awk '{print $1}'))"
echo "    Zip: $ZIP ($(ls -lh "$ZIP" | awk '{print $5}'))"
