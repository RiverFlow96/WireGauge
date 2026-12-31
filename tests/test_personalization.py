"""Contrast tests read the exact shipped CSS tokens, not a separate design estimate."""
import re,unittest
from pathlib import Path
CSS=(Path(__file__).resolve().parents[1]/"wiregauge/static/style.css").read_text()

def color_values(selector):
    values={}
    for body in re.findall(re.escape(selector)+r"\{([^{}]+)\}",CSS):
        values.update(re.findall(r"--([a-z-]+):\s*(#[0-9a-fA-F]{3,6})(?=;|\}|$)",body))
    return values

def luminance(color):
    if len(color)==4:color="#"+"".join(c*2 for c in color[1:])
    v=[int(color[i:i+2],16)/255 for i in (1,3,5)]
    v=[c/12.92 if c<=.04045 else ((c+.055)/1.055)**2.4 for c in v]
    return sum(a*b for a,b in zip(v,(.2126,.7152,.0722)))

def contrast(a,b):
    x,y=sorted((luminance(a),luminance(b)))
    return (y+.05)/(x+.05)

class ContrastTests(unittest.TestCase):
    def test_palettes_wcag_aa(self):
        for theme in ("dark","light"):
            for accent in ("radar","ocean","iris","ember"):
                with self.subTest(theme=theme,accent=accent):
                    values=color_values(":root")
                    if theme=="light":values.update(color_values(':root[data-theme="light"]'))
                    if accent!="radar":values.update(color_values(f':root[data-accent="{accent}"]'))
                    if theme=="light" and accent!="radar":values.update(color_values(f':root[data-theme="light"][data-accent="{accent}"]'))
                    for a,b in (("accent","panel"),("accent","sidebar"),("accent","accent-weak"),("action-ink","accent"),("blue","panel")):
                        self.assertGreaterEqual(contrast(values[a],values[b]),4.5,(theme,accent,a,b))
    def test_startup_accessibility_rules(self):
        self.assertIn("prefers-reduced-motion:reduce){#startup-radar{display:none!important",CSS)
        self.assertIn("pointer-events:none",CSS)
        self.assertIn(':root[data-startup="on"]:not([data-motion="reduce"]) #startup-radar',CSS)
