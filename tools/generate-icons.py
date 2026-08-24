import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "assets" / "icons"
ICO = ROOT / "assets" / "crabpad.ico"
SIZES = (16, 32, 48, 64, 128, 256, 512)
ICO_SIZES = SIZES[:-1]
NAVY = (0x20, 0x2B, 0x36, 255)
CORAL = (0xFF, 0x80, 0x66, 255)
WHITE = (255, 255, 255, 255)
EDGE = (255, 255, 255, 117)


def blend(dst, src):
    alpha = src[3] / 255
    return tuple(round(dst[i] * (1 - alpha) + src[i] * alpha) for i in range(3)) + (255,)


def pixel(buffer, size, x, y, color):
    if 0 <= x < size and 0 <= y < size:
        index = (y * size + x) * 4
        buffer[index:index + 4] = bytes(blend(tuple(buffer[index:index + 4]), color))


def rounded_rect(buffer, size, left, top, right, bottom, radius, color, outline=False):
    radius_sq = radius * radius
    for y in range(max(0, int(top - 1)), min(size, int(bottom + 1))):
        for x in range(max(0, int(left - 1)), min(size, int(right + 1))):
            px = x + 0.5
            py = y + 0.5
            cx = min(max(px, left + radius), right - radius)
            cy = min(max(py, top + radius), bottom - radius)
            inside = (px - cx) ** 2 + (py - cy) ** 2 <= radius_sq
            if not inside:
                continue
            if outline:
                inner_cx = min(max(px, left + radius + 1), right - radius - 1)
                inner_cy = min(max(py, top + radius + 1), bottom - radius - 1)
                if (px - inner_cx) ** 2 + (py - inner_cy) ** 2 <= max(0, radius - 1) ** 2:
                    continue
            pixel(buffer, size, x, y, color)


def thick_line(buffer, size, x1, y1, x2, y2, width, color, square=False):
    dx, dy = x2 - x1, y2 - y1
    length = max((dx * dx + dy * dy) ** 0.5, 0.001)
    if square:
        extend_x, extend_y = dx / length * width / 2, dy / length * width / 2
        x1, y1, x2, y2 = x1 - extend_x, y1 - extend_y, x2 + extend_x, y2 + extend_y
        dx, dy = x2 - x1, y2 - y1
        length = max((dx * dx + dy * dy) ** 0.5, 0.001)
    half = width / 2
    min_x, max_x = int(min(x1, x2) - half - 1), int(max(x1, x2) + half + 1)
    min_y, max_y = int(min(y1, y2) - half - 1), int(max(y1, y2) + half + 1)
    for y in range(max(0, min_y), min(size, max_y + 1)):
        for x in range(max(0, min_x), min(size, max_x + 1)):
            px, py = x + 0.5, y + 0.5
            t = max(0, min(1, ((px - x1) * dx + (py - y1) * dy) / (length * length)))
            qx, qy = x1 + t * dx, y1 + t * dy
            if (px - qx) ** 2 + (py - qy) ** 2 <= half * half:
                pixel(buffer, size, x, y, color)


def draw_icon(size):
    b = bytearray(bytes(NAVY) * size * size)
    scale = size / 256
    rounded_rect(b, size, 11 * scale, 11 * scale, 245 * scale, 245 * scale, 55 * scale, NAVY)
    rounded_rect(b, size, 12 * scale, 12 * scale, 244 * scale, 244 * scale, 54 * scale, EDGE, outline=True)
    # B direction: an open-right circular C claw plus square-cut angled tips.
    cx, cy, radius = 128 * scale, 128 * scale, 82 * scale
    claw_w = max(3, 35 * scale)
    for step in range(1, 300):
        angle = (46 + step * 268 / 300) * 3.141592653589793 / 180
        x = cx + radius * __import__('math').cos(angle)
        y = cy + radius * __import__('math').sin(angle)
        thick_line(b, size, x, y, x, y, claw_w, CORAL)
    tip_w = max(2, 17 * scale)
    thick_line(b, size, 155 * scale, 84 * scale, 198 * scale, 56 * scale, tip_w, CORAL, square=True)
    thick_line(b, size, 155 * scale, 172 * scale, 198 * scale, 200 * scale, tip_w, CORAL, square=True)
    # Make the 16px cursor survive downsampling with a two-pixel minimum stem.
    cursor_w = max(2, 10 * scale)
    thick_line(b, size, 117 * scale, 92 * scale, 146 * scale, 92 * scale, cursor_w, WHITE)
    thick_line(b, size, 131.5 * scale, 92 * scale, 131.5 * scale, 164 * scale, cursor_w, WHITE)
    thick_line(b, size, 117 * scale, 164 * scale, 146 * scale, 164 * scale, cursor_w, WHITE)
    return b


def png_bytes(size, rgba):
    scanlines = b''.join(b'\0' + bytes(rgba[row * size * 4:(row + 1) * size * 4]) for row in range(size))
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data) & 0xffffffff)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(scanlines, 9)) + chunk(b'IEND', b'')


def assert_png(data, size):
    if data[:8] != b'\x89PNG\r\n\x1a\n' or data[12:16] != b'IHDR':
        raise RuntimeError('not a PNG')
    width, height, depth, color = struct.unpack('>IIBB', data[16:26])
    if (width, height, depth, color) != (size, size, 8, 6):
        raise RuntimeError(f'bad PNG header for {size}: {(width, height, depth, color)}')


def ico_bytes(entries):
    header = struct.pack('<HHH', 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory = []
    blobs = []
    for size, data in entries:
        directory.append(struct.pack('<BBBBHHII', size if size < 256 else 0, size if size < 256 else 0, 0, 0, 1, 32, len(data), offset))
        blobs.append(data)
        offset += len(data)
    return header + b''.join(directory) + b''.join(blobs)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    rendered = {}
    for size in SIZES:
        data = png_bytes(size, draw_icon(size))
        assert_png(data, size)
        (OUT / f'crabpad-{size}.png').write_bytes(data)
        rendered[size] = data
    ico = ico_bytes([(size, rendered[size]) for size in ICO_SIZES])
    if struct.unpack('<HHH', ico[:6]) != (0, 1, len(ICO_SIZES)):
        raise RuntimeError('invalid ICO header')
    ICO.write_bytes(ico)
    print(f'Generated {len(SIZES)} opaque RGBA PNG files and {ICO}')


if __name__ == '__main__':
    main()
