/**
 * Resize src-tauri/icons/icon-source.png into the Tauri icon set.
 * Every size, including the 16–32 taskbar entries, is a LANCZOS scale of the
 * 512 source so the taskbar matches the desktop icon.
 * Requires Python with Pillow:  python -c "from PIL import Image"
 *
 * ICO entry 0 is 32×32 (Tauri historically takes entries()[0] as RGBA).
 * Sizes ≤48 are 32-bit BMP; larger sizes stay PNG-compressed.
 */
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname } from 'node:path';

const root = dirname(dirname(fileURLToPath(import.meta.url))).replaceAll('\\', '/');
const script = `
from pathlib import Path
import io
import struct
from PIL import Image

root = Path(${JSON.stringify(root)})
src_path = root / 'src-tauri' / 'icons' / 'icon-source.png'
out = root / 'src-tauri' / 'icons'
src = Image.open(src_path).convert('RGBA')
w, h = src.size
side = min(w, h)
src = src.crop(((w - side) // 2, (h - side) // 2, (w + side) // 2, (h + side) // 2))

def make(size):
    return src.resize((size, size), Image.Resampling.LANCZOS)

def ico_bmp32(im):
    w, h = im.size
    px = im.load()
    xor = bytearray()
    for y in range(h - 1, -1, -1):
        for x in range(w):
            r, g, b, a = px[x, y]
            xor += bytes((b, g, r, a))
    and_row = ((w + 31) // 32) * 4
    and_mask = bytes(and_row * h)
    header = struct.pack(
        '<IIIHHIIIIII',
        40, w, h * 2, 1, 32, 0, len(xor) + len(and_mask), 0, 0, 0, 0,
    )
    return header + xor + and_mask

def write_ico(path, images):
    blobs = []
    for im in images:
        width, height = im.size
        if width <= 48:
            blob = ico_bmp32(im)
        else:
            buf = io.BytesIO()
            im.save(buf, format='PNG')
            blob = buf.getvalue()
        blobs.append((width, height, blob))
    count = len(blobs)
    offset = 6 + 16 * count
    entries = bytearray()
    payload = bytearray()
    for width, height, blob in blobs:
        entries += struct.pack(
            '<BBBBHHII',
            0 if width >= 256 else width,
            0 if height >= 256 else height,
            0, 0, 1, 32, len(blob), offset,
        )
        payload += blob
        offset += len(blob)
    path.write_bytes(struct.pack('<HHH', 0, 1, count) + bytes(entries) + bytes(payload))

icon_32 = make(32)
icon_32.save(out / '32x32.png', format='PNG', optimize=True)
make(128).save(out / '128x128.png', format='PNG', optimize=True)
make(256).save(out / '128x128@2x.png', format='PNG', optimize=True)
make(512).save(out / 'icon.png', format='PNG', optimize=True)
# 32 first: Tauri Image historically uses ICO entries()[0] as the window bitmap.
write_ico(out / 'icon.ico', [make(s) for s in (32, 16, 20, 24, 40, 48, 64, 128, 256)])
(root / 'src' / 'favicon-32.png').write_bytes((out / '32x32.png').read_bytes())
print('Icons written from', src_path.name)
`

const result = spawnSync('python', ['-c', script], { cwd: root, stdio: 'inherit' });
if (result.status !== 0) {
  process.exit(result.status ?? 1);
}
