"""The app's logo: a hand-cut white splotch of rounded rays on terracotta, two of whose rays run on
through thin necks into smaller splotches of their own (a lead and its workers).

Writes logo.svg (the square tile: icon.png and the legacy launcher icons), logo-round.svg (the round
launcher icon) and logo-mark.svg (the white mark alone, the adaptive icon's foreground, inside the 66-unit
safe zone of its 108). render.sh runs this, then rasterises the SVGs.
"""
import math
import os


def ray(cx, cy, ang, L, b, r, bend=0.0):
    a = math.radians(ang)
    dx, dy = math.cos(a), math.sin(a)
    px, py = -dy, dx
    tx, ty = cx + dx * L, cy + dy * L
    mx, my = cx + dx * L * 0.5 + px * bend, cy + dy * L * 0.5 + py * bend
    hw = (b + r) / 2
    p0 = (cx + px * b, cy + py * b)
    c0 = (mx + px * hw, my + py * hw)
    p1 = (tx + px * r, ty + py * r)
    p2 = (tx - px * r, ty - py * r)
    c1 = (mx - px * hw, my - py * hw)
    p3 = (cx - px * b, cy - py * b)
    f = lambda p: f"{p[0]:.3f} {p[1]:.3f}"
    return (f"M{f(p0)} Q{f(c0)} {f(p1)} A{r:.3f} {r:.3f} 0 0 0 {f(p2)} "
            f"Q{f(c1)} {f(p3)} Z")


def blob(cx, cy, r):
    return (f"M{cx - r:.3f} {cy:.3f} a{r:.3f} {r:.3f} 0 1 0 {2 * r:.3f} 0 "
            f"a{r:.3f} {r:.3f} 0 1 0 {-2 * r:.3f} 0 Z")


M = (-0.24, -0.06)
MAIN = [  # angle, length, base half-width, tip radius, bend
    (-106, 0.60, 0.10, 0.080, 0.03),
    (-70, 0.50, 0.11, 0.088, -0.04),
    (2, 0.54, 0.10, 0.082, 0.03),
    (74, 0.56, 0.10, 0.082, 0.03),
    (110, 0.64, 0.09, 0.072, -0.02),
    (148, 0.50, 0.11, 0.090, 0.04),
    (183, 0.62, 0.09, 0.074, -0.03),
    (218, 0.52, 0.11, 0.090, 0.02),
    (250, 0.60, 0.10, 0.080, -0.03),
]
# The splotches the necks run into: centre, body radius, rays, neck bow.
CHILDREN = [
    ((0.50, 0.50), 0.10, [
        (-75, 0.25, 0.062, 0.050, 0.015),
        (-15, 0.27, 0.058, 0.046, -0.02),
        (45, 0.22, 0.062, 0.050, 0.015),
        (105, 0.26, 0.058, 0.046, -0.015),
        (170, 0.20, 0.062, 0.050, 0.02),
    ], 0.04),
    ((0.56, -0.52), 0.075, [
        (-110, 0.18, 0.050, 0.040, 0.01),
        (-40, 0.20, 0.046, 0.038, -0.015),
        (25, 0.17, 0.050, 0.040, 0.01),
        (95, 0.19, 0.046, 0.038, -0.01),
    ], -0.03),
]


def mark():
    paths = [ray(*M, *r) for r in MAIN]
    paths.append(blob(*M, 0.21))
    for (cx, cy), body, rays, bow in CHILDREN:
        # a ray of the main splotch that tapers into a thin neck and runs on into the child
        dist = math.hypot(cx - M[0], cy - M[1])
        ang = math.degrees(math.atan2(cy - M[1], cx - M[0]))
        paths.append(ray(*M, ang, dist, 0.11, 0.024, bow))
        paths += [ray(cx, cy, a, L, b * 1.2, r * 1.2, k) for a, L, b, r, k in rays]
        paths.append(blob(cx, cy, body))
    return " ".join(paths)


TERRA = "#C9603A"  # the app's --accent
SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="{box}" width="{size}" height="{size}">\n{body}</svg>\n'


def write(name, box, size, body):
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), name), "w") as f:
        f.write(SVG.format(box=box, size=size, body=body))


d = mark()
art = f'<path fill="#FFFFFF" transform="scale(0.84)" d="{d}"/>\n'
write("logo.svg", "-1 -1 2 2", 1024, f'<rect x="-1" y="-1" width="2" height="2" rx="0.44" fill="{TERRA}"/>\n' + art)
write("logo-round.svg", "-1 -1 2 2", 1024, f'<circle r="1" fill="{TERRA}"/>\n' + art)
# The safe zone is a circle of 33 around the centre; the mark reaches about 0.95 of its unit square.
write("logo-mark.svg", "-54 -54 108 108", 108, f'<path fill="#FFFFFF" transform="scale(34.5)" d="{d}"/>\n')
