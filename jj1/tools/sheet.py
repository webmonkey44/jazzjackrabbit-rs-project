#!/usr/bin/env python3
"""Contact sheet of PNG frames: sheet.py OUT.png cols f1.png f2.png ..."""
import sys
from PIL import Image, ImageDraw
out, cols, files = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
ims = [Image.open(f).convert('RGB') for f in files]
w, h = 320, 200
rows = (len(ims) + cols - 1) // cols
sheet = Image.new('RGB', (cols * w, rows * (h + 12)), (40, 40, 40))
d = ImageDraw.Draw(sheet)
for i, (im, f) in enumerate(zip(ims, files)):
    x, y = (i % cols) * w, (i // cols) * (h + 12)
    sheet.paste(im.resize((w, h)), (x, y + 12))
    d.text((x + 2, y), f.split('/')[-1], fill=(255, 255, 0))
sheet.save(out)
