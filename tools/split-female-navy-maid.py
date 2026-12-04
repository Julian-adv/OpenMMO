"""Cut the navy maid top, skirt, and ankle-strap boots off the blue mannequin.

.venv/bin/python tools/split-female-navy-maid.py
"""
import hashlib
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from lib.glb import read_glb
from outfits.female_boot_pose import heel_posed_skin
from outfits.mannequin import Source

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / 'assets/items/female_navy_maid_outfit'
BODY = ROOT / 'assets/modular_human_female_01/rig_v1/female-base.glb'
MANNEQUIN_BLUE = -50
MANNEQUIN_PIECE = 200
# Bright sky-blue mannequin sits above B=170; dark navy fabric peaks around B=40..80.
NAVY_BLUE_MAX = 130


def split_part(folder, kind, head_limit, target, lift, *, green=False):
    directory = BASE / folder
    source_path = directory / 'model_url.glb'
    source = Source(source_path)
    if green:
        source.warmth[source.colour[:, :, 1] > source.colour[:, :, 2]] = 0
    source.warmth[source.colour[:, :, 2] < NAVY_BLUE_MAX] = 0
    faces = source.faces
    blue = source.mannequin_faces(MANNEQUIN_BLUE, MANNEQUIN_PIECE, cloth_stays=True)

    mannequin = np.unique(faces[blue])
    scale = target[:, 1].max() / np.ptp(source.points[:, 1])
    offset = np.array([0, target[:, 1].max() - scale * source.points[mannequin][:, 1].max(), 0])
    fit = source.align(mannequin, target, scale, offset, upright=True)
    fit['heel_lift_m'] = lift

    keep = faces[~blue]
    labels = source.components(keep)
    unique_labels, counts = np.unique(labels, return_counts=True)
    components = []
    kept = []
    for label in unique_labels[np.argsort(-counts)]:
        triangles = keep[labels == label]
        low, high = source.extent(triangles)
        components.append({
            'triangles': len(triangles),
            'min': low.round(3).tolist(),
            'max': high.round(3).tolist(),
        })
        if len(triangles) >= 20 and low[1] < head_limit:
            kept.append(triangles)

    if kind == 'boots':
        sides = [sum(source.extent(piece))[0] > 0 for piece in kept]
        parts = {
            name: np.vstack([piece for piece, left in zip(kept, sides) if left == (name == 'left_boots')])
            for name in ('left_boots', 'right_boots')
        }
    else:
        parts = {kind: np.vstack(kept)}

    output = directory / 'segmented.glb'
    source.write(output, parts)
    report = {
        'tool': 'tools/split-female-navy-maid.py',
        'source': str(source_path.relative_to(ROOT)),
        'source_sha256': hashlib.sha256(source_path.read_bytes()).hexdigest(),
        'body': str(BODY.relative_to(ROOT)),
        'alignment': fit,
        'source_triangles': len(faces),
        'mannequin_triangles': int(blue.sum()),
        'sole_height_m': float(source.points[:, 1].min()),
        'components': components[:24],
        'parts': source.part_report(parts),
        'output': str(output.relative_to(ROOT)),
        'output_sha256': hashlib.sha256(output.read_bytes()).hexdigest(),
    }
    (directory / 'split.json').write_text(json.dumps(report, indent=2) + '\n')
    print(f'=== {folder} ({kind}) ===')
    print(json.dumps({
        'alignment': {k: round(v, 4) if isinstance(v, float) else v for k, v in fit.items() if k != 'rotation'},
        'mannequin_triangles': report['mannequin_triangles'],
        'components': report['components'][:10],
        'parts': report['parts'],
        'output_sha256': report['output_sha256'],
    }, indent=2))


if __name__ == '__main__':
    target, lift = heel_posed_skin(*read_glb(BODY))
    split_part('tripo_top_v1', 'top', 1.62, target, lift)
    split_part('tripo_skirt_v1', 'skirt', 1.25, target, lift)
    split_part('tripo_boots_v1', 'boots', 0.95, target, lift, green=True)
