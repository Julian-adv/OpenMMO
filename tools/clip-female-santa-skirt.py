"""Trim the Santa skirt's waistband along the bodice's lower edge.

At the front of each hip the band ended in a corner that stood out of the bodice as a flap.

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
# Height (m) of the cut over the bodice's lower edge, in the skirt's coordinates: the fit then raises the skirt
# 1.2 cm (`offset_z`), which puts the cut 1.5 cm over the edge.
ABOVE = .003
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


def above_cut(points):
    position = turn(points) - .5
    low = np.floor(position).astype(int)
    share = position - low
    return points[:, 1] - edge[low % BINS] * (1 - share) - edge[(low + 1) % BINS] * share - ABOVE


skirt = source.clip(source.faces, value=above_cut(source.points))
parts = {'skirt': skirt[above_cut(source.points[skirt].mean(1)) < 0]}
source.write(OUTPUT, parts)
report = {'tool': 'tools/clip-female-santa-skirt.py', 'source_sha256': hashlib.sha256(SOURCE.read_bytes()).hexdigest(),
          'bodice': str(BODICE.relative_to(ROOT)), 'above_m': ABOVE,
          'parts': source.part_report(parts), 'output_sha256': hashlib.sha256(OUTPUT.read_bytes()).hexdigest()}
(OUTPUT.parent / 'trimmed.json').write_text(json.dumps(report, indent=2) + '\n')
print(json.dumps(report, indent=1))
