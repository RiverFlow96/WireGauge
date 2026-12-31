"""Validate Waybar example using GTK 3 and Pango's own parsers (display not needed)."""
from pathlib import Path
import ctypes as C
import ctypes.util
import html
import json
import re
import unittest

ROOT = Path(__file__).resolve().parents[1]
CSS = ROOT / "packaging/waybar/style.css"
CONFIG = ROOT / "packaging/waybar/config.jsonc"


def module():
    raw = "\n".join(line for line in CONFIG.read_text().splitlines() if not line.strip().startswith("//"))
    return json.loads(raw)["custom/wiregauge"]


def luminance(hex_color):
    channels=[int(hex_color[i:i+2],16)/255 for i in (1,3,5)]
    channels=[x/12.92 if x<=0.04045 else ((x+0.055)/1.055)**2.4 for x in channels]
    return sum(a*b for a,b in zip(channels,(.2126,.7152,.0722)))


class WaybarDesign(unittest.TestCase):
    def test_brand_tokens_and_isolation(self):
        style = CSS.read_text()
        # The final Radar theme overrides the old blue design. Reuse its actual tokens.
        app = (ROOT/"wiregauge/static/style.css").read_text()
        radar = re.search(r":root\{--bg:#111614;([^}]+)\}", app).group(1)
        tokens=dict(re.findall(r"--([\w-]+):([^;]+)",radar))
        for name in ("panel","text","border","sub","accent","orange","input","blue"):
            self.assertIn(tokens[name], style)
        for selectors in re.findall(r"([^{}]+)\{[^{}]*\}",re.sub(r"/\*.*?\*/","",style,flags=re.S)):
            self.assertTrue(selectors.strip().startswith("#custom-wiregauge"),selectors)
        for fg in (tokens["text"],tokens["accent"],tokens["orange"],tokens["blue"],tokens["sub"]):
            contrast=(luminance(fg)+.05)/(luminance(tokens["panel"])+.05)
            self.assertGreaterEqual(contrast,4.5,fg)

    def test_config_is_plain_data_with_static_markup(self):
        d=module()
        self.assertEqual(d["return-type"],"json")
        self.assertTrue(d["escape"] and d["tooltip"])
        self.assertGreaterEqual(d["interval"],2)
        self.assertFalse(d["exec-on-event"])
        self.assertEqual(d["exec"],'"$HOME/.local/bin/wiregauge" waybar')
        self.assertNotIn("on-click",d)
        self.assertEqual(d["format"].count("{text}"),1)
        self.assertIn("#adf169",d["format"])
        # Values remain the same JSON text produced by the CLI; only format
        # adds the static radar mark. Never turn escape off for dynamic content.
        rendered=d["format"].replace("{text}",html.escape("↓ 12.4 Mbps  ↑ 2.1 Mbps"))
        self.assertIn("↓ 12.4 Mbps  ↑ 2.1 Mbps",rendered)

    def test_gtk3_and_pango_parse(self):
        libraries={name:ctypes.util.find_library(name) for name in ("gtk-3","pango-1.0","glib-2.0","gobject-2.0")}
        if not all(libraries.values()):
            self.skipTest("GTK/Pango runtime unavailable")
        gtk,pango,glib,gobject=(C.CDLL(libraries[x]) for x in ("gtk-3","pango-1.0","glib-2.0","gobject-2.0"))
        gtk.gtk_init_check.argtypes=[C.c_void_p,C.c_void_p];gtk.gtk_init_check.restype=C.c_int
        gtk.gtk_init_check(None,None) # expected false on a headless runner
        gtk.gtk_css_provider_new.restype=C.c_void_p
        gtk.gtk_css_provider_load_from_data.argtypes=[C.c_void_p,C.c_char_p,C.c_ssize_t,C.POINTER(C.c_void_p)]
        gtk.gtk_css_provider_load_from_data.restype=C.c_int
        glib.g_error_free.argtypes=[C.c_void_p]
        gobject.g_object_unref.argtypes=[C.c_void_p]
        p=gtk.gtk_css_provider_new()
        error=C.c_void_p();raw=CSS.read_bytes()
        try:
            good=gtk.gtk_css_provider_load_from_data(p,raw,len(raw),C.byref(error))
            self.assertTrue(good and not error.value, "GTK 3 refused module CSS")
        finally:
            if error.value:glib.g_error_free(error)
            gobject.g_object_unref(p)
        pango.pango_parse_markup.argtypes=[C.c_char_p,C.c_int,C.c_uint,C.POINTER(C.c_void_p),C.POINTER(C.c_void_p),C.POINTER(C.c_uint),C.POINTER(C.c_void_p)]
        pango.pango_parse_markup.restype=C.c_int
        pango.pango_attr_list_unref.argtypes=[C.c_void_p]
        glib.g_free.argtypes=[C.c_void_p]
        expected="↓ 12.4 Mbps  ↑ 2.1 Mbps"
        markup=module()["format"].replace("{text}",html.escape(expected)).encode()
        attrs=C.c_void_p();plain=C.c_void_p();error=C.c_void_p()
        try:
            good=pango.pango_parse_markup(markup,len(markup),0,C.byref(attrs),C.byref(plain),None,C.byref(error))
            self.assertTrue(good and not error.value,"Pango refused the static format")
            self.assertEqual(C.string_at(plain).decode(),"◎  "+expected)
        finally:
            if attrs.value:pango.pango_attr_list_unref(attrs)
            if plain.value:glib.g_free(plain)
            if error.value:glib.g_error_free(error)


if __name__=="__main__":
    unittest.main(verbosity=2)
