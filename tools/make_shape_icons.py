"""Draws the Shape Builder's icons into assets/icons: tool_shapes.png (the tool: a box and a ball
joined into one) and shape_ring.png (the Ring tile; the other tiles use the prim_* icons).

    python tools/make_shape_icons.py

In the style of the other icons: 128 pixels square, a white outline over a faint fill, hidden edges
dashed, white on clear.
"""
import math
import os

from PIL import Image, ImageChops, ImageDraw, ImageFilter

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


ring()
tool()
