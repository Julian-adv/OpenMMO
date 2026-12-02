import { readFileSync } from 'node:fs'

/** Parts of each outfit fitted by tools/blender-scripts/fit_female_outfit.py, by outfit. */
export const femaleOutfits = JSON.parse(readFileSync(new URL('./female-outfits.json', import.meta.url), 'utf8'))

export const fittedDirectory = (outfit, part) => `assets/items/female_${outfit}_outfit/${part}/fitted_v1`
export const fittedPart = (outfit, part) => `${fittedDirectory(outfit, part)}/${part}_female_${outfit}.glb`
