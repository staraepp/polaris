#!/usr/bin/env python3
"""Renders Polaris's bots with the real `bot-avatars` library (the one the Electron
app draws them with) in a headless Firefox, and packs the frames for the Rust app.

    python3 -I rust/tools/bake-bots/bake.py          # needs firefox, curl, Pillow

Animations are rendered once per shape in a reference colour; every other colour
is a lookup from reference luminance to that colour, measured from two renders of
the same still. Orbie's own animations are rendered in the brand green."""

import base64, hashlib, http.server, io, json, math, pathlib, re, shutil, struct, subprocess, sys, tarfile, tempfile, threading, time
from PIL import Image

VERSION = "0.2.2"
INTEGRITY = "EszpDsXfbO7SD3Jv/g8/7mt3I4EpN4WuDy6Uk3reuzIgU+dl4iKtk+fuIzGgfXjOraF1jQqUjaDOdcql1khXHQ=="  # pnpm-lock.yaml
SIZE, DPR, QUALITY = 64, 2, 80
HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE.parent.parent / "polaris-app" / "assets" / "bots"

# Library order (BOT_AVATAR_TYPES) and `bot_shapes.rs`.
SHAPES = "clover flower triangle square blob ghost circle drop star droid mech alien hexagon cat cloud pill pebble puddle".split()
ICON_400 = "9ca3af f87171 fb923c fbbf24 facc15 a3e635 4ade80 34d399 2dd4bf 22d3ee 38bdf8 60a5fa 818cf8 a78bfa c084fc e879f9 f472b6 fb7185".split()
ICON_600 = "4b5563 dc2626 ea580c d97706 ca8a04 65a30d 16a34a 059669 0d9488 0891b2 0284c7 2563eb 4f46e5 7c3aed 9333ea c026d3 db2777 e11d48".split()
REFERENCE = "#4ade80"


def oklch(l, c, h):
    a, b = c * math.cos(math.radians(h)), c * math.sin(math.radians(h))
    s, m, t = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3, (l - 0.1055613458 * a - 0.0638541728 * b) ** 3, (l - 0.0894841775 * a - 1.291485548 * b) ** 3
    lin = (4.0767416621 * s - 3.3077115913 * m + 0.2309699292 * t, -1.2684380046 * s + 2.6097574011 * m - 0.3413193965 * t, -0.0041960863 * s - 0.7034186147 * m + 1.707614701 * t)
    f = lambda v: 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
    return "#" + "".join(f"{round(255 * min(1, max(0, f(max(0, v))))):02x}" for v in lin)


# `index.css`: dark --primary; light bodies are the light --primary lifted 28 % to white.
BRAND_DARK = oklch(0.52, 0.13, 168)
BRAND_LIGHT = oklch(0.5 * 0.72 + 0.28, 0.125 * 0.72, 168)
# Ramp order is part of the format: see `bot.rs` (`Tone`).
TONES = (["#" + c for c in ICON_400] + ["#" + c for c in ICON_600] + [BRAND_DARK, BRAND_LIGHT]
         # first colour of each effort tier's beam (`composerFx.css`): dark low, medium, xhigh, max; then light
         + ["#3b82f6", "#f5c542", "#2dd4bf", "#f0f9ff", "#1d4ed8", "#d99a00", "#0d9488", "#4a90c8"])
SHADINGS = ["fabric", "smooth"]
CLIPS = [("idle", "default", 12, 9, 13), ("working", "working", 24, 2.5, 6), ("sleeping", "sleeping", 8, 4.5, 8)]


def jobs():
    out = []
    def clip(name, shape, color, shading, state, fps=1, lo=1, hi=1, still=False):
        out.append(dict(name=name, type=shape, color=color, shading=shading, state=state, seed=0.3, fps=fps, min=lo, max=hi, still=still))
    for i, tone in enumerate([REFERENCE] + TONES):
        for sh in SHADINGS:
            clip(f"tone-{i}-{sh}", "circle", tone, sh, "default", still=True)
    for owner, shape, color in [(s, s, REFERENCE) for s in SHAPES] + [("orbie", "circle", BRAND_DARK)]:
        for name, state, fps, lo, hi in CLIPS:
            clip(f"{owner}-{name}", shape, color, "fabric", state, fps, lo, hi)
        for name, state in [("still", "default"), ("asleep", "sleeping")]:
            clip(f"{owner}-{name}", shape, color, "fabric", state, still=True)
            clip(f"{owner}-small{name}", shape, color, "smooth", state, still=True)
    return out


def site(dir):
    tgz = dir / "bot-avatars.tgz"
    subprocess.run(["curl", "-sSfL", f"https://registry.npmjs.org/bot-avatars/-/bot-avatars-{VERSION}.tgz", "-o", tgz], check=True)
    assert base64.b64encode(hashlib.sha512(tgz.read_bytes()).digest()).decode() == INTEGRITY, "bot-avatars checksum mismatch"
    with tarfile.open(tgz) as t:
        lib = t.extractfile("package/dist/index.es.js").read().decode()
        licence = t.extractfile("package/LICENSE").read().decode()
    # Internals the React component uses and the package does not export.
    lib += "\nexport { yc as __vivid, Gr as __light, S0 as __ready };\n"
    (dir / "lib.js").write_text(lib)
    (dir / "jsx.js").write_text("export const jsx=()=>null;")
    (dir / "react.js").write_text("export const forwardRef=f=>f,useRef=()=>({}),useImperativeHandle=()=>{},useId=()=>'',useEffect=()=>{},useState=v=>[v,()=>{}],useLayoutEffect=()=>{};")
    shutil.copy(HERE / "bake.html", dir / "bake.html")
    (dir / "job.json").write_text(json.dumps(dict(size=SIZE, dpr=DPR, clips=jobs())))
    return licence


def render(root, out):
    done, failed = threading.Event(), []
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a): pass
        def do_GET(self):
            n = self.path.lstrip("/")
            if not re.fullmatch(r"[\w.-]+", n) or not (root / n).is_file():
                self.send_response(404); self.end_headers(); return
            self.send_response(200)
            self.send_header("content-type", {"js": "text/javascript", "html": "text/html", "json": "application/json"}.get(n.rsplit(".", 1)[-1], "application/octet-stream"))
            self.end_headers(); self.wfile.write((root / n).read_bytes())
        def do_POST(self):
            body = self.rfile.read(int(self.headers["content-length"]))
            m = re.fullmatch(r"/frame/([\w-]+)/(\d+)", self.path)
            if m:
                d = out / m[1]; d.mkdir(parents=True, exist_ok=True); (d / f"{m[2]}.png").write_bytes(body)
            elif self.path == "/log":
                text = body.decode(); print(text, flush=True)
                if text.startswith("ERROR"): failed.append(text)
            elif self.path == "/done":
                done.set()
            self.send_response(200); self.end_headers()
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    prof = out / "profile"; prof.mkdir()
    (prof / "user.js").write_text('user_pref("dom.max_script_run_time",0);user_pref("privacy.reduceTimerPrecision",false);user_pref("gfx.canvas.accelerated",false);\n')
    p = subprocess.Popen(["firefox", "--headless", "--no-remote", "--profile", str(prof), f"http://127.0.0.1:{srv.server_port}/bake.html"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ok = done.wait(3000)
    p.terminate(); p.wait(20)
    srv.shutdown()
    assert ok and not failed, "render failed"


def webp(path):
    b = io.BytesIO(); Image.open(path).convert("RGBA").save(b, "WEBP", quality=QUALITY, alpha_quality=90, method=4); return b.getvalue()


def ramp(ref, target):
    """256 RGB entries: reference luminance -> the target colour at those pixels."""
    sums = [[0, 0, 0, 0] for _ in range(256)]
    for r, t in zip(Image.open(ref).convert("RGBA").getdata(), Image.open(target).convert("RGBA").getdata()):
        if r[3] > 200 and t[3] > 200:
            s = sums[(r[0] * 54 + r[1] * 183 + r[2] * 19) >> 8]
            s[0] += t[0]; s[1] += t[1]; s[2] += t[2]; s[3] += 1
    known = {i: [s[k] / s[3] for k in range(3)] for i, s in enumerate(sums) if s[3]}
    keys, table = sorted(known), bytearray()
    for i in range(256):
        lo = max((k for k in keys if k <= i), default=keys[0]); hi = min((k for k in keys if k >= i), default=keys[-1])
        f = 0 if hi == lo else (i - lo) / (hi - lo)
        table += bytes(round(known[lo][k] * (1 - f) + known[hi][k] * f) for k in range(3))
    return bytes(table)


def pack(frames, owner):
    names = [(n, fps) for n, _, fps, _, _ in CLIPS] + [(n, 1) for n in ["still", "asleep", "smallstill", "smallasleep"]]
    data = bytearray(b"PBOT" + struct.pack("<I", len(names)))
    for name, fps in names:
        files = sorted((frames / f"{owner}-{name}").glob("*.png"))
        assert files, f"no frames for {owner}-{name}"
        data += struct.pack("<B", len(name)) + name.encode() + struct.pack("<HI", fps, len(files))
        for f in files:
            w = webp(f); data += struct.pack("<I", len(w)) + w
    (OUT / f"{owner}.bots").write_bytes(data)
    return len(data)


with tempfile.TemporaryDirectory(dir=pathlib.Path.home() / ".cache") as tmp:
    tmp = pathlib.Path(tmp); root = tmp / "site"; frames = tmp / "frames"; root.mkdir(); frames.mkdir()
    licence = site(root)
    start = time.time(); render(root, frames)
    OUT.mkdir(parents=True, exist_ok=True)
    total = sum(pack(frames, o) for o in SHAPES + ["orbie"])
    ramps = b"".join(ramp(frames / f"tone-0-{sh}" / "0000.png", frames / f"tone-{i + 1}-{sh}" / "0000.png") for sh in SHADINGS for i in range(len(TONES)))
    (OUT / "ramps.bin").write_bytes(ramps)
    (OUT / "NOTICE.md").write_text(f"Bot frames rendered by `rust/tools/bake-bots/bake.py` with `bot-avatars` {VERSION}.\n\n```\n{licence}```\n")
    print(f"{total / 1e6:.1f} MB in {time.time() - start:.0f} s")
