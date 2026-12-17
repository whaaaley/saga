#!/usr/bin/env python3
# Shifts each icon in assets/icons/ by the eighth-pixel offset that renders it sharpest at the size the window draws
# it, scored as the components package's icon-sharpness tool scores a browser sheet. Run it from the repository root.

import re
import subprocess
import sys
from io import BytesIO
from pathlib import Path

from PIL import Image

# A smaller gain than this is too slight to see, and shifting an icon for it only risks moving it off center.
MIN_GAIN = 0.1

# The size in pixels the window draws each icon at most, at the output's scale of 1. The spinner turns, so no shift
# holds still, and the search icon draws at 32px, whose strokes are wide enough that a shift barely shows.
SIZES = {
  'check-circle-fill.svg': 18,
  'circle.svg': 18,
  'x-circle.svg': 18,
  'lock.svg': 18,
  'warning-circle.svg': 16,
  'bell.svg': 16,
  'terminal-window.svg': 14,
  'robot.svg': 14,
  'user.svg': 14,
  'prohibit.svg': 14,
  'warning.svg': 18,
  'hand.svg': 18,
  'check-circle.svg': 18,
  'flag-checkered.svg': 18,
  'x.svg': 14,
}

STEPS = [0, 0.125, 0.25, 0.375, 0.5, -0.375, -0.25, -0.125]

# The wrapper a previous run added, so a rerun measures the original glyph rather than shifting it twice.
SHIFTED_PATTERN = re.compile(r'<g transform="translate\([^)]*\)">(.*)</g></svg>$', re.S)


def unshifted(text):
  found = SHIFTED_PATTERN.search(text)
  if not found:
    return text
  return text[: found.start()] + found.group(1) + '</svg>'


def shifted(text, x, y, size):
  # The viewBox is 256 units wide, so one pixel at `size` is 256 / size units.
  scale = 256 / size
  head, body = text.split('>', 1)
  body = body.removesuffix('</svg>')
  return f'{head}><g transform="translate({x * scale:g} {y * scale:g})">{body}</g></svg>'


def score(text, size, x, y):
  # The glyph is drawn white on black with a pixel of margin, so the shift never pushes ink off the canvas.
  framed = shifted(text, x, y, size).replace('fill="currentColor"', 'fill="#fff"')
  svg = framed.replace('<svg ', f'<svg width="{size}" height="{size}" ', 1)
  png = subprocess.run(['rsvg-convert', '--background-color=black'], input=svg.encode(), capture_output=True, check=True).stdout
  ink = 0.0
  soft = 0.0
  for value in Image.open(BytesIO(png)).convert('L').getdata():
    a = value / 255
    ink += a
    soft += 4 * a * (1 - a)
  return 1 - soft / ink if ink else -9


def best(text, size):
  start = score(text, size, 0, 0)
  found = (start, 0, 0)
  for x in STEPS:
    for y in STEPS:
      tried = score(text, size, x, y)
      reach = abs(x) + abs(y)
      if tried > found[0] or (tried == found[0] and reach < abs(found[1]) + abs(found[2])):
        found = (tried, x, y)
  if found[0] - start < MIN_GAIN:
    return None
  return found[1], found[2]


def main():
  folder = Path('assets/icons')
  for name, size in SIZES.items():
    path = folder / name
    # Phosphor's files end with no newline, so an icon left unshifted is written back byte for byte.
    text = unshifted(path.read_text())
    offset = best(text, size)
    if offset:
      path.write_text(shifted(text, offset[0], offset[1], size))
      print(f'{name} at {size}px: shifted {offset[0]:g}, {offset[1]:g}')
    else:
      path.write_text(text)
      print(f'{name} at {size}px: unshifted')


if __name__ == '__main__':
  sys.exit(main())
