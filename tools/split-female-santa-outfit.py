"""Cut the Santa headband and boots off the blue mannequin and bob hair they were generated on.

The bodice and skirt of this generation are not used: each was generated again alone (tripo_top_v1, tripo_skirt_v1).

.venv/bin/python tools/split-female-santa-outfit.py
"""
import hashlib
import json
from pathlib import Path

import numpy as np

from lib.glb import read_glb
from lib.glb_accessors import accessor
from outfits.female_boot_pose import heel_pose
from outfits.mannequin import FACING, Source

ROOT = Path(__file__).resolve().parents[1]
BODY = ROOT / 'assets/modular_human_female_01/rig_v1/female-base.glb'
# The mannequin wore the default bob, so the headband was generated resting on hair.
HAIR = ROOT / 'assets/modular_human_female_01/hair/tripo_knight_bob_v1/fitted_v1/hair_female_knight_bob.glb'
DIRECTORY = ROOT / 'assets/items/female_santa_outfit/tripo_multiview_v2'
SOURCE = DIRECTORY / 'model_url.glb'
MANNEQUIN_BLUE = -15
MANNEQUIN_PIECE = 30
# Pieces wholly above this height (m) are the headband with its ears and holly; pieces reaching the floor are boots.
HEAD = 1.65
FLOOR = .1

source = Source(SOURCE)
faces = source.faces
blue = source.face_share(source.warmth < MANNEQUIN_BLUE, faces) > .5
around = source.neighbours()
for _ in range(3):
    blue = np.array([sum(not blue[other] for other in near) for near in around]) < 2
labels = source.components(faces[blue])
blue[np.flatnonzero(blue)[np.bincount(labels)[labels] < MANNEQUIN_PIECE]] = False

body_doc, body_binary = read_glb(BODY)
skin = body_doc['meshes'][0]['primitives'][0]['attributes']
rest = accessor(body_doc, body_binary, skin['POSITION']).astype(float)
joints = accessor(body_doc, body_binary, skin['JOINTS_0']).astype(int)
weights = accessor(body_doc, body_binary, skin['WEIGHTS_0']).astype(float)
deformation = heel_pose(body_doc, body_binary, degrees=30)[0]
target = np.einsum('vj,vjab,vb->va', weights, deformation[joints], np.c_[rest, np.ones(len(rest))])[:, :3]
lift = -target[:, 1].min()
target[:, 1] += lift
hair_doc, hair_binary = read_glb(HAIR)
hair = accessor(hair_doc, hair_binary, hair_doc['meshes'][0]['primitives'][0]['attributes']['POSITION']).astype(float)
hair[:, 1] += lift
span = np.ptp(target[:, 0])
target = np.vstack([target, hair])
mannequin = np.unique(faces[blue])
# Bare arms from fingertip to fingertip fix the size.
scale = span / np.ptp((source.points @ FACING.T)[:, 0])
offset = np.array([0, -scale * source.points[:, 1].min(), 0])
fit = source.align(mannequin, target, scale, offset, rescale=False)
fit['heel_lift_m'] = lift

keep = faces[~blue]
labels = source.components(keep)
pieces = []
for label in sorted(np.unique(labels), key=lambda label: -(labels == label).sum()):
    triangles = keep[labels == label]
    low, high = source.extent(triangles)
    pieces.append((triangles, low, high))
parts = {}
for triangles, low, high in pieces:
    if low[1] > HEAD:
        parts.setdefault('helmet', []).append(triangles)
    elif low[1] < FLOOR:
        parts.setdefault('left_boots' if (low + high)[0] > 0 else 'right_boots', []).append(triangles)
parts = {name: np.vstack(groups) for name, groups in parts.items()}

output = DIRECTORY / 'segmented.glb'
source.write(output, parts)
report = {'tool': 'tools/split-female-santa-outfit.py', 'source': str(SOURCE.relative_to(ROOT)),
          'source_sha256': hashlib.sha256(SOURCE.read_bytes()).hexdigest(), 'body': str(BODY.relative_to(ROOT)),
          'hair': str(HAIR.relative_to(ROOT)), 'alignment': fit, 'source_triangles': len(faces),
          'mannequin_triangles': int(blue.sum()),
          'components': [{'triangles': len(t), 'min': lo.round(3).tolist(), 'max': hi.round(3).tolist()} for t, lo, hi in pieces],
          'parts': source.part_report(parts),
          'output': str(output.relative_to(ROOT)), 'output_sha256': hashlib.sha256(output.read_bytes()).hexdigest()}
(DIRECTORY / 'split.json').write_text(json.dumps(report, indent=2) + '\n')
print(json.dumps({key: report[key] for key in ('mannequin_triangles', 'parts')}, indent=1))
