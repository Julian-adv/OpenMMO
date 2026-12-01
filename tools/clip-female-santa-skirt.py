"""Trim the Santa skirt's waistband along the bodice's lower edge.

The band was generated to tuck under the bodice; at the front of each hip its top ended in a corner that stood out
of the bodice as a flap. The band is cut along a smooth curve ABOVE (m) over the bodice's lower edge, splitting
the triangles the cut crosses.

.venv/bin/python tools/clip-female-santa-skirt.py
"""
import hashlib
import json
from pathlib import Path

import numpy as np

from lib.glb import read_glb
from lib.glb_accessors import accessor
from outfits.mannequin import Source

ROOT = Path(__file__).resolve().parents[1]
DIRECTORY = ROOT / 'assets/items/female_santa_outfit'
SOURCE = DIRECTORY / 'tripo_skirt_v1/segmented.glb'
OUTPUT = DIRECTORY / 'tripo_skirt_v1/trimmed.glb'
BODICE = DIRECTORY / 'tripo_top_v1/segmented.glb'
# The fit lifts the skirt by this much (m, `offset_z` of the santa bottom) and not the bodice.
LIFT = .012
ABOVE = .015
BINS = 72

source = Source(SOURCE)
bodice_doc, bodice_binary = read_glb(BODICE)
bodice = np.vstack([accessor(bodice_doc, bodice_binary, primitive['attributes']['POSITION'])
                    for mesh in bodice_doc['meshes'] for primitive in mesh['primitives']]).astype(float)
bodice = bodice[(bodice[:, 1] < 1.3) & (np.abs(bodice[:, 0]) < .25)]
turn = lambda points: (np.arctan2(points[:, 0], points[:, 2]) + np.pi) / (2 * np.pi) * BINS
edge = np.full(BINS, np.inf)
np.minimum.at(edge, turn(bodice).astype(int) % BINS, bodice[:, 1])
filled = np.isfinite(edge)
edge = np.interp(np.arange(BINS), np.flatnonzero(filled), edge[filled], period=BINS)
edge = np.convolve(np.r_[edge[-2:], edge, edge[:2]], np.ones(5) / 5, 'valid')

position = turn(source.points) - .5
low = np.floor(position).astype(int)
share = position - low
curve = edge[low % BINS] * (1 - share) + edge[(low + 1) % BINS] * share
value = source.points[:, 1] + LIFT - curve - ABOVE

skirt = np.vstack([source.faces])
side = value[skirt] > 0
crossing = side.any(1) & ~side.all(1)
made, added, kept = {}, [], [skirt[~side.any(1)]]


def cut(a, b):
    key = (min(a, b), max(a, b))
    if key not in made:
        t = value[a] / (value[a] - value[b])
        shading = source.normals[a] + t * (source.normals[b] - source.normals[a])
        added.append((source.points[a] + t * (source.points[b] - source.points[a]),
                      shading / np.linalg.norm(shading), source.uv[a] + t * (source.uv[b] - source.uv[a])))
        made[key] = len(source.points) + len(added) - 1
    return made[key]


for triangle, above in zip(skirt[crossing], side[crossing]):
    if above.sum() == 1:
        a, b, c = np.roll(triangle, -int(np.flatnonzero(above)[0]))
        ab, ac = cut(a, b), cut(a, c)
        kept.append(np.array([[ab, b, c], [ab, c, ac]]))
    else:
        a, b, c = np.roll(triangle, -int(np.flatnonzero(~above)[0]))
        kept.append(np.array([[a, cut(a, b), cut(a, c)]]))
source.points = np.vstack([source.points, [x[0] for x in added]])
source.normals = np.vstack([source.normals, [x[1] for x in added]])
source.uv = np.vstack([source.uv, [x[2] for x in added]])
parts = {'skirt': np.vstack(kept)}
source.write(OUTPUT, parts)
report = {'tool': 'tools/clip-female-santa-skirt.py', 'source_sha256': hashlib.sha256(SOURCE.read_bytes()).hexdigest(),
          'bodice': str(BODICE.relative_to(ROOT)), 'above_m': ABOVE, 'lift_m': LIFT,
          'parts': source.part_report(parts), 'output_sha256': hashlib.sha256(OUTPUT.read_bytes()).hexdigest()}
(OUTPUT.parent / 'trimmed.json').write_text(json.dumps(report, indent=2) + '\n')
print(json.dumps(report, indent=1))
