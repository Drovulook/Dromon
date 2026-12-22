// Portage de `WorldSampler::height` (terrain_generation/generation/world_sampler/height.rs) :
// altitude finale d'une colonne, carte macro + détail.
//
//   h = seaLevel + profilCôtier(d) + w(2 − w) · montagne + (1 − w) · collinesCôte(d)
//
// `d` (distance signée à la côte, > 0 terre) et `w` (masque des chaînes ∈ [0, 1]) viennent
// de la carte macro, interpolés en bicubique. On mélange des HAUTEURS, pas des paramètres
// (cf. Architecture/Generation-Monde.md).
#pragma once
#include "terrain/lib/height_field.slang"

// Points du profil côtier au plus (`CoastProfile::points`, world_macro.ron).
static const uint MAX_COAST_POINTS = 16;
// Largeur (voxels) de l'arrondi bosse/creux des collines autour de 0 (`HOLLOW_SMOOTH`).
static const float HOLLOW_SMOOTH = 30.0;

// ⚠ Dispositions synchronisées avec les miroirs Rust (`GpuHillsCoastParams`,
// `GpuWorldHeightParams`). Scalaires de 4 octets seulement, comme `HeightParams`.

// Raccord des collines à la côte. Sens des réglages : `HillsCoastParams` (detail.rs).
struct HillsCoastParams {
  float fade;
  float cliffSharpness;
  float cliffMinHeight;
  float cliffMinEdge;
  float cliffPlateauFade;
  float cliffEdge;
  float cliffNearSpread;
  float cliffFrequency;
  float cliffThreshold;
  float lowStart;
  float lowFade;
  // Table du bruit des falaises (graine `seed + 2` côté CPU).
  uint cliffPermutationStart;
};

// Forme d'une grille de la carte macro (`GridShape`) : `cellCount²` cellules carrées de
// côté `cellSize`, coin (−X, −Y) en `(origin, origin)`. Valeur d'une cellule = valeur en
// son CENTRE.
struct MacroGridShape {
  float origin;
  float cellSize;
  uint cellCount;
};

struct WorldHeightParams {
  HeightParams mountain;
  HeightParams hills;
  HillsCoastParams hillsCoast;
  float seaLevel;
  // Forme commune aux grilles `coastDistance` et `mountainMask` (même grille fine).
  MacroGridShape macroGrid;
  // Profil côtier : points `(coastDistances[i], coastHeights[i])` reliés par des segments,
  // distances strictement croissantes, constant au-delà des extrémités. Deux tableaux de
  // scalaires plutôt qu'un `float2[]`, aligné sur 8 octets en std430 (bourrage à gérer
  // à la main côté Rust).
  uint coastPointCount;
  float coastDistances[MAX_COAST_POINTS];
  float coastHeights[MAX_COAST_POINTS];
};

// Accès à une grille de la carte macro, quel que soit son stockage : texture dans le
// moteur, buffer dans un test. `cell` est toujours dans la grille (bornée par l'appelant).
interface IMacroGrid {
  float cellValue(int2 cell);
};

// Spline de Catmull-Rom sur 4 valeurs régulièrement espacées, en `t` ∈ [0, 1] entre
// `values[1]` et `values[2]`. Passe par les valeurs (contrairement à une B-spline) et
// donne une pente continue : le bilinéaire, seulement continu, plisserait le relief
// tous les `cellSize` voxels.
float catmullRom(float4 values, float t) {
  return 0.5 * (2.0 * values.y
              + (values.z - values.x) * t
              + (2.0 * values.x - 5.0 * values.y + 4.0 * values.z - values.w) * t * t
              + (3.0 * (values.y - values.z) + values.w - values.x) * t * t * t);
}

// Valeur interpolée en bicubique à la colonne monde `columnPos` (`MacroGrid::sample_bicubic`).
// Hors de la grille, les cellules du bord sont répétées.
float macroBicubic<Grid : IMacroGrid>(Grid grid, MacroGridShape shape, float2 columnPos) {
  int lastCell = int(shape.cellCount) - 1;
  // Coordonnées en cellules, comptées depuis le CENTRE de la cellule 0 (d'où le − 0,5).
  float2 gridPos = clamp((columnPos - shape.origin) / shape.cellSize - 0.5, 0.0, float(lastCell));
  int2 baseCell = int2(floor(gridPos));
  float2 t = gridPos - float2(baseCell);

  // Catmull-Rom sur les lignes `baseCell.y − 1 … + 2`, puis sur la colonne obtenue.
  float4 rowValues;
  for (int row = 0; row < 4; row++) {
    int y = clamp(baseCell.y + row - 1, 0, lastCell);
    float4 cells = float4(
        grid.cellValue(int2(clamp(baseCell.x - 1, 0, lastCell), y)),
        grid.cellValue(int2(baseCell.x, y)),
        grid.cellValue(int2(clamp(baseCell.x + 1, 0, lastCell), y)),
        grid.cellValue(int2(clamp(baseCell.x + 2, 0, lastCell), y)));
    rowValues[row] = catmullRom(cells, t.x);
  }
  return catmullRom(rowValues, t.y);
}

// Altitude du profil côtier (relative à `seaLevel`) à la distance `coastDistance`.
float coastProfile(WorldHeightParams params, float coastDistance) {
  uint last = params.coastPointCount - 1;
  if (coastDistance <= params.coastDistances[0]) return params.coastHeights[0];
  if (coastDistance >= params.coastDistances[last]) return params.coastHeights[last];
  // Premier segment dont la fin dépasse `coastDistance` (le profil a une poignée de
  // points : un parcours linéaire suffit).
  uint segment = 0;
  while (segment < last - 1 && coastDistance >= params.coastDistances[segment + 1]) {
    segment++;
  }
  float startDistance = params.coastDistances[segment];
  float endDistance = params.coastDistances[segment + 1];
  float startHeight = params.coastHeights[segment];
  float endHeight = params.coastHeights[segment + 1];
  return startHeight
       + (endHeight - startHeight) * (coastDistance - startDistance) / (endDistance - startDistance);
}

// `max(x, 0)` adouci sur `|x| < smoothing` (smooth max polynomial d'Inigo Quilez) : pente
// continue, au prix d'un surplus de `smoothing/4` en `x = 0`. Toujours ≥ `x`.
float smoothMax0(float x, float smoothing) {
  float t = max(smoothing - abs(x), 0.0) / smoothing;
  return max(x, 0.0) + t * t * smoothing * 0.25;
}

// Bosse `bump` ≥ 0 des collines, raccordée à la côte (`coastDistance` > 0) : pente douce,
// ou falaise là où un bruit basse fréquence dépasse `cliffThreshold`. Détails et
// justification de chaque terme : `coastal_bump` (height.rs).
//
// Falaise de hauteur C = marche de pente max `cliffSharpness`, largeur
// `1,5 · C / cliffSharpness` (pente max d'un smoothstep = 1,5 × hauteur / largeur), puis
// pente douce pour le reste `bump − C`. La raideur ne dépend pas de C : en bord de zone,
// la falaise rapetisse sans s'adoucir.
float coastalBump(HillsCoastParams coast, StructuredBuffer<uint> permutations, float2 columnPos,
                  float coastDistance, float bump) {
  // Au-delà de la plus large falaise possible (C = bump) et des fondus doux, le résultat
  // ne dépend pas du bruit : on évite de l'évaluer.
  if (coastDistance >= max(coast.fade, coast.cliffPlateauFade)
      && coastDistance >= 1.5 * bump / coast.cliffSharpness) {
    return bump;
  }
  float cliffNoise =
      noiseValue(permutations, coast.cliffPermutationStart, columnPos * coast.cliffFrequency);
  float threshold = coast.cliffThreshold;

  // Proximité d'une zone de falaise : 1 dès le seuil. Près des falaises, le fondu doux est
  // raccourci (`cliffPlateauFade`) pour que la côte voisine rejoigne vite le plateau, au
  // lieu de laisser une marche latérale s'enfoncer dans les terres.
  float nearCliff = smoothstep(threshold - coast.cliffNearSpread, threshold, cliffNoise);
  float gentleFade = coast.fade + (coast.cliffPlateauFade - coast.fade) * nearCliff;
  float gentle = smoothstep(0.0, gentleFade, coastDistance);

  // Hauteur de falaise visée, puis seuil : sous `cliffMinHeight`, pas de falaise (seule
  // une bande étroite, `cliffMinEdge`, reste intermédiaire).
  float targetCliff = smoothstep(threshold, threshold + coast.cliffEdge, cliffNoise) * bump;
  float minHeight = coast.cliffMinHeight;
  float gate = minHeight > 0.0 ? smoothstep(coast.cliffMinEdge * minHeight, minHeight, targetCliff) : 1.0;
  float cliffHeight = targetCliff * gate;
  if (cliffHeight <= 0.0) return bump * gentle;

  float cliffWidth = 1.5 * cliffHeight / coast.cliffSharpness;
  return cliffHeight * smoothstep(0.0, cliffWidth, coastDistance) + (bump - cliffHeight) * gentle;
}

// Altitude (voxels) de la colonne monde `columnPos`. `coastDistanceGrid` et
// `mountainMaskGrid` : grilles de la carte macro, de forme `params.macroGrid`.
float worldHeight<Grid : IMacroGrid>(WorldHeightParams params, StructuredBuffer<uint> permutations,
                                     Grid coastDistanceGrid, Grid mountainMaskGrid,
                                     float2 columnPos) {
  float coastDistance = macroBicubic(coastDistanceGrid, params.macroGrid, columnPos);
  // Catmull-Rom déborde légèrement de [0, 1] au pied des chaînes.
  float mountainMask = saturate(macroBicubic(mountainMaskGrid, params.macroGrid, columnPos));
  float height = params.seaLevel + coastProfile(params, coastDistance);

  // `> 0`, pas `> ε` : un seuil créerait une marche de `ε × hauteur`. Les tests évitent
  // aussi les fBm (le plus cher) là où leur poids est nul.
  if (mountainMask > 0.0) {
    // `w(2 − w)` plutôt que `w` : le relief rugueux démarre plus tôt sur le piémont, avec
    // une pente nulle en w = 0 (pas de pli au bord du piémont).
    height += mountainMask * (2.0 - mountainMask) * heightField(params.mountain, permutations, columnPos);
  }
  // Collines seulement à terre et hors de l'axe des chaînes.
  if (coastDistance > 0.0 && mountainMask < 1.0) {
    HillsCoastParams coast = params.hillsCoast;
    float hills = heightField(params.hills, permutations, columnPos);
    // Bosses (> 0) et creux (< 0) séparés en douceur : un `max` net plisserait le
    // terrain sur l'isoligne 0.
    float bump = smoothMax0(hills, HOLLOW_SMOOTH);
    // Creux tenus loin de la côte : sinon le terrain passerait sous la mer.
    float hollowWeight = smoothstep(coast.lowStart, coast.lowFade, coastDistance);
    height += (1.0 - mountainMask)
            * (coastalBump(coast, permutations, columnPos, coastDistance, bump)
               + hollowWeight * (hills - bump));
  }
  return height;
}
