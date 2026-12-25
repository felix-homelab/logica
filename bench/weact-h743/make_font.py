"""Draws the display's letters and writes them to weact_h743/font.h.

The letters are our own, drawn dot by dot below: seven rows above the line and up to two under it.
The small size is exactly that, so that every stroke is sharp. The large size is twice as big, with
the steps of its slopes smoothed. Usage: python3 make_font.py
"""

DRAWN = """
0 .###. #...# #...# #...# #...# #...# .###.
1 ..#.. .##.. ..#.. ..#.. ..#.. ..#.. .###.
2 .###. #...# ....# ...#. ..#.. .#... #####
3 .###. #...# ....# ..##. ....# #...# .###.
4 ...#. ..##. .#.#. #..#. ##### ...#. ...#.
5 ##### #.... ####. ....# ....# #...# .###.
6 .###. #.... #.... ####. #...# #...# .###.
7 ##### ....# ...#. ...#. ..#.. ..#.. ..#..
8 .###. #...# #...# .###. #...# #...# .###.
9 .###. #...# #...# .#### ....# ....# .###.
A .###. #...# #...# ##### #...# #...# #...#
B ####. #...# #...# ####. #...# #...# ####.
C .###. #...# #.... #.... #.... #...# .###.
D ####. #...# #...# #...# #...# #...# ####.
E ##### #.... #.... ####. #.... #.... #####
F ##### #.... #.... ####. #.... #.... #....
G .###. #...# #.... #.### #...# #...# .###.
H #...# #...# #...# ##### #...# #...# #...#
I ### .#. .#. .#. .#. .#. ###
J ..### ...#. ...#. ...#. ...#. #..#. .##..
K #...# #..#. #.#.. ##... #.#.. #..#. #...#
L #.... #.... #.... #.... #.... #.... #####
M #...# ##.## #.#.# #.#.# #...# #...# #...#
N #...# ##..# ##..# #.#.# #..## #..## #...#
O .###. #...# #...# #...# #...# #...# .###.
P ####. #...# #...# ####. #.... #.... #....
Q .###. #...# #...# #...# #.#.# #..#. .##.#
R ####. #...# #...# ####. #.#.. #..#. #...#
S .#### #.... #.... .###. ....# ....# ####.
T ##### ..#.. ..#.. ..#.. ..#.. ..#.. ..#..
U #...# #...# #...# #...# #...# #...# .###.
V #...# #...# #...# .#.#. .#.#. .#.#. ..#..
W #...# #...# #...# #.#.# #.#.# ##.## #...#
X #...# #...# .#.#. ..#.. .#.#. #...# #...#
Y #...# #...# .#.#. ..#.. ..#.. ..#.. ..#..
Z ##### ....# ...#. ..#.. .#... #.... #####
a ..... ..... .###. ....# .#### #...# .####
b #.... #.... ####. #...# #...# #...# ####.
c .... .... .### #... #... #... .###
d ....# ....# .#### #...# #...# #...# .####
e ..... ..... .###. #...# ##### #.... .###.
f .## #.. ### #.. #.. #.. #..
g ..... ..... .#### #...# #...# #...# .#### ....# .###.
h #.... #.... ####. #...# #...# #...# #...#
i # . # # # # #
j ..# ... ..# ..# ..# ..# ..# ..# ##.
k #... #... #..# #.#. ##.. #.#. #..#
l # # # # # # #
m ..... ..... ##.#. #.#.# #.#.# #.#.# #.#.#
n ..... ..... ####. #...# #...# #...# #...#
o ..... ..... .###. #...# #...# #...# .###.
p ..... ..... ####. #...# #...# #...# ####. #.... #....
q ..... ..... .#### #...# #...# #...# .#### ....# ....#
r .... .... #.## ##.. #... #... #...
s .... .... .### #... .##. ...# ###.
t .#. .#. ### .#. .#. .#. .##
u ..... ..... #...# #...# #...# #...# .####
v ..... ..... #...# #...# #...# .#.#. ..#..
w ..... ..... #...# #.#.# #.#.# #.#.# .#.#.
x ..... ..... #...# .#.#. ..#.. .#.#. #...#
y ..... ..... #...# #...# #...# #...# .#### ....# .###.
z .... .... #### ...# .##. #... ####
. . . . . . . #
, .. .. .. .. .. .. .# .# #.
: . . # . . . #
! # # # # # . #
- ... ... ... ### ... ... ...
+ ..... ..... ..#.. ..#.. ##### ..#.. ..#..
/ ...# ...# ..#. ..#. .#.. .#.. #... #...
% ##..# ##..# ...#. ..#.. .#... #..## #..##
? .###. #...# ....# ...#. ..#.. ..... ..#..
"""
LETTERS = {line[0]: [[dot == "#" for dot in row] for row in line[2:].split(" ")] for line in DRAWN.strip().split("\n")}
for letter, rows in LETTERS.items():
    assert len(rows) >= 7 and len({len(row) for row in rows}) == 1, letter
    rows += [[False] * len(rows[0]) for _ in range(9 - len(rows))]
LETTERS[" "] = [[False] * 2 for _ in range(9)]


def double(rows):
    """Twice the size; a corner between two equal neighbours takes their colour (Scale2x)."""
    height, width = len(rows), len(rows[0])

    def at(y, x):
        return 0 <= y < height and 0 <= x < width and rows[y][x]

    out = [[False] * (2 * width) for _ in range(2 * height)]
    for y in range(height):
        for x in range(width):
            up, down, left, right = at(y - 1, x), at(y + 1, x), at(y, x - 1), at(y, x + 1)
            same = up == down or left == right
            out[2 * y][2 * x] = up if left == up and not same else at(y, x)
            out[2 * y][2 * x + 1] = up if right == up and not same else at(y, x)
            out[2 * y + 1][2 * x] = down if left == down and not same else at(y, x)
            out[2 * y + 1][2 * x + 1] = down if right == down and not same else at(y, x)
    return out


def small(rows):
    """One dot of space after a letter; the line's top is two dots above the letters."""
    width = len(rows[0]) + 1
    return width, [0] * width * 2 + [15 * dot for row in rows for dot in [*row, False]] + [0] * width


def large(rows):
    width = 2 * len(rows[0])
    big = double(double(double(rows)))  # eight times, then four by four dots become one shade
    shades = []
    for y in range(18):
        for x in range(width):
            shades.append(round(sum(sum(big[4 * y + v][4 * x : 4 * x + 4]) for v in range(4)) * 15 / 16))
        shades += [0, 0]
    return width + 2, [0] * (width + 2) * 3 + shades + [0] * (width + 2)


def table(name, draw, height):
    glyphs, shades = [], []
    for code in range(32, 127):
        dots, values = draw(LETTERS.get(chr(code), LETTERS["?"]))
        assert len(values) == dots * height
        glyphs.append((len(shades), dots))
        values += [0] * (len(values) % 2)
        shades += [values[i] << 4 | values[i + 1] for i in range(0, len(values), 2)]
    lines = [f"const Glyph {name}_GLYPHS[] = {{"]
    lines += ["    " + " ".join(f"{{{at}, {dots}}}," for at, dots in glyphs[i : i + 8]) for i in range(0, len(glyphs), 8)]
    lines += ["};", f"const uint8_t {name}_SHADES[] = {{"]
    lines += ["    " + " ".join(f"0x{v:02X}," for v in shades[i : i + 16]) for i in range(0, len(shades), 16)]
    lines += ["};", f"const Face {name} = {{{name}_GLYPHS, {name}_SHADES, {height}}};", ""]
    return lines


text = """// The display's letters, made by ../make_font.py from drawings of our own: do not edit by hand. Two
// sizes, from ' ' to '~', 16 shades a dot, two dots in a byte, row by row from the top.

#pragma once

#include <stdint.h>

namespace font {

struct Glyph {
  uint16_t at;    // its first byte
  uint8_t width;  // in dots, with the space to its neighbours
};

struct Face {
  const Glyph* glyphs;
  const uint8_t* shades;
  uint8_t height;
};

constexpr char FIRST = ' ';
constexpr char LAST = '~';

"""
if __name__ == "__main__":
    lines = table("SMALL", small, 12) + table("LARGE", large, 22)
    with open("weact_h743/font.h", "w") as file:
        file.write(text + "\n".join(lines) + "\n}  // namespace font\n")
