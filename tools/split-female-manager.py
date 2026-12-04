"""Cut the manager top, skirt, and ankle boots off the blue mannequin.

.venv/bin/python tools/split-female-manager.py
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from lib.glb import read_glb
from outfits.female_boot_pose import heel_posed_skin
from outfits.mannequin import split_part

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / 'assets/items/female_manager_outfit'
BODY = ROOT / 'assets/modular_human_female_01/rig_v1/female-base.glb'

if __name__ == '__main__':
    target, lift = heel_posed_skin(*read_glb(BODY))
    common = dict(tool='tools/split-female-manager.py', body=BODY, root=ROOT)
    split_part(BASE / 'tripo_top_v1', 'top', 1.62, target, lift, **common)
    split_part(BASE / 'tripo_skirt_v1', 'skirt', 1.25, target, lift, **common)
    split_part(BASE / 'tripo_boots_v1', 'boots', 0.55, target, lift, **common)
