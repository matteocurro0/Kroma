#!/usr/bin/env python3
"""Makes `crates/kroma-motore/dati/mondo.bin`, the world Kroma's map is drawn from.

    python3 tools/mappa.py <folder with Natural Earth's geojson files>

The files are the 1:10m ones of https://github.com/nvkelso/natural-earth-vector (public domain):
land, minor_islands, lakes, urban_areas, rivers_lake_centerlines, admin_0_boundary_lines_land,
roads, populated_places, admin_0_countries. Lines are thinned to what a map this coarse can show.

Format, deflated: for each layer u32 shapes; for each shape u8 rank, u32 points, then zigzag
varints of the steps in 1/20000 of a degree. After the layers, text lines:
the countries ("=name") and the towns, each with its names in LINGUE.
"""
import json, math, struct, sys, zlib

DIR = sys.argv[1]
GIRO = 20000


def carica(nome):
    with open(f"{DIR}/ne_10m_{nome}.geojson") as f:
        return json.load(f)["features"]


def sfoltisci(p, tol):
    """Douglas-Peucker, without recursion."""
    if len(p) < 3:
        return p
    tieni = [False] * len(p)
    tieni[0] = tieni[-1] = True
    pila = [(0, len(p) - 1)]
    while pila:
        a, b = pila.pop()
        (ax, ay), (bx, by) = p[a], p[b]
        dx, dy = bx - ax, by - ay
        q = dx * dx + dy * dy
        peggio, dove = tol, 0
        for i in range(a + 1, b):
            x, y = p[i]
            t = max(0, min(1, ((x - ax) * dx + (y - ay) * dy) / q)) if q else 0
            d = math.hypot(x - ax - dx * t, y - ay - dy * t)
            if d > peggio:
                peggio, dove = d, i
        if dove:
            tieni[dove] = True
            pila += [(a, dove), (dove, b)]
    return [v for v, si in zip(p, tieni) if si]


def linee(g):
    t, c = g["type"], g["coordinates"]
    if t == "Polygon":
        return c
    if t == "MultiPolygon":
        return [a for p in c for a in p]
    return [c] if t == "LineString" else c


def varint(v, fuori):
    v = v * 2 if v >= 0 else -v * 2 - 1
    while v > 127:
        fuori.append(v & 127 | 128)
        v >>= 7
    fuori.append(v)


def strato(voci, tol, minimo):
    fuori, n = bytearray(), 0
    for rango, p in voci:
        # A closed ring keeps its shape better in two halves.
        p = [(x[0], x[1]) for x in p]
        m = len(p) // 2
        p = sfoltisci(p[: m + 1], tol)[:-1] + sfoltisci(p[m:], tol) if len(p) > 4 else p
        if len(p) < minimo:
            continue
        fuori += struct.pack("<BI", min(int(rango), 20), len(p))
        px = py = 0
        for x, y in p:
            x, y = round(x * GIRO), round(y * GIRO)
            varint(x - px, fuori)
            varint(y - py, fuori)
            px, py = x, y
        n += 1
    print(n, "shapes", len(fuori))
    return struct.pack("<I", n) + bytes(fuori)


def voci(nome, rango=lambda p: p.get("scalerank", 0)):
    return [(max(0, rango(f["properties"]) or 0), l) for f in carica(nome) if f["geometry"] for l in linee(f["geometry"])]


out = bytearray()
out += strato(voci("land") + voci("minor_islands"), 0.002, 4)
out += strato(voci("lakes"), 0.003, 4)
out += strato(voci("urban_areas"), 0.006, 4)
out += strato(voci("rivers_lake_centerlines"), 0.004, 2)
out += strato(voci("admin_0_boundary_lines_land"), 0.003, 2)
strade = [
    (0 if f["properties"]["type"] == "Major Highway" else 1, l)
    for f in carica("roads")
    if f["geometry"] and f["properties"]["type"] in ("Major Highway", "Secondary Highway")
    for l in linee(f["geometry"])
]
out += strato(strade, 0.006, 2)
LINGUE = ("ES", "FR", "IT", "PT", "HI", "BN", "ZH")


def nomi(p, inglese):
    """The name in the other languages, empty where it is the English one."""
    v = [(p.get(f"NAME_{l}") or "").replace("\t", " ") for l in LINGUE]
    return "\t".join("" if n == inglese else n for n in v)


paesi = {}
for f in carica("admin_0_countries"):
    p = f["properties"]
    paesi[p["ADM0_A3"]] = (p["ADMIN"], nomi(p, p["ADMIN"]))
righe = [f"={a}\t{b}" for a, b in sorted(paesi.values())]
luoghi = []
for f in carica("populated_places"):
    p = f["properties"]
    nome = p.get("NAME_EN") or p["NAME"]
    stato = paesi.get(p["ADM0_A3"], (p["ADM0NAME"] or "", ""))[0]
    riga = f"{nome}\t{p['ADM1NAME'] or ''}\t{stato}\t{p['LATITUDE']:.4f}\t{p['LONGITUDE']:.4f}\t{p['POP_MAX'] or 0}"
    luoghi.append((-(p["POP_MAX"] or 0), riga + "\t" + nomi(p, nome)))
luoghi.sort()
righe += [r for _, r in luoghi]
out += "\n".join(righe).encode()
z = zlib.compress(bytes(out), 9)
open("crates/kroma-motore/dati/mondo.bin", "wb").write(z)
print(len(out), "->", len(z))
