"""Render Design's Flow vector at Windows shell sizes (PyMuPDF and Pillow)."""
from pathlib import Path
import fitz
import io
from PIL import Image
root = Path(__file__).parent
doc = fitz.open(root / "mark.svg")
page = doc[0]
scale = 512 / page.rect.width
pixmap = page.get_pixmap(matrix=fitz.Matrix(scale,scale),alpha=True)
image = Image.open(io.BytesIO(pixmap.tobytes())).convert("RGBA")
image.save(root / "mark.ico", sizes=[(i,i) for i in [16,20,24,32,40,48,64,128,256]])
for name,w,h,size in [("mark",192,192,132),("side",328,628,166)]:
    panel=Image.new("RGB",(w,h),"#f3f3f3")
    badge=image.resize((size,size),Image.Resampling.LANCZOS)
    panel.paste(badge,((w-size)//2,(h-size)//2),badge)
    panel.save(root / f"setup-{name}.bmp")
