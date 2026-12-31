#!/usr/bin/env python3
"""Draws the medium weight of the app between its regular and its bold font.

usage: medium.py REGULAR BOLD OUT [WEIGHT]

Both fonts are instances of one design. Many glyphs have the same points in each of them, and a
glyph of the new font lies between the two. A glyph whose points differ is the regular one with
thicker strokes.
"""

import math
import struct
import sys

ON_CURVE, X_SHORT, Y_SHORT, REPEAT, X_SAME, Y_SAME = 1, 2, 4, 8, 16, 32
WORDS, XY, MORE = 1, 2, 32
SCALES = {8: 1, 64: 2, 128: 4}
STANDARD_NAMES = 258


class Font:
    def __init__(self, path):
        self.data = open(path, "rb").read()
        count = struct.unpack(">H", self.data[4:6])[0]
        self.tables = {}
        for record in range(count):
            tag, _, start, size = struct.unpack(">4sIII", self.data[12 + 16 * record : 28 + 16 * record])
            self.tables[tag.decode()] = self.data[start : start + size]
        self.count = struct.unpack(">H", self.tables["maxp"][4:6])[0]
        long = struct.unpack(">h", self.tables["head"][50:52])[0]
        places = struct.unpack(
            f">{self.count + 1}{'I' if long else 'H'}",
            self.tables["loca"][: (self.count + 1) * (4 if long else 2)],
        )
        self.places = places if long else [2 * place for place in places]
        metrics = struct.unpack(">H", self.tables["hhea"][34:36])[0]
        table = self.tables["hmtx"]
        self.metrics = [struct.unpack(">Hh", table[4 * i : 4 * i + 4]) for i in range(metrics)]
        last = self.metrics[-1][0]
        rest = table[4 * metrics :]
        self.metrics += [
            (last, struct.unpack(">h", rest[2 * i : 2 * i + 2])[0]) for i in range(self.count - metrics)
        ]

    def names(self):
        post = self.tables["post"]
        assert struct.unpack(">I", post[:4])[0] == 0x00020000, "the font names no glyphs"
        ids = struct.unpack(f">{self.count}H", post[34 : 34 + 2 * self.count])
        words, at = [], 34 + 2 * self.count
        while at < len(post):
            words.append(post[at + 1 : at + 1 + post[at]].decode("latin-1"))
            at += 1 + post[at]
        return [str(i) if i < STANDARD_NAMES else words[i - STANDARD_NAMES] for i in ids]

    def glyph(self, index):
        """The end points, the flags and the points of a glyph, or its parts."""
        data = self.tables["glyf"][self.places[index] : self.places[index + 1]]
        if not data:
            return None
        contours = struct.unpack(">h", data[:2])[0]
        if contours < 0:
            return "parts", self.parts(data)
        ends = struct.unpack(f">{contours}H", data[10 : 10 + 2 * contours])
        at = 10 + 2 * contours
        at += 2 + struct.unpack(">H", data[at : at + 2])[0]
        total = ends[-1] + 1 if ends else 0
        flags = []
        while len(flags) < total:
            flag, again = data[at], 0
            at += 1
            if flag & REPEAT:
                again = data[at]
                at += 1
            flags += [flag] * (again + 1)
        axes = []
        for short, same in ((X_SHORT, X_SAME), (Y_SHORT, Y_SAME)):
            place, places = 0, []
            for flag in flags:
                if flag & short:
                    place += data[at] if flag & same else -data[at]
                    at += 1
                elif not flag & same:
                    place += struct.unpack(">h", data[at : at + 2])[0]
                    at += 2
                places.append(place)
            axes.append(places)
        return "points", (ends, [flag & ON_CURVE for flag in flags], axes)

    @staticmethod
    def parts(data):
        at, parts = 10, []
        while True:
            flags, index = struct.unpack(">HH", data[at : at + 4])
            at += 4
            shape = (">hh" if flags & XY else ">HH") if flags & WORDS else (">bb" if flags & XY else ">BB")
            size = struct.calcsize(shape)
            offset = struct.unpack(shape, data[at : at + size])
            at += size
            scale = b""
            for bit, numbers in SCALES.items():
                if flags & bit:
                    scale = data[at : at + 2 * numbers]
                    at += 2 * numbers
            parts.append((flags, index, offset, scale))
            if not flags & MORE:
                return parts


def thicker(ends, axes, grow):
    """The points of a glyph with `grow` units more ink on each side, less at its top and bottom."""
    out, first = ([], []), 0
    for end in ends:
        ring = list(zip(*(axis[first : end + 1] for axis in axes)))
        for i, (x, y) in enumerate(ring):
            ways = []
            for step in (-1, 1):
                other = next(
                    (p for p in (ring[(i + step * n) % len(ring)] for n in range(1, len(ring))) if p != (x, y)),
                    (x, y),
                )
                dx, dy = (other[0] - x) * step, (other[1] - y) * step
                size = math.hypot(dx, dy) or 1
                ways.append((dx / size, dy / size))
            # Ink lies to the right of the way around a contour.
            normal = (-ways[0][1] - ways[1][1], ways[0][0] + ways[1][0])
            size = math.hypot(*normal)
            reach = min(2 / max(size, 0.2), 2.0) / max(size, 0.2) if size else 0
            out[0].append(round(x + grow * normal[0] * reach))
            out[1].append(round(y + 0.4 * grow * normal[1] * reach))
        first = end + 1
    return out


def stem(font, names):
    xs = font.glyph(names.index("bar" if "bar" in names else "79"))[1][2][0]
    return max(xs) - min(xs)


def written_points(ends, on_curve, xs, ys):
    box = struct.pack(">hhhh", min(xs), min(ys), max(xs), max(ys))
    flags, across, along = bytearray(), bytearray(), bytearray()
    x = y = 0
    for on, next_x, next_y in zip(on_curve, xs, ys):
        flag = on
        for step, short, same, out in ((next_x - x, X_SHORT, X_SAME, across), (next_y - y, Y_SHORT, Y_SAME, along)):
            if step == 0:
                flag |= same
            elif abs(step) < 256:
                flag |= short | (same if step > 0 else 0)
                out.append(abs(step))
            else:
                out += struct.pack(">h", step)
        flags.append(flag)
        x, y = next_x, next_y
    head = struct.pack(f">h", len(ends)) + box + struct.pack(f">{len(ends)}H", *ends) + b"\0\0"
    return head + bytes(flags + across + along)


def written_parts(parts, box):
    data = struct.pack(">h", -1) + box
    for flags, index, offset, scale in parts:
        # The words of the hints are gone.
        flags = (flags | WORDS) & ~0x100
        data += struct.pack(">HHhh" if flags & XY else ">HHHH", flags, index, *offset) + scale
    return data


def named(table, weight_name):
    """The name table with `weight_name` in place of the word Bold."""
    _, count, start = struct.unpack(">HHH", table[:6])
    records, words = b"", b""
    for i in range(count):
        *ids, size, at = struct.unpack(">HHHHHH", table[6 + 12 * i : 18 + 12 * i])
        code = "utf-16-be" if ids[0] in (0, 3) else "latin-1"
        word = table[start + at : start + at + size].decode(code).replace("Bold", weight_name).encode(code)
        records += struct.pack(">HHHHHH", *ids, len(word), len(words))
        words += word
    return struct.pack(">HHH", 0, count, 6 + len(records)) + records + words


def padded(data):
    return data + b"\0" * (-len(data) % 4)


def checksum(data):
    data = padded(data)
    return sum(struct.unpack(f">{len(data) // 4}I", data)) & 0xFFFFFFFF


def main():
    regular, bold = Font(sys.argv[1]), Font(sys.argv[2])
    weight = int(sys.argv[4]) if len(sys.argv) > 4 else 500
    share = (weight - 400) / 300
    between = lambda light, heavy: round(light + (heavy - light) * share)
    partners = {name: index for index, name in enumerate(regular.names())}
    names = bold.names()
    grow = (stem(bold, names) - stem(regular, regular.names())) * share / 2
    glyphs, metrics, drawn = [], [], 0
    for index, name in enumerate(names):
        heavy = bold.glyph(index)
        light = regular.glyph(partners[name]) if name in partners else heavy
        lean = regular.metrics[partners.get(name, 0)] if name in partners else bold.metrics[index]
        advance = between(lean[0], bold.metrics[index][0])
        side = between(lean[1], bold.metrics[index][1])
        if not heavy or not light:
            glyphs.append(b"")
        elif heavy[0] == light[0] == "points" and heavy[1][:2] == light[1][:2]:
            ends, on_curve, axes = heavy[1]
            xs, ys = ([between(a, b) for a, b in zip(*pair)] for pair in zip(light[1][2], axes))
            glyphs.append(written_points(ends, on_curve, xs, ys) if ends else b"")
        elif light[0] == "points":
            ends, on_curve, axes = light[1]
            xs, ys = thicker(ends, axes, grow)
            aside = round((advance - lean[0]) / 2)
            xs = [x + aside for x in xs]
            side = min(xs)
            glyphs.append(written_points(ends, on_curve, xs, ys))
            drawn += 1
        elif heavy[0] == "parts":
            parts = [
                (part[0], part[1], tuple(between(a, b) for a, b in zip(thin[2], part[2])), part[3])
                for thin, part in zip(light[1], heavy[1])
            ]
            start = bold.places[index]
            glyphs.append(written_parts(parts, bold.tables["glyf"][start + 2 : start + 10]))
        else:
            start, end = bold.places[index : index + 2]
            glyphs.append(bold.tables["glyf"][start:end])
        metrics.append((advance, side))
    print(f"{len(glyphs)} glyphs, {drawn} of them from the regular font with {grow:.1f} units more ink")

    places, glyf = [0], b""
    for data in glyphs:
        glyf += padded(data)
        places.append(len(glyf))
    tables = {tag: data for tag, data in bold.tables.items() if tag not in ("cvt ", "fpgm", "prep", "gasp")}
    tables["glyf"] = glyf
    tables["loca"] = struct.pack(f">{len(places)}I", *places)
    tables["hmtx"] = b"".join(struct.pack(">Hh", *metric) for metric in metrics)
    tables["hhea"] = bold.tables["hhea"][:34] + struct.pack(">H", len(metrics))
    # No bold bit in the style of the head, and long places.
    head = bytearray(bold.tables["head"])
    head[8:12] = b"\0" * 4
    head[44:46] = b"\0\0"
    head[50:52] = b"\0\1"
    tables["head"] = bytes(head)
    look = bytearray(bold.tables["OS/2"])
    look[4:6] = struct.pack(">H", weight)
    selection = struct.unpack(">H", look[62:64])[0]
    look[62:64] = struct.pack(">H", selection & ~0x20 | 0x40)
    tables["OS/2"] = bytes(look)
    tables["name"] = named(bold.tables["name"], "Medium")

    size = 2 ** (len(tables).bit_length() - 1) * 16
    out = bold.data[:4] + struct.pack(">HHHH", len(tables), size, len(tables).bit_length() - 1, len(tables) * 16 - size)
    at, body = 12 + 16 * len(tables), b""
    for tag in sorted(tables):
        out += struct.pack(">4sIII", tag.encode(), checksum(tables[tag]), at + len(body), len(tables[tag]))
        body += padded(tables[tag])
    font = bytearray(out + body)
    place = font.index(tables["head"][:16], len(out))
    font[place + 8 : place + 12] = struct.pack(">I", (0xB1B0AFBA - checksum(bytes(font))) & 0xFFFFFFFF)
    open(sys.argv[3], "wb").write(font)


if __name__ == "__main__":
    main()
