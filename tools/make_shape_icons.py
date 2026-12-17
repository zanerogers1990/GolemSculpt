"""Draws the Shape Builder's icons into assets/icons: tool_shapes.png (the tool: a box and a ball
joined into one), and the tiles that have no prim_* icon: shape_ring.png, shape_prism.png,
shape_tube.png, shape_slot.png, shape_outline.png (a star drawn on a grid, stood up),
shape_turned.png (a profile beside the dashed axis it turns round), shape_pipe.png (an elbow of
pipe with its path dashed down its middle), shape_text.png (two heavy letters) and
shape_picture.png (a framed picture of a hill and a sun).

    python tools/make_shape_icons.py

In the style of the other icons: 128 pixels square, a white outline over a faint fill, hidden edges
dashed, white on clear.
"""
import math
import os

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

SIZE = 128
SUPER = 4
BIG = SIZE * SUPER
STROKE = 7 * SUPER
DASH = 6 * SUPER
FILL = 70
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, '..', 'assets', 'icons')


def s(v):
    return v * SUPER


def outline(mask):
    """A band STROKE wide centred on the edge of a mask, and the faint fill inside it."""
    k = STROKE // 2 // 2 * 2 + 1
    outer = mask.filter(ImageFilter.MaxFilter(k))
    inner = mask.filter(ImageFilter.MinFilter(k))
    return ImageChops.subtract(outer, inner), inner.point(lambda v: v * FILL // 255)


def dashed_arc(draw, box, start, end, width):
    """An elliptical arc from `start` to `end` degrees, dashed."""
    cx, cy = (box[0] + box[2]) / 2, (box[1] + box[3]) / 2
    rx, ry = (box[2] - box[0]) / 2, (box[3] - box[1]) / 2
    steps = 400
    pts = [(cx + rx * math.cos(math.radians(a)), cy + ry * math.sin(math.radians(a)))
           for a in (start + (end - start) * i / steps for i in range(steps + 1))]
    run, on, last = 0.0, True, pts[0]
    for p in pts[1:]:
        run += math.dist(p, last)
        if on:
            draw.line([last, p], fill=255, width=width)
        if run > DASH:
            run, on = 0.0, not on
        last = p


def dashed_line(draw, a, b, width):
    length = math.dist(a, b)
    n = max(1, int(length // DASH))
    for i in range(0, n, 2):
        t0, t1 = i / n, min(1.0, (i + 1) / n)
        draw.line([(a[0] + (b[0] - a[0]) * t0, a[1] + (b[1] - a[1]) * t0),
                   (a[0] + (b[0] - a[0]) * t1, a[1] + (b[1] - a[1]) * t1)], fill=255, width=width)


def save(alpha, name):
    icon = Image.new('RGBA', (SIZE, SIZE), (255, 255, 255, 0))
    icon.putalpha(alpha.resize((SIZE, SIZE), Image.LANCZOS))
    icon.save(os.path.join(OUT, name))


def ring():
    """A flat ring seen from above and in front: a washer with a hole."""
    top_outer = (s(10), s(22), s(118), s(88))
    bottom_outer = (s(10), s(40), s(118), s(106))
    hole = (s(36), s(42), s(92), s(68))
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    d.ellipse(bottom_outer, fill=255)
    d.rectangle((s(10), s(55), s(118), s(73)), fill=255)
    d.ellipse(top_outer, fill=255)
    d.ellipse(hole, fill=0)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    # The top face's front edge, where it turns down into the side.
    d.arc(top_outer, 0, 180, fill=255, width=STROKE)
    # Through the hole: the far side's inner wall going down, its bottom hidden.
    dashed_arc(d, (s(36), s(56), s(92), s(82)), 200, 340, STROKE * 3 // 4)
    alpha = ImageChops.lighter(ImageChops.lighter(band, fill), lines)
    save(alpha, 'shape_ring.png')


def tool():
    """A box with a ball joined at its top corner: shapes that add into one."""
    # The box, a little turned: front face, top face, right face.
    f = [(s(16), s(62)), (s(62), s(62)), (s(62), s(110)), (s(16), s(110))]
    top = [(s(16), s(62)), (s(36), s(46)), (s(82), s(46)), (s(62), s(62))]
    right = [(s(62), s(62)), (s(82), s(46)), (s(82), s(94)), (s(62), s(110))]
    ball = (s(58), s(12), s(116), s(70))
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    for poly in (f, top, right):
        d.polygon(poly, fill=255)
    d.ellipse(ball, fill=255)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    # The box's own front edges.
    d.line([f[0], f[1], f[2]], fill=255, width=STROKE, joint='curve')
    d.line([f[1], (s(72), s(54))], fill=255, width=STROKE)
    # The ball's top a little brighter: a faint highlight.
    shine = Image.new('L', (BIG, BIG), 0)
    ImageDraw.Draw(shine).ellipse((s(72), s(20), s(96), s(36)), fill=60)
    shine = shine.filter(ImageFilter.GaussianBlur(s(3)))
    alpha = ImageChops.lighter(ImageChops.lighter(ImageChops.add(fill, shine), band), lines)
    save(alpha, 'tool_shapes.png')


def prism():
    """A hexagonal prism standing up: a flat hexagon on top, three side faces in front."""
    cx, top_y, bottom_y, rx, ry = 64, 34, 98, 52, 20
    hexagon = [(cx + rx * math.cos(math.radians(a)), y + ry * math.sin(math.radians(a)))
               for a in range(0, 360, 60) for y in [top_y]]
    lower = [(x, y + bottom_y - top_y) for x, y in hexagon]
    big = lambda pts: [(s(x), s(y)) for x, y in pts]
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    d.polygon(big(hexagon), fill=255)
    d.polygon(big(lower), fill=255)
    d.polygon(big([hexagon[0], hexagon[3], lower[3], lower[0]]), fill=255)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    # The top's front edges, and the side faces' upright edges in front.
    d.line(big([hexagon[0], hexagon[1], hexagon[2], hexagon[3]]), fill=255, width=STROKE, joint='curve')
    for i in (1, 2):
        d.line(big([hexagon[i], lower[i]]), fill=255, width=STROKE)
    alpha = ImageChops.lighter(ImageChops.lighter(band, fill), lines)
    save(alpha, 'shape_prism.png')


def tube():
    """A pipe standing up: open at the top, its inner wall going down into the dark."""
    top = (s(18), s(14), s(110), s(48))
    bottom = (s(18), s(80), s(110), s(114))
    hole = (s(34), s(20), s(94), s(42))
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    d.ellipse(bottom, fill=255)
    d.rectangle((s(18), s(31), s(110), s(97)), fill=255)
    d.ellipse(top, fill=255)
    d.ellipse(hole, fill=0)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    d.arc(top, 0, 180, fill=255, width=STROKE)
    # The bottom's far edge, seen through the hole.
    dashed_arc(d, (s(34), s(76), s(94), s(98)), 200, 340, STROKE * 3 // 4)
    alpha = ImageChops.lighter(ImageChops.lighter(band, fill), lines)
    save(alpha, 'shape_tube.png')


def slot():
    """A long round-ended slot, lying flat: a stadium with depth."""
    def stadium(d, y0, y1, fill_value):
        d.ellipse((s(10), s(y0), s(10) + (s(y1) - s(y0)), s(y1)), fill=fill_value)
        d.ellipse((s(118) - (s(y1) - s(y0)), s(y0), s(118), s(y1)), fill=fill_value)
        d.rectangle((s(10) + (s(y1) - s(y0)) // 2, s(y0), s(118) - (s(y1) - s(y0)) // 2, s(y1)), fill=fill_value)
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    stadium(d, 46, 96, 255)
    stadium(d, 32, 82, 255)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    r = 25
    # The top face's front edge: the near straight and the two near half-round ends.
    d.arc((s(10), s(32), s(10 + 2 * r), s(82)), 90, 180, fill=255, width=STROKE)
    d.arc((s(118 - 2 * r), s(32), s(118), s(82)), 0, 90, fill=255, width=STROKE)
    d.line([(s(10 + r), s(82)), (s(118 - r), s(82))], fill=255, width=STROKE)
    alpha = ImageChops.lighter(ImageChops.lighter(band, fill), lines)
    save(alpha, 'shape_slot.png')


def drawn_outline():
    """An L bracket stood up from its outline: the top face and the walls under it."""
    top = [(18, 18), (96, 18), (96, 46), (52, 46), (52, 96), (18, 96)]
    shift = (12, 14)
    big = lambda pts: [(s(x), s(y)) for x, y in pts]
    low = [(x + shift[0], y + shift[1]) for x, y in top]
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    d.polygon(big(low), fill=255)
    for i in range(len(top)):
        a, b = top[i], top[(i + 1) % len(top)]
        d.polygon(big([a, b, low[(i + 1) % len(top)], low[i]]), fill=255)
    d.polygon(big(top), fill=255)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    d.line(big(top + [top[0]]), fill=255, width=STROKE, joint='curve')
    for i in (2, 3, 4):
        d.line(big([top[i], low[i]]), fill=255, width=STROKE)
    alpha = ImageChops.lighter(ImageChops.lighter(band, fill), lines)
    save(alpha, 'shape_outline.png')


def turned():
    """A vase turned on a lathe: its profile on the right of a dashed axis, the solid behind it."""
    profile = [(64, 12), (82, 12), (90, 24), (82, 44), (100, 70), (104, 92), (92, 112), (64, 112)]
    mirror = [(128 - x, y) for x, y in reversed(profile)]
    big = lambda pts: [(s(x), s(y)) for x, y in pts]
    solid = Image.new('L', (BIG, BIG), 0)
    ImageDraw.Draw(solid).polygon(big(profile + mirror), fill=255)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    dashed_line(d, (s(64), s(4)), (s(64), s(124)), STROKE * 3 // 4)
    # The rims, seen a little from above.
    d.arc((s(46), s(6), s(82), s(18)), 0, 180, fill=255, width=STROKE * 3 // 4)
    d.arc((s(36), s(104), s(92), s(118)), 0, 180, fill=255, width=STROKE * 3 // 4)
    alpha = ImageChops.lighter(ImageChops.lighter(band, fill), lines)
    save(alpha, 'shape_turned.png')


def pipe():
    """An elbow of pipe: along the bottom, round a bend and up, open at the top."""
    w, bend = 20, 32
    cx, cy = 58, 62
    run_y, up_x, top_y, left_x = cy + bend, cx + bend, 30, 16
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    # The bend: a quarter of a ring, from the upright run round to the level one.
    d.pieslice((s(cx - bend - w), s(cy - bend - w), s(cx + bend + w), s(cy + bend + w)), 0, 90, fill=255)
    d.ellipse((s(cx - bend + w), s(cy - bend + w), s(cx + bend - w), s(cy + bend - w)), fill=0)
    d.rectangle((s(left_x), s(run_y - w), s(cx), s(run_y + w)), fill=255)
    d.rectangle((s(up_x - w), s(top_y), s(up_x + w), s(cy)), fill=255)
    # Its far end, turned a little towards us, and the open end at the top.
    d.ellipse((s(left_x - 6), s(run_y - w), s(left_x + 6), s(run_y + w)), fill=255)
    top = (s(up_x - w), s(top_y - 11), s(up_x + w), s(top_y + 11))
    d.ellipse(top, fill=255)
    d.ellipse((s(up_x - w + 8), s(top_y - 5), s(up_x + w - 8), s(top_y + 5)), fill=0)
    band, fill = outline(solid)
    lines = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(lines)
    # The open end's near rim, where it turns down into the side.
    d.arc(top, 0, 180, fill=255, width=STROKE)
    # The path it follows, down its middle.
    dashed_line(d, (s(left_x + 8), s(run_y)), (s(cx), s(run_y)), STROKE * 3 // 4)
    dashed_arc(d, (s(cx - bend), s(cy - bend), s(cx + bend), s(cy + bend)), 90, 0, STROKE * 3 // 4)
    dashed_line(d, (s(up_x), s(cy)), (s(up_x), s(top_y + 14)), STROKE * 3 // 4)
    alpha = ImageChops.lighter(ImageChops.lighter(band, fill), lines)
    save(alpha, 'shape_pipe.png')


def text():
    """Words as a shape: two heavy letters, a capital and a small one."""
    font = None
    for name in ('ariblk.ttf', 'arialbd.ttf', 'DejaVuSans-Bold.ttf'):
        try:
            font = ImageFont.truetype(name, s(84))
            break
        except OSError:
            pass
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    if font is None:
        # No heavy font here: a block T stands in.
        d.rectangle((s(22), s(26), s(106), s(50)), fill=255)
        d.rectangle((s(52), s(26), s(76), s(104)), fill=255)
    else:
        left, top, right, bottom = d.textbbox((0, 0), 'Ab', font=font)
        d.text(((BIG - (right - left)) / 2 - left, (BIG - (bottom - top)) / 2 - top), 'Ab', font=font, fill=255)
    band, fill = outline(solid)
    save(ImageChops.lighter(band, fill), 'shape_text.png')


def picture():
    """A picture as a shape: a frame with a hill and a sun in it."""
    frame = (s(12), s(22), s(116), s(106))
    solid = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(solid)
    d.rounded_rectangle(frame, radius=s(9), fill=255)
    band, _ = outline(solid)
    inside = Image.new('L', (BIG, BIG), 0)
    d = ImageDraw.Draw(inside)
    # The hills, solid as the shape the picture makes, and the sun over them.
    d.polygon([(s(20), s(98)), (s(50), s(56)), (s(68), s(80)), (s(82), s(64)), (s(108), s(98))], fill=255)
    d.ellipse((s(78), s(32), s(100), s(54)), fill=255)
    inside = ImageChops.multiply(inside, solid.filter(ImageFilter.MinFilter(STROKE // 2 * 2 + 1)))
    edge, fill = outline(inside)
    alpha = ImageChops.lighter(ImageChops.lighter(band, edge), fill)
    save(alpha, 'shape_picture.png')


if __name__ == '__main__':
    ring()
    tool()
    prism()
    tube()
    slot()
    drawn_outline()
    turned()
    pipe()
    text()
    picture()
