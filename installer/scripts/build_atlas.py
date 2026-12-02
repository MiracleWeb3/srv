#!/usr/bin/env python3
"""SRV Arcade Hybrid PixelLab v2 + Offline AAP-64 Pixel-Art Atlas Builder.

Builds `/root/srv/installer/src/assets/hd_atlas.bin` (SHDA format, 140 entries):
  - 0..51   : 52 theme-matched sprites (harmonized to AAP-64, portraits kept rich)
  - 52..115 : 16 x 4-frame sprite & object-state animations (PixelLab v3 OR offline fallback)
  - 116..139: 6 x 4-tile seamless terrain tilesets with 45-deg transitions (PixelLab OR offline fallback)

Usage:
  # Hybrid mode (uses PixelLab v2 when PIXELLAB_API_KEY is set, falls back gracefully on 402/429/budget):
  PIXELLAB_API_KEY=... python3 installer/scripts/build_atlas.py --budget 26

  # 100% Offline mode (zero API calls, full AAP-64 palette lock + procedural animations & tilesets):
  python3 installer/scripts/build_atlas.py --offline

  # Smoke test only 1 sprite + 1 tileset on PixelLab before running full batch:
  PIXELLAB_API_KEY=... python3 installer/scripts/build_atlas.py --smoke --budget 2
"""

import argparse
import base64
import io
import json
import math
import os
import struct
import sys
import time
import urllib.error
import urllib.request
from PIL import Image

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
ATLAS_BIN = os.path.join(REPO_ROOT, "installer", "src", "assets", "hd_atlas.bin")
CACHE_DIR = os.path.join(REPO_ROOT, "installer", "assets_cache")
BASE_BACKUP = os.path.join(CACHE_DIR, "base_52_snapshot.bin")

PIXELLAB_BASE = "https://api.pixellab.ai/v2"

# Authentic Lospec AAP-64 64-color master pixel-art palette (Adigun A. Polack)
AAP64_HEX = [
    "#060608", "#141013", "#3b1725", "#73172d", "#b4202a", "#df3e23", "#fa6a0a", "#f9a31b",
    "#ffd541", "#fffc40", "#d6f264", "#9cdb43", "#59c135", "#14a02e", "#1a7a3e", "#24523b",
    "#122020", "#143464", "#285cc4", "#249fde", "#20d6c7", "#a6fcdb", "#ffffff", "#fef3c0",
    "#fad6b8", "#f5a097", "#e86a73", "#bc4a9b", "#793a80", "#403353", "#242234", "#221c1a",
    "#322b28", "#71413b", "#bb7547", "#dba463", "#f4d29c", "#dae0ea", "#b3b9d1", "#8b93af",
    "#6d758d", "#4a5462", "#333941", "#422433", "#5b3138", "#8e5252", "#ba756a", "#e9b5a3",
    "#e3e6ff", "#b9bffb", "#849be4", "#588dbe", "#477d85", "#23674e", "#328464", "#5daf8d",
    "#92dcba", "#cdf7e2", "#e4d2aa", "#c7b08b", "#a08662", "#796755", "#5a4e44", "#423934",
]
AAP64_RGB = [tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) for h in AAP64_HEX]

# Portraits (12..15) preserve richer chiaroscuro shading rather than hard 64-color snap
PORTRAIT_INDICES = {12, 13, 14, 15}

# Fresh PixelLab native 48x48 sprites (replace/supply pristine base frames for animations)
# (cache_name, target_sprite_id_or_None, prompt, view, direction, size)
PIXELLAB_BASE_SPRITES = [
    (
        "px_brazier_fire", None,
        "ornate gothic dark iron stone brazier hearth with roaring orange-gold pixel art fire flames and glowing embers",
        "low top-down", "south", 48,
    ),
    (
        "px_cyber_runner", 0,
        "sleek cyberpunk parkour runner in dark navy titanium armor with glowing cyan visor and flowing golden scarf, dynamic athletic stance",
        "side", "east", 48,
    ),
    (
        "px_samurai", 1,
        "neo-noir cyber samurai warrior wearing white haori jacket, dark hakama, glowing crimson red scarf, holding curved steel katana ready to strike",
        "side", "east", 48,
    ),
    (
        "px_vampire_hunter", 36,
        "gothic vampire hunter in dark trenchcoat with crimson red lining and wide-brimmed hat holding coiled silver whip",
        "low top-down", "east", 48,
    ),
    (
        "px_bio_macrophage", 44,
        "glowing translucent cyan-emerald microscopic bio-cell macrophage organism with bright luminous nucleus and delicate pulsing cilia tentacles",
        "high top-down", "south", 48,
    ),
    (
        "px_gladiator_knight", 8,
        "armored sci-fi arena gladiator knight with crested steel helmet, heavy tower shield and glowing cyan-gold broadsword",
        "side", "east", 48,
    ),
]

# 16 x 4-frame animations (slots 52..115)
# (anim_name, source_key_or_sprite_id, action_prompt, target_h, use_pixellab, fallback_style)
ANIM_SPECS = [
    ("anim_runner_run", "px_cyber_runner", "fast cyberpunk sprint run cycle, legs pumping, golden scarf streaming behind", 38, True, "run"),
    ("anim_samurai_run", "px_samurai", "agile samurai running forward, white coat flowing, red scarf trailing behind", 38, True, "run"),
    ("anim_samurai_slash", "px_samurai", "wide horizontal katana sword slash attack with bright glowing cyan blade sweep", 38, True, "slash"),
    ("anim_hunter_walk", "px_vampire_hunter", "determined gothic vampire hunter walking cycle, dark coat billowing", 38, True, "walk"),
    ("anim_bat_flap", 37, "crimson gothic vampire bat flapping wide leathery wings up and down in mid-air flight", 32, True, "flap"),
    ("anim_skeleton_walk", 38, "undead skeleton warrior marching forward holding sword and round wooden shield", 38, True, "walk"),
    ("anim_reaper_float", 39, "sinister grim reaper hovering ethereally, dark cloak billowing, glowing purple scythe swaying", 44, True, "float"),
    ("anim_starfighter_fly", 4, "sleek sci-fi starfighter flying upward with pulsing bright cyan plasma thruster flames", 36, True, "thrust"),
    ("anim_bio_swim", "px_bio_macrophage", "microscopic bio-cell macrophage swimming, pulsing luminous cyan core and waving cilia", 34, True, "pulse"),
    ("anim_worker_walk", 10, "arctic bunker worker in orange winter parka trudging forward carrying glowing coal lantern", 36, True, "walk"),
    ("anim_astronaut_walk", 49, "industrial space engineer astronaut walking steadily in eva suit with glowing visor", 36, True, "walk"),
    ("anim_roach_scurry", 6, "armored metallic cyber-roach racing forward with rapid scurrying mechanical legs", 28, True, "scurry"),
    ("anim_gladiator_fight", "px_gladiator_knight", "armored gladiator knight lunging forward and swinging glowing broadsword with shield raised", 38, True, "slash"),
    ("anim_fire_loop", "px_brazier_fire", "roaring pixel art fire flames dancing upward from iron brazier with rising glowing sparks and smoke", 32, True, "fire"),
    # Offline-synthesized extra animations (0 PixelLab cost!)
    ("anim_soldier_walk", 28, "tactical soldier patrol walk", 38, False, "walk"),
    ("anim_bio_virus_swim", 45, "spiky red bio virus pulsing", 34, False, "pulse"),
]

# 6 x 4-tile seamless terrain tilesets (slots 116..139)
# (tile_name, kind, lower_desc, upper_desc, transition_desc)
TILESET_SPECS = [
    (
        "tile_cathedral", "topdown",
        "weathered gothic cathedral grey-violet stone flagstones with clear chiseled cracks and mortar lines",
        "mossy carved dungeon stone masonry border with highlighted stone bevel",
        "chiseled stone step edge",
    ),
    (
        "tile_cyber_platform", "sidescroller",
        "cyberpunk steel-blue highway platform deck with bright rivets, panel seams, and glowing cyan neon top edge trim",
        "",
        "glowing cyan neon edge rail",
    ),
    (
        "tile_abyssal_cave", "topdown",
        "deep-sea slate-blue ocean floor sand with bright bioluminescent teal crystal specks",
        "textured volcanic brown-grey submarine cave basalt rock wall with glowing cyan mineral veins",
        "crisp underwater rock ledge",
    ),
    (
        "tile_bunker_snow", "topdown",
        "industrial slate-grey riveted steel bunker floor grating with warm metallic highlights and panel lines",
        "crisp pale-blue and white frozen arctic snowpack and ice crust",
        "frost-dusted steel edge",
    ),
    (
        "tile_bio_petri", "topdown",
        "deep teal translucent microscopic agar gel floor with subtle luminous turquoise cellular dots",
        "glowing emerald-green organic cellular membrane wall with bright highlights",
        "luminous emerald bio-gel rim",
    ),
    (
        "tile_velvet_table", "topdown",
        "luxury emerald green casino baize velvet felt cloth with clear diagonal woven fabric texture",
        "polished rich warm reddish-brown mahogany wood table rail with bright golden brass inlay trim",
        "beveled brass and mahogany rim",
    ),
]


# ---------------------------------------------------------------------------
# Color & Pixel-Grid Utilities (AAP-64 Palette Lock)
# ---------------------------------------------------------------------------

def make_aap64_palette_png_b64() -> str:
    """Builds a crisp 8x8 PNG containing all 64 AAP-64 colors for PixelLab `color_image`."""
    img = Image.new("RGB", (8, 8))
    px = img.load()
    for i, c in enumerate(AAP64_RGB):
        px[i % 8, i // 8] = c
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return base64.b64encode(buf.getvalue()).decode("ascii")


def nearest_aap64(r: int, g: int, b: int) -> tuple[int, int, int]:
    """Perceptual redmean-weighted nearest color in AAP-64."""
    best = AAP64_RGB[0]
    best_d = 10**12
    for pr, pg, pb in AAP64_RGB:
        rmean = (r + pr) >> 1
        dr = r - pr
        dg = g - pg
        db = b - pb
        d = (((512 + rmean) * dr * dr) >> 8) + 4 * dg * dg + (((767 - rmean) * db * db) >> 8)
        if d < best_d:
            best_d = d
            best = (pr, pg, pb)
    return best


def quantize_to_aap64_rgba(img: Image.Image) -> Image.Image:
    """Snaps every opaque pixel to the authentic AAP-64 palette (no muddy dither)."""
    rgba = img.convert("RGBA")
    w, h = rgba.size
    out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    spx = rgba.load()
    opx = out.load()
    memo = {}
    for y in range(h):
        for x in range(w):
            r, g, b, a = spx[x, y]
            if a < 110:
                continue
            key = (r, g, b)
            c = memo.get(key)
            if c is None:
                c = nearest_aap64(r, g, b)
                memo[key] = c
            opx[x, y] = (c[0], c[1], c[2], 255)
    return out


def crop_and_resize_hd(rgba: Image.Image, target_h: int, trim: bool = True, stretch_2x: bool = True,
                       snap_aap64: bool = True) -> Image.Image:
    """Converts a square-pixel sprite into crisp 2:1 HD Quadrant aspect (`dst_w = aspect * dst_h * 2`)."""
    rgba = rgba.convert("RGBA")
    if trim:
        bbox = rgba.getbbox()
        if bbox:
            rgba = rgba.crop(bbox)
    sw, sh = rgba.size
    dst_h = target_h
    dst_w = max(4, int(round((sw / max(1, sh)) * dst_h * (2.0 if stretch_2x else 1.0))))
    # Preserve crisp pixel-art edges when source is already native pixel grid (<= 64px)
    if sh <= 64 and dst_h <= 64:
        # Clean nearest/box resize per channel so pixel art never gets halo-blurred
        rgb_bg = Image.new("RGB", (sw, sh), (6, 6, 8))
        rgb_bg.paste(rgba, mask=rgba.split()[3])
        res_mode = Image.Resampling.NEAREST if (dst_h >= sh or sh <= dst_h * 1.35) else Image.Resampling.BOX
        rgb_s = rgb_bg.resize((dst_w, dst_h), res_mode)
        alp_s = rgba.split()[3].resize((dst_w, dst_h), res_mode)
        out = Image.new("RGBA", (dst_w, dst_h), (0, 0, 0, 0))
        rpx, apx, opx = rgb_s.load(), alp_s.load(), out.load()
        for y in range(dst_h):
            for x in range(dst_w):
                if apx[x, y] >= 120:
                    r, g, b = rpx[x, y]
                    opx[x, y] = (r, g, b, 255)
    else:
        rgb_bg = Image.new("RGB", (sw, sh), (6, 6, 8))
        rgb_bg.paste(rgba, mask=rgba.split()[3])
        rgb_s = rgb_bg.resize((dst_w, dst_h), Image.Resampling.LANCZOS)
        alp_s = rgba.split()[3].resize((dst_w, dst_h), Image.Resampling.BILINEAR)
        out = Image.new("RGBA", (dst_w, dst_h), (0, 0, 0, 0))
        rpx, apx, opx = rgb_s.load(), alp_s.load(), out.load()
        for y in range(dst_h):
            for x in range(dst_w):
                if apx[x, y] >= 120:
                    r, g, b = rpx[x, y]
                    opx[x, y] = (r, g, b, 255)
    if snap_aap64:
        out = quantize_to_aap64_rgba(out)
    return out


def pad_to_square_rgba(rgba: Image.Image, size: int = 48, unstretch_2x: bool = False) -> Image.Image:
    """Centers an RGBA sprite on a transparent `size x size` canvas (suitable for PixelLab input)."""
    rgba = rgba.convert("RGBA")
    bbox = rgba.getbbox()
    if bbox:
        rgba = rgba.crop(bbox)
    sw, sh = rgba.size
    if unstretch_2x and sw > sh:
        sw = max(4, sw // 2)
        rgba = rgba.resize((sw, sh), Image.Resampling.NEAREST)
    pad = int(size * 0.84)
    scale = min(pad / max(1, sw), pad / max(1, sh))
    nw = max(4, int(round(sw * scale)))
    nh = max(4, int(round(sh * scale)))
    resized = rgba.resize((nw, nh), Image.Resampling.NEAREST)
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    canvas.paste(resized, ((size - nw) // 2, size - nh - 2), resized)
    return canvas


# ---------------------------------------------------------------------------
# SHDA Binary Reader & Writer
# ---------------------------------------------------------------------------

def read_shda(path: str) -> list[Image.Image]:
    """Decodes an existing SHDA binary atlas back into RGBA PIL images."""
    b = open(path, "rb").read()
    if len(b) < 6 or b[:4] != b"SHDA":
        raise ValueError(f"Not a valid SHDA file: {path}")
    count = struct.unpack_from("<H", b, 4)[0]
    imgs = []
    for i in range(count):
        off = struct.unpack_from("<I", b, 6 + i * 4)[0]
        w, h, pal_len = struct.unpack_from("<HHB", b, off)
        pal_off = off + 5
        palette = [(0, 0, 0, 0)]
        for p in range(pal_len):
            r, g, bl = b[pal_off + p * 3: pal_off + p * 3 + 3]
            palette.append((r, g, bl, 255))
        rle_hdr = pal_off + pal_len * 3
        rle_len = struct.unpack_from("<I", b, rle_hdr)[0]
        rle = b[rle_hdr + 4: rle_hdr + 4 + rle_len]
        total = w * h
        indices = []
        pos = 0
        while pos < len(rle) and len(indices) < total:
            tag = rle[pos]
            pos += 1
            if tag < 128:
                run = tag + 1
                indices.extend(rle[pos: pos + run])
                pos += run
            else:
                run = (tag - 128) + 2
                val = rle[pos]
                pos += 1
                indices.extend([val] * run)
        indices = indices[:total] + [0] * max(0, total - len(indices))
        img = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        img.putdata([palette[idx] if idx < len(palette) else (0, 0, 0, 0) for idx in indices])
        imgs.append(img)
    return imgs


def rle_encode(indices: list[int]) -> bytes:
    out = bytearray()
    n = len(indices)
    i = 0
    while i < n:
        run = 1
        while i + run < n and indices[i + run] == indices[i] and run < 129:
            run += 1
        if run >= 3:
            out.append(128 + (run - 2))
            out.append(indices[i])
            i += run
        else:
            start = i
            while i < n and (i - start) < 128:
                if i + 2 < n and indices[i] == indices[i + 1] == indices[i + 2]:
                    break
                i += 1
            lit_len = i - start
            out.append(lit_len - 1)
            out.extend(indices[start:i])
    return bytes(out)


def encode_rgba_record(rgba: Image.Image, max_colors: int = 64) -> bytes:
    """Packs one RGBA PIL image into an SHDA record (<= 254 palette entries + RLE)."""
    rgba = rgba.convert("RGBA")
    w, h = rgba.size
    px = rgba.load()
    opaque_coords = []
    opaque_rgb = []
    for y in range(h):
        for x in range(w):
            r, g, b, a = px[x, y]
            if a >= 110:
                opaque_coords.append((x, y))
                opaque_rgb.append((r, g, b))

    unique = list(dict.fromkeys(opaque_rgb))
    indices = [0] * (w * h)
    palette = []
    if len(unique) <= min(max_colors, 254):
        cmap = {}
        for c in unique:
            palette.append(c)
            cmap[c] = len(palette)
        for (x, y), c in zip(opaque_coords, opaque_rgb):
            indices[y * w + x] = cmap[c]
    elif opaque_rgb:
        strip = Image.new("RGB", (len(opaque_rgb), 1))
        strip.putdata(opaque_rgb)
        q = strip.quantize(colors=min(max_colors, 254), method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
        raw_pal = q.getpalette()
        q_data = list(q.getdata())
        used = {}
        for (x, y), qi in zip(opaque_coords, q_data):
            if qi not in used:
                c = (raw_pal[qi * 3], raw_pal[qi * 3 + 1], raw_pal[qi * 3 + 2])
                palette.append(c)
                used[qi] = len(palette)
            indices[y * w + x] = used[qi]

    rle = rle_encode(indices)
    rec = bytearray()
    rec.extend(struct.pack("<HHB", w, h, len(palette)))
    for r, g, b in palette:
        rec.extend((r, g, b))
    rec.extend(struct.pack("<I", len(rle)))
    rec.extend(rle)
    return bytes(rec)


def write_shda(path: str, records: list[bytes]) -> None:
    hdr_size = 6 + len(records) * 4
    offsets = []
    cur = hdr_size
    for rec in records:
        offsets.append(cur)
        cur += len(rec)
    out = bytearray()
    out.extend(b"SHDA")
    out.extend(struct.pack("<H", len(records)))
    for off in offsets:
        out.extend(struct.pack("<I", off))
    for rec in records:
        out.extend(rec)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(out)


# ---------------------------------------------------------------------------
# PixelLab v2 Client (with automatic quota/429 graceful fallback!)
# ---------------------------------------------------------------------------

class PixelLabQuotaExhausted(Exception):
    pass


class PixelLabClient:
    def __init__(self, api_key: str, budget: int):
        self.api_key = api_key
        self.budget = budget
        self.spent = 0
        self.exhausted = False
        self.aap64_b64 = make_aap64_palette_png_b64()

    def _req(self, method: str, path: str, payload: dict | None = None, timeout: int = 120) -> dict:
        url = PIXELLAB_BASE + path
        data = json.dumps(payload).encode("utf-8") if payload is not None else None
        req = urllib.request.Request(
            url,
            data=data,
            method=method,
            headers={
                "Authorization": f"Bearer {self.api_key}",
                "Content-Type": "application/json",
                "User-Agent": "srv-atlas-builder/1.0",
            },
        )
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as e:
            body = ""
            try:
                body = e.read().decode("utf-8", errors="replace")[:400]
            except Exception:
                pass
            if e.code in (402, 429):
                self.exhausted = True
                raise PixelLabQuotaExhausted(f"HTTP {e.code}: {body}")
            raise RuntimeError(f"PixelLab HTTP {e.code} on {path}: {body}")

    def check_balance(self) -> float:
        res = self._req("GET", "/balance", timeout=20)
        gens = float((res.get("subscription") or {}).get("generations") or 0.0)
        usd = float((res.get("credits") or {}).get("usd") or 0.0)
        print(f"[PixelLab] Balance: {gens:.1f} generations, ${usd:.2f} credits (session budget: {self.budget})")
        if gens < 1.0 and usd <= 0.0:
            self.exhausted = True
        return gens

    def _consume_budget(self, cost: int = 1):
        if self.exhausted or self.spent + cost > self.budget:
            raise PixelLabQuotaExhausted(f"Budget reached ({self.spent}/{self.budget})")
        self.spent += cost

    def poll_job(self, job_id: str, max_wait: int = 240) -> dict:
        t0 = time.time()
        while time.time() - t0 < max_wait:
            st = self._req("GET", f"/background-jobs/{job_id}", timeout=30)
            status = st.get("status", "")
            if status == "completed":
                return st
            if status in ("failed", "cancelled", "error"):
                raise RuntimeError(f"Job {job_id} failed: {st}")
            time.sleep(3.0)
        raise TimeoutError(f"Job {job_id} timed out after {max_wait}s")

    @staticmethod
    def _decode_img(obj) -> Image.Image:
        if isinstance(obj, dict):
            if "base64" in obj:
                raw = base64.b64decode(obj["base64"])
                return Image.open(io.BytesIO(raw)).convert("RGBA")
            if "url" in obj:
                with urllib.request.urlopen(obj["url"], timeout=30) as r:
                    return Image.open(io.BytesIO(r.read())).convert("RGBA")
        if isinstance(obj, str):
            if obj.startswith("http"):
                with urllib.request.urlopen(obj, timeout=30) as r:
                    return Image.open(io.BytesIO(r.read())).convert("RGBA")
            raw = base64.b64decode(obj)
            return Image.open(io.BytesIO(raw)).convert("RGBA")
        raise ValueError(f"Unsupported image payload: {type(obj)}")

    @staticmethod
    def _encode_img_b64(img: Image.Image) -> dict:
        buf = io.BytesIO()
        img.convert("RGBA").save(buf, format="PNG")
        return {"type": "base64", "base64": base64.b64encode(buf.getvalue()).decode("ascii"), "format": "png"}

    def create_sprite_pixflux(self, prompt: str, view: str, direction: str, size: int = 48) -> Image.Image:
        self._consume_budget(1)
        payload = {
            "description": prompt,
            "negative_description": "blurry, anti-aliased, 3d render, photo, watermark, text, background clutter",
            "image_size": {"width": size, "height": size},
            "outline": "single color black outline",
            "shading": "detailed shading",
            "detail": "highly detailed",
            "view": view,
            "direction": direction,
            "no_background": True,
            "color_image": {"type": "base64", "base64": self.aap64_b64, "format": "png"},
            "seed": 42,
        }
        res = self._req("POST", "/create-image-pixflux", payload, timeout=120)
        return self._decode_img(res["image"])

    def animate_sprite_v3(self, first_frame: Image.Image, action: str, frame_count: int = 4) -> list[Image.Image]:
        self._consume_budget(1)
        payload = {
            "first_frame": self._encode_img_b64(first_frame),
            "action": action,
            "frame_count": frame_count,
            "no_background": True,
            "seed": 42,
        }
        res = self._req("POST", "/animate-with-text-v3", payload, timeout=90)
        job_id = res.get("background_job_id")
        if job_id:
            done = self.poll_job(job_id, max_wait=240)
            lr = done.get("last_response") or done
        else:
            lr = res
        images = lr.get("images") or lr.get("frames") or []
        if not images:
            raise RuntimeError(f"No frames returned by animate-with-text-v3: {list(lr.keys())}")
        return [self._decode_img(im) for im in images]

    def create_tileset(self, kind: str, lower: str, upper: str, transition: str) -> list[Image.Image]:
        """Generates a 1-generation standard PixelLab tileset and extracts 4 key 16x16 tiles."""
        self._consume_budget(1)
        if kind == "sidescroller":
            payload = {
                "lower_description": lower,
                "transition_description": transition,
                "mode": "standard",
                "tile_size": {"width": 16, "height": 16},
                "outline": "single color black outline",
                "shading": "detailed shading",
                "detail": "highly detailed",
                "transition_size": 0.25,
                "color_image": {"type": "base64", "base64": self.aap64_b64, "format": "png"},
                "seed": 42,
            }
            res = self._req("POST", "/create-tileset-sidescroller", payload, timeout=90)
            poll_url = None
            ts_id = res.get("tileset_id")
            job_id = res.get("background_job_id")
            if job_id:
                self.poll_job(job_id, max_wait=240)
            if ts_id:
                poll_url = f"/tilesets-sidescroller/{ts_id}"
        else:
            payload = {
                "lower_description": lower,
                "upper_description": upper,
                "transition_description": transition,
                "mode": "standard",
                "tile_size": {"width": 16, "height": 16},
                "roundness": 1.0,  # 45-degree diagonal corners!
                "outline": "single color black outline",
                "shading": "detailed shading",
                "detail": "highly detailed",
                "view": "high top-down",
                "color_image": {"type": "base64", "base64": self.aap64_b64, "format": "png"},
                "seed": 42,
            }
            res = self._req("POST", "/create-tileset", payload, timeout=90)
            ts_id = res.get("tileset_id")
            job_id = res.get("background_job_id")
            if job_id:
                self.poll_job(job_id, max_wait=240)
            poll_url = f"/tilesets/{ts_id}" if ts_id else None

        ts_data = res
        if poll_url:
            for _ in range(40):
                try:
                    ts_data = self._req("GET", poll_url, timeout=30)
                    if ts_data.get("tileset") or ts_data.get("tiles") or ts_data.get("image") or ts_data.get("status") == "completed":
                        break
                except RuntimeError as e:
                    if "423" not in str(e):
                        raise
                time.sleep(3.0)

        return extract_4_tiles_from_pixellab(ts_data, kind)


def crop_anim_union_hd(raw_frames: list[Image.Image], target_h: int) -> list[Image.Image]:
    """Crops all frames of an animation to their shared union bounding box so feet stay locked
    on the ground with zero jitter AND characters fill 100% of `target_h` without empty margins."""
    bboxes = [f.convert("RGBA").getbbox() for f in raw_frames]
    valid = [b for b in bboxes if b]
    if valid:
        x0 = min(b[0] for b in valid)
        y0 = min(b[1] for b in valid)
        x1 = max(b[2] for b in valid)
        y1 = max(b[3] for b in valid)
        cropped = [f.convert("RGBA").crop((x0, y0, x1, y1)) for f in raw_frames]
    else:
        cropped = [f.convert("RGBA") for f in raw_frames]
    return [crop_and_resize_hd(cf, target_h, trim=False, stretch_2x=True, snap_aap64=True) for cf in cropped]


def _tile_score(im: Image.Image) -> float:
    """Measures visual texture richness + non-transparency so we never pick a blank/empty cell."""
    rgb_im = im.convert("RGBA")
    data = list(rgb_im.get_flattened_data()) if hasattr(rgb_im, "get_flattened_data") else list(rgb_im.getdata())
    opaque = [(r, g, b) for r, g, b, a in data if a >= 110]
    if len(opaque) < 16:
        return -1.0
    uniq = len(set(opaque))
    return len(opaque) * 0.01 + uniq


def extract_4_tiles_from_pixellab(ts_data: dict, kind: str) -> list[Image.Image]:
    """Extracts 4 representative 16x16 tiles [lower, upper, diag_edge, variant] from PixelLab tileset JSON."""
    tiles = []
    raw_tiles = ts_data.get("tiles") or (ts_data.get("tileset") or {}).get("tiles") or []
    sheet_obj = ts_data.get("image") or (ts_data.get("tileset") or {}).get("image")

    if raw_tiles and isinstance(raw_tiles, list) and isinstance(raw_tiles[0], dict) and ("image" in raw_tiles[0] or "base64" in raw_tiles[0]):
        decoded = []
        for t in raw_tiles:
            im = PixelLabClient._decode_img(t.get("image") or t)
            corners = t.get("corners") or {}
            decoded.append((im, corners, _tile_score(im)))
        valid = [d for d in decoded if d[2] > 0] or decoded
        lower_cands = [d for d in valid if d[1] and all(v == "lower" for v in d[1].values())]
        upper_cands = [d for d in valid if d[1] and all(v == "upper" for v in d[1].values())]
        edge_cands = [d for d in valid if d[1] and len(set(d[1].values())) > 1]
        lower_t = max(lower_cands, key=lambda d: d[2])[0] if lower_cands else valid[0][0]
        upper_t = max(upper_cands, key=lambda d: d[2])[0] if upper_cands else valid[-1][0]
        edge_t = max(edge_cands, key=lambda d: d[2])[0] if edge_cands else valid[min(2, len(valid) - 1)][0]
        ranked = sorted(valid, key=lambda d: d[2], reverse=True)
        var_t = ranked[0][0]
        tiles = [lower_t, upper_t, edge_t, var_t]
    elif sheet_obj is not None:
        sheet = PixelLabClient._decode_img(sheet_obj)
        sw, sh = sheet.size
        tw = max(16, sw // 4)
        th = max(16, sh // 4)
        grid = []
        for gy in range(min(4, sh // th)):
            for gx in range(min(4, sw // tw)):
                cell = sheet.crop((gx * tw, gy * th, (gx + 1) * tw, (gy + 1) * th))
                grid.append((cell, _tile_score(cell)))
        valid = [g for g in grid if g[1] > 0] or grid
        ranked = sorted(valid, key=lambda g: g[1], reverse=True)
        if len(grid) >= 16:
            lo = grid[0][0] if grid[0][1] > 0 else ranked[0][0]
            hi = grid[15][0] if grid[15][1] > 0 else ranked[min(1, len(ranked) - 1)][0]
            ed = grid[3][0] if grid[3][1] > 0 else ranked[min(2, len(ranked) - 1)][0]
            va = ranked[0][0]
            tiles = [lo, hi, ed, va]
        elif ranked:
            cells = [g[0] for g in ranked]
            while len(cells) < 4:
                cells.append(cells[-1])
            tiles = cells[:4]

    if len(tiles) < 4:
        raise RuntimeError(f"Unexpected tileset payload keys: {list(ts_data.keys())}")
    return [t.resize((16, 16), Image.Resampling.NEAREST) for t in tiles[:4]]


# ---------------------------------------------------------------------------
# Offline AAP-64 Fallback Pipeline (ZERO API Calls Required!)
# ---------------------------------------------------------------------------

def offline_synthesize_4frame_anim(base_hd: Image.Image, style: str) -> list[Image.Image]:
    """Deterministic pixel-grid 4-frame animator when PixelLab is unavailable/quota-capped.

    Produces clean articulated pixel motion (leg stride shear, weapon slash sweep,
    wing flap, thruster pulse, organic breath, roaring fire flicker) strictly on AAP-64.
    """
    base = quantize_to_aap64_rgba(base_hd)
    w, h = base.size
    frames = []
    for f in range(4):
        out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        spx = base.load()
        opx = out.load()
        phase = f * (math.pi * 0.5)

        if style in ("walk", "run"):
            amp = 2 if style == "run" else 1
            bob = -1 if (f in (1, 3)) else 0
            lean = 1 if (style == "run" and f in (0, 2)) else 0
            leg_shift = int(round(math.sin(phase) * amp * 2))
            arm_shift = -leg_shift // 2
            for y in range(h):
                frac = y / max(1, h - 1)
                if frac > 0.68:
                    dx = leg_shift if ((y + f) % 2 == 0 or frac > 0.78) else -leg_shift // 2
                elif frac > 0.35:
                    dx = arm_shift + lean
                else:
                    dx = lean
                dy = bob
                for x in range(w):
                    c = spx[x, y]
                    if c[3] < 110:
                        continue
                    nx, ny = x + dx, y + dy
                    if 0 <= nx < w and 0 <= ny < h:
                        opx[nx, ny] = c
        elif style == "slash":
            # Anticipation -> lunge -> wide cyan slash sweep -> follow-through
            dx_off = [-2, 2, 3, 1][f]
            dy_off = [0, -1, 0, 0][f]
            for y in range(h):
                for x in range(w):
                    c = spx[x, y]
                    if c[3] < 110:
                        continue
                    nx, ny = x + dx_off, y + dy_off
                    if 0 <= nx < w and 0 <= ny < h:
                        opx[nx, ny] = c
            if f in (1, 2):
                # Crisp AAP-64 cyan-white blade arc right in front
                arc_col = (166, 252, 219, 255) if f == 1 else (32, 214, 199, 255)
                for k in range(max(4, h // 2)):
                    ang = -1.1 + (k / max(1, h // 2 - 1)) * 2.2
                    ax = int(w * 0.62 + math.cos(ang) * (w * 0.34))
                    ay = int(h * 0.48 + math.sin(ang) * (h * 0.40))
                    for tx in (ax, ax - 1):
                        if 0 <= tx < w and 0 <= ay < h:
                            opx[tx, ay] = arc_col
        elif style == "flap":
            # Outer wing columns bend up/down cleanly while center torso stays steady!
            wing_dy = [-2, 0, 2, 0][f]
            for y in range(h):
                for x in range(w):
                    c = spx[x, y]
                    if c[3] < 110:
                        continue
                    dist = abs(x - w / 2.0) / max(1.0, w / 2.0)
                    dy = int(round(wing_dy * (dist ** 1.2)))
                    ny = y + dy
                    if 0 <= ny < h:
                        opx[x, ny] = c
        elif style == "float":
            dy = [-1, 0, 1, 0][f]
            sway = [0, 1, 0, -1][f]
            for y in range(h):
                frac = y / max(1, h - 1)
                dx = sway if frac > 0.55 else 0
                for x in range(w):
                    c = spx[x, y]
                    if c[3] < 110:
                        continue
                    nx, ny = x + dx, y + dy
                    if 0 <= nx < w and 0 <= ny < h:
                        opx[nx, ny] = c
        elif style in ("pulse", "scurry", "thrust"):
            scale_x = [1.0, 1.05, 1.0, 0.96][f]
            scale_y = [1.0, 0.96, 1.0, 1.04][f]
            cx, cy = w / 2.0, h / 2.0
            for y in range(h):
                for x in range(w):
                    sx = int(round(cx + (x - cx) / scale_x))
                    sy = int(round(cy + (y - cy) / scale_y))
                    if style == "scurry" and y > int(h * 0.68):
                        sx += (1 if ((x // 3 + f) % 2 == 0) else -1)
                    if 0 <= sx < w and 0 <= sy < h:
                        c = spx[sx, sy]
                        if c[3] >= 110:
                            opx[x, y] = c
        elif style == "fire":
            # Roaring flickering AAP-64 flame tongues + rising sparks
            for y in range(h):
                frac_top = 1.0 - (y / max(1, h - 1))
                wave = int(round(math.sin(frac_top * 5.0 + phase) * (1.8 * frac_top)))
                for x in range(w):
                    sx = x - wave
                    if 0 <= sx < w:
                        c = spx[sx, y]
                        if c[3] >= 110:
                            opx[x, y] = c
            # Tiny glowing amber/yellow rising spark pixels
            spark_cols = [(255, 252, 64, 255), (255, 213, 65, 255), (250, 106, 10, 255)]
            for k in range(3):
                sp_y = max(1, int(h * 0.35) - ((f * 2 + k * 3) % max(4, h // 3)))
                sp_x = int(w * (0.35 + k * 0.15)) + ((f + k) % 3 - 1) * 2
                if 0 <= sp_x < w and 0 <= sp_y < h:
                    opx[sp_x, sp_y] = spark_cols[(f + k) % 3]
        else:
            out = base.copy()
        frames.append(out)
    return frames


def offline_synthesize_tileset(name: str) -> list[Image.Image]:
    """Generates 4 seamless 16x16 AAP-64 tiles [lower, upper, diag_45, variant] offline."""
    palettes = {
        "tile_cathedral": {
            "lo": [(20, 16, 19), (36, 34, 52), (51, 57, 65), (64, 51, 83)],
            "hi": [(51, 57, 65), (74, 84, 98), (109, 117, 141), (36, 82, 59)],
            "edge": (6, 6, 8),
        },
        "tile_cyber_platform": {
            "lo": [(20, 16, 19), (36, 34, 52), (51, 57, 65), (74, 84, 98)],
            "hi": [(32, 214, 199), (36, 159, 222), (166, 252, 219), (20, 52, 100)],
            "edge": (6, 6, 8),
        },
        "tile_abyssal_cave": {
            "lo": [(18, 32, 32), (20, 52, 100), (36, 34, 52), (71, 125, 133)],
            "hi": [(34, 28, 26), (50, 43, 40), (66, 57, 52), (32, 214, 199)],
            "edge": (6, 6, 8),
        },
        "tile_bunker_snow": {
            "lo": [(34, 28, 26), (51, 57, 65), (74, 84, 98), (90, 78, 68)],
            "hi": [(179, 185, 209), (218, 224, 234), (139, 147, 175), (227, 230, 255)],
            "edge": (6, 6, 8),
        },
        "tile_bio_petri": {
            "lo": [(18, 32, 32), (36, 82, 59), (35, 103, 78), (50, 132, 100)],
            "hi": [(93, 175, 141), (146, 220, 186), (32, 214, 199), (205, 247, 226)],
            "edge": (18, 32, 32),
        },
        "tile_velvet_table": {
            "lo": [(18, 32, 32), (36, 82, 59), (35, 103, 78), (26, 122, 62)],
            "hi": [(59, 23, 37), (91, 49, 56), (113, 65, 59), (219, 164, 99)],
            "edge": (20, 16, 19),
        },
    }
    p = palettes[name]

    def h2(x: int, y: int, seed: int) -> int:
        v = ((x * 374761393 + y * 668265263 + seed * 1442695041) ^ 0x5BF03635) & 0xFFFFFFFF
        v = ((v ^ (v >> 13)) * 1274126177) & 0xFFFFFFFF
        return (v ^ (v >> 16)) & 255

    def make_tile(kind_idx: int) -> Image.Image:
        img = Image.new("RGBA", (16, 16), (0, 0, 0, 255))
        px = img.load()
        for y in range(16):
            for x in range(16):
                n = h2(x, y, kind_idx * 17 + len(name))
                if kind_idx == 0:  # lower floor (bricks/weave/grate)
                    if name == "tile_cathedral":
                        mortar = (y % 8 == 0) or ((x + (y // 8) * 8) % 16 == 0)
                        c = p["edge"] if mortar else p["lo"][1 if n < 155 else (2 if n < 235 else 3)]
                    elif name == "tile_velvet_table":
                        weave = ((x + y) % 2 == 0)
                        c = p["lo"][1 if weave else 2] if n < 220 else p["lo"][3]
                    elif name == "tile_cyber_platform":
                        if y == 0:
                            c = p["hi"][2]
                        elif y == 1:
                            c = p["hi"][0]
                        elif y == 15:
                            c = p["edge"]
                        else:
                            rivet = (y in (5, 11) and x in (3, 12))
                            c = p["lo"][3] if rivet else p["lo"][1 if (x + y) % 4 else 2]
                    elif name == "tile_bunker_snow":
                        seam = (x == 0 or y == 0)
                        rivet = (x in (2, 13) and y in (2, 13))
                        c = p["edge"] if seam else (p["lo"][3] if rivet else p["lo"][1 if n < 180 else 2])
                    else:
                        c = p["lo"][0 if n < 60 else (1 if n < 185 else (2 if n < 240 else 3))]
                elif kind_idx == 1:  # upper terrain/trim
                    if name == "tile_velvet_table":
                        c = p["hi"][3] if y == 2 else p["hi"][1 if (y % 4 == 0 or n < 170) else 2]
                    else:
                        c = p["hi"][0 if n < 50 else (1 if n < 170 else (2 if n < 235 else 3))]
                elif kind_idx == 2:  # 45-degree diagonal corner transition!
                    if x + y < 14:
                        c = p["hi"][1 if n < 180 else 2]
                    elif x + y <= 15:
                        c = p["edge"]
                    else:
                        c = p["lo"][1 if n < 180 else 2]
                else:  # variant accent tile
                    c = p["lo"][2 if (x ^ y) % 5 == 0 else 1] if n < 225 else p["hi"][1]
                px[x, y] = (c[0], c[1], c[2], 255)
        return img

    return [make_tile(0), make_tile(1), make_tile(2), make_tile(3)]


def offline_make_brazier_base() -> Image.Image:
    """Clean 48x48 AAP-64 gothic iron brazier with flame (offline fallback)."""
    img = Image.new("RGBA", (48, 48), (0, 0, 0, 0))
    px = img.load()
    for y in range(48):
        for x in range(48):
            dx = (x - 24) / 14.0
            if 28 <= y <= 44:
                # Iron pedestal bowl
                w_bowl = 1.0 - ((y - 28) / 22.0) * 0.45
                if abs(dx) <= w_bowl:
                    if abs(abs(dx) - w_bowl) < 0.14 or y in (28, 44):
                        c = (6, 6, 8)
                    elif y < 32:
                        c = (109, 117, 141) if dx < 0.2 else (51, 57, 65)
                    else:
                        c = (74, 84, 98) if dx < 0.0 else (36, 34, 52)
                    px[x, y] = (*c, 255)
            elif 8 <= y < 29:
                # Multi-tone pixel-art flame
                t = (29 - y) / 21.0
                rad = (1.0 - t * 0.85) * 0.85
                sway = math.sin(t * 4.5) * 0.18
                d = abs(dx - sway) / max(0.08, rad)
                if d < 1.0:
                    if d > 0.82:
                        c = (180, 32, 42)
                    elif d > 0.52:
                        c = (250, 106, 10)
                    elif d > 0.25:
                        c = (249, 163, 27)
                    else:
                        c = (255, 252, 64) if t < 0.6 else (255, 213, 65)
                    px[x, y] = (*c, 255)
    return img


# ---------------------------------------------------------------------------
# Main Hybrid Pipeline Orchestrator
# ---------------------------------------------------------------------------

def save_contact_sheet(images: list[Image.Image], out_path: str, cols: int = 12) -> None:
    if not images:
        return
    cw = max(im.width for im in images) + 4
    ch = max(im.height for im in images) + 4
    rows = (len(images) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * cw, rows * ch), (24, 22, 34))
    for i, im in enumerate(images):
        x = (i % cols) * cw + (cw - im.width) // 2
        y = (i // cols) * ch + (ch - im.height) // 2
        sheet.paste(im, (x, y), im)
    sheet.save(out_path)
    print(f"[Verify] Saved contact sheet {out_path} ({len(images)} entries, {sheet.width}x{sheet.height}px)")


def main() -> None:
    ap = argparse.ArgumentParser(description="Build SRV Arcade AAP-64 Animated & Tiled HD Atlas")
    ap.add_argument("--offline", action="store_true", help="Force 100% offline AAP-64 fallback mode (zero API calls)")
    ap.add_argument("--budget", type=int, default=26, help="Max PixelLab generations to spend in this run")
    ap.add_argument("--smoke", action="store_true", help="Only run 1 sprite + 1 tileset on PixelLab to verify API")
    ap.add_argument("--verify-png", default="", help="Optional path to save visual contact sheet PNG")
    args = ap.parse_args()

    os.makedirs(CACHE_DIR, exist_ok=True)

    # Preserve pristine 52-sprite snapshot before first rebuild so reruns are 100% idempotent
    if not os.path.isfile(BASE_BACKUP):
        with open(ATLAS_BIN, "rb") as src, open(BASE_BACKUP, "wb") as dst:
            dst.write(src.read())
        print(f"[Cache] Saved clean base snapshot to {BASE_BACKUP}")

    base_sprites_raw = read_shda(BASE_BACKUP)[:52]
    assert len(base_sprites_raw) == 52, f"Expected 52 base sprites, got {len(base_sprites_raw)}"

    api_key = "" if args.offline else os.environ.get("PIXELLAB_API_KEY", "").strip()
    client = PixelLabClient(api_key, args.budget) if api_key else None
    if client:
        try:
            client.check_balance()
        except Exception as e:
            print(f"[PixelLab] Balance check failed ({e}) -> switching to offline AAP-64 fallback")
            client = None

    # 1. Generate / Load PixelLab native 48x48 base sprites (or offline fallback)
    px_bases: dict[str, Image.Image] = {}
    sprite_list = PIXELLAB_BASE_SPRITES[:1] if args.smoke else PIXELLAB_BASE_SPRITES
    for name, target_id, prompt, view, direction, size in sprite_list:
        cpath = os.path.join(CACHE_DIR, f"{name}.png")
        if os.path.isfile(cpath):
            px_bases[name] = Image.open(cpath).convert("RGBA")
            print(f"[Cache HIT] {name}")
            continue
        if client and not client.exhausted:
            try:
                print(f"[PixelLab] Creating {name} ({size}x{size}, AAP-64)...")
                im = client.create_sprite_pixflux(prompt, view, direction, size=size)
                im = quantize_to_aap64_rgba(im)
                im.save(cpath)
                px_bases[name] = im
                print(f"  -> OK ({im.size}), spent={client.spent}/{client.budget}")
                continue
            except PixelLabQuotaExhausted as qe:
                print(f"  -> Quota/budget limit ({qe}) -> falling back offline")
            except Exception as e:
                print(f"  -> PixelLab error ({e}) -> falling back offline")
        # Offline fallback
        if target_id is not None:
            px_bases[name] = pad_to_square_rgba(base_sprites_raw[target_id], size=48, unstretch_2x=True)
        else:
            px_bases[name] = offline_make_brazier_base()

    # Ensure all named bases exist even in --smoke mode
    for name, target_id, _, _, _, _ in PIXELLAB_BASE_SPRITES:
        if name not in px_bases:
            cpath = os.path.join(CACHE_DIR, f"{name}.png")
            if os.path.isfile(cpath):
                px_bases[name] = Image.open(cpath).convert("RGBA")
            elif target_id is not None:
                px_bases[name] = pad_to_square_rgba(base_sprites_raw[target_id], size=48, unstretch_2x=True)
            else:
                px_bases[name] = offline_make_brazier_base()

    # 2. Build 52 base sprites (0..51) harmonized to AAP-64 (keeping rich portraits 12..15!)
    final_sprites: list[Image.Image] = []
    override_by_id = {tid: name for name, tid, _, _, _, _ in PIXELLAB_BASE_SPRITES if tid is not None}
    for sid in range(52):
        orig = base_sprites_raw[sid]
        if sid in PORTRAIT_INDICES:
            final_sprites.append(orig)
        elif sid in override_by_id and os.path.isfile(os.path.join(CACHE_DIR, f"{override_by_id[sid]}.png")):
            raw_px = px_bases[override_by_id[sid]]
            final_sprites.append(crop_and_resize_hd(raw_px, orig.height, trim=True, stretch_2x=True, snap_aap64=True))
        else:
            final_sprites.append(quantize_to_aap64_rgba(orig))

    # 3. Generate / Load 16 x 4-frame animations (slots 52..115)
    anim_frames: list[Image.Image] = []
    for aname, src, action, th, use_pl, fb_style in ANIM_SPECS:
        frame_paths = [os.path.join(CACHE_DIR, f"{aname}_f{k}.png") for k in range(4)]
        if all(os.path.isfile(p) for p in frame_paths):
            raw_frames = [Image.open(p).convert("RGBA") for p in frame_paths]
            print(f"[Cache HIT] {aname} (4 frames)")
            anim_frames.extend(crop_anim_union_hd(raw_frames, th))
            continue

        # Prepare crisp 48x48 first frame
        if isinstance(src, str):
            first_sq = pad_to_square_rgba(px_bases[src], size=48, unstretch_2x=False)
            base_hd = crop_and_resize_hd(px_bases[src], th, trim=True, stretch_2x=True, snap_aap64=True)
        else:
            first_sq = pad_to_square_rgba(final_sprites[src], size=48, unstretch_2x=True)
            base_hd = final_sprites[src]

        generated = None
        if use_pl and not args.smoke and client and not client.exhausted:
            try:
                print(f"[PixelLab] Animating {aname} (48x48 x 4f, v3)...")
                raw_frames = client.animate_sprite_v3(first_sq, action, frame_count=4)
                raw_frames = [quantize_to_aap64_rgba(f) for f in raw_frames[:4]]
                while len(raw_frames) < 4:
                    raw_frames.append(raw_frames[-1])
                for k, rf in enumerate(raw_frames):
                    rf.save(frame_paths[k])
                generated = crop_anim_union_hd(raw_frames, th)
                print(f"  -> OK (4 frames), spent={client.spent}/{client.budget}")
            except PixelLabQuotaExhausted as qe:
                print(f"  -> Quota/budget limit ({qe}) -> offline animator for {aname}")
            except Exception as e:
                print(f"  -> PixelLab error ({e}) -> offline animator for {aname}")

        if generated is None:
            generated = offline_synthesize_4frame_anim(base_hd, fb_style)
        anim_frames.extend(generated)

    # 4. Generate / Load 6 x 4 seamless terrain tilesets (slots 116..139)
    tile_entries: list[Image.Image] = []
    for idx_t, (tname, kind, lower, upper, trans) in enumerate(TILESET_SPECS):
        tpaths = [os.path.join(CACHE_DIR, f"{tname}_{k}.png") for k in range(4)]
        if all(os.path.isfile(p) for p in tpaths):
            raw_tiles = [Image.open(p).convert("RGBA") for p in tpaths]
            print(f"[Cache HIT] {tname} (4 tiles)")
        else:
            raw_tiles = None
            allow_pl = (not args.smoke) or (idx_t == 0)
            if allow_pl and client and not client.exhausted:
                try:
                    print(f"[PixelLab] Generating tileset {tname} ({kind}, 16x16, AAP-64)...")
                    raw_tiles = client.create_tileset(kind, lower, upper, trans)
                    raw_tiles = [quantize_to_aap64_rgba(t) for t in raw_tiles]
                    for k, rt in enumerate(raw_tiles):
                        rt.save(tpaths[k])
                    print(f"  -> OK (4 tiles), spent={client.spent}/{client.budget}")
                except PixelLabQuotaExhausted as qe:
                    print(f"  -> Quota/budget limit ({qe}) -> offline tileset for {tname}")
                except Exception as e:
                    print(f"  -> PixelLab error ({e}) -> offline tileset for {tname}")
            if raw_tiles is None:
                raw_tiles = offline_synthesize_tileset(tname)

        # Stretch each 16x16 square tile to 32x16 HD Quadrant pixels (exact 1:1 visual square!)
        for rt in raw_tiles:
            hd_tile = rt.resize((32, 16), Image.Resampling.NEAREST)
            tile_entries.append(quantize_to_aap64_rgba(hd_tile))

    # 5. Pack all 140 entries into SHDA binary!
    all_imgs = final_sprites + anim_frames + tile_entries
    assert len(all_imgs) == 140, f"Expected 140 atlas entries, got {len(all_imgs)}"
    records = []
    for i, im in enumerate(all_imgs):
        max_c = 192 if i in PORTRAIT_INDICES else 64
        records.append(encode_rgba_record(im, max_colors=max_c))

    write_shda(ATLAS_BIN, records)
    kb = os.path.getsize(ATLAS_BIN) / 1024.0
    spent_str = f"{client.spent}/{client.budget} PixelLab gens" if client else "0 gens (offline AAP-64)"
    print(f"[DONE] Wrote {ATLAS_BIN}: {len(all_imgs)} entries, {kb:.1f} KB ({spent_str})")

    if args.verify_png:
        save_contact_sheet(all_imgs, args.verify_png, cols=14)


if __name__ == "__main__":
    main()
