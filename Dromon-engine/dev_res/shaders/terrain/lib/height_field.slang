// Portage de `HeightField` (terrain_generation/generation/height_field.rs) : altitude
// d'une colonne par fBm (somme d'octaves de bruit) avec érosion, domain warping et
// carte de massifs. Le fichier Rust reste la référence détaillée.
//
// Seul écart volontaire avec le CPU : le gradient du bruit, nécessaire à l'érosion, est
// analytique (`superSimplex2`) au lieu de différences finies avant. Un appel de bruit
// par octave au lieu de trois, et pas d'effondrement de précision en `float` loin de
// l'origine (une différence finie d'écart 1e-3 y tomberait sous l'arrondi).
#pragma once
#include "common/supersimplex.slang"

// ⚠ Disposition synchronisée avec `GpuHeightParams` (Rust) : mêmes champs, même ordre.
// Uniquement des scalaires de 4 octets → disposition std430 identique à `#[repr(C)]`
// (un `float3` y serait aligné sur 16 octets et demanderait un bourrage manuel).
// Sens de chaque réglage : `HeightParams` dans config/world_gen/detail.rs.
struct HeightParams {
  float baseHeight;
  float amplitude;
  float frequency;
  uint octaves;
  float lacunarity;
  float gain;
  float erosion;
  float ridge;
  float lowlandFlatness;
  float ridgeAltitude;
  float ridgeSmoothness;
  float massifFrequency;
  float massifLow;
  float massifHigh;
  float massifMin;
  float warpFrequency;
  float warpAmplitude;
  // Indice du début de la table de permutation de ce champ dans le buffer des tables :
  // le CPU donne une graine propre à chaque champ (montagne, collines…), le GPU range
  // toutes les tables bout à bout dans un seul buffer.
  uint permutationStart;
};

// Décalage du point d'échantillonnage propre à chaque octave : sans lui, toutes les
// octaves partageraient l'origine du réseau et leurs motifs s'aligneraient.
static const float OCTAVE_OFFSETS[8] = { 0.0, 137.3, 411.9, 79.1, 263.5, 521.7, 191.3, 347.9 };
// Décalages (espace bruit) des champs auxiliaires : décorrélés des octaves alors qu'ils
// lisent la même table de permutation.
static const float MASSIF_OFFSET = 877.3;
static const float WARP_OFFSET_X = 311.7;
static const float WARP_OFFSET_Y = 653.1;
// Bruit de contrôle qui perturbe l'altitude grossière (cf. `heightFieldFbm`).
static const float CONTROL_OFFSET = 2048.0;
static const float CONTROL_JITTER = 0.18;

// Variante C2 de smoothstep (quintique de Perlin) : pas de saut de courbure aux bornes,
// donc pas de liseré d'éclairage (bande de Mach) le long des seuils.
float smootherstep(float edge0, float edge1, float x) {
  float t = saturate((x - edge0) / (edge1 - edge0));
  return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

// Écart-type et moyenne de `(1 − ridge)·n + ridge·(1 − |n|)`, en forme fermée (constantes
// mesurées sur SuperSimplex 2D, cf. `value_std` en Rust). Servent à renormaliser une
// octave dont le mélange ridged varie avec l'altitude.
float ridgedValueStd(float ridge) {
  float smoothPart = (1.0 - ridge) * 0.4196; // écart-type de n
  float ridgedPart = ridge * 0.2227;          // écart-type de |n|
  // Cov[n, |n|] = 0 (n symétrique, |n| paire) : les variances s'additionnent.
  return sqrt(smoothPart * smoothPart + ridgedPart * ridgedPart);
}
float ridgedValueMean(float ridge) {
  return 0.6444 * ridge; // E[n] = 0 : seule la part ridged, E[1 − |n|], compte
}

float noiseValue(StructuredBuffer<uint> permutations, uint permutationStart, float2 noisePos) {
  return superSimplex2(permutations, permutationStart, noisePos).x;
}

// Domain warping : position déplacée par un petit champ de bruit, `pos + warp(pos)`.
// Plie et allonge les chaînes, fait serpenter les vallées.
float2 heightFieldWarp(HeightParams params, StructuredBuffer<uint> permutations, float2 columnPos) {
  if (params.warpAmplitude == 0.0) return columnPos;
  float2 warpNoisePos = columnPos * params.warpFrequency;
  // Deux bruits décorrélés (décalages différents) : déplacement en x, en y.
  float offsetX = noiseValue(permutations, params.permutationStart, warpNoisePos + WARP_OFFSET_X);
  float offsetY = noiseValue(permutations, params.permutationStart, warpNoisePos + WARP_OFFSET_Y);
  return columnPos + float2(offsetX, offsetY) * params.warpAmplitude;
}

// Carte de massifs ∈ [0, 1] : 0 = plaine, 1 = massif. Bruit très basse fréquence
// tranché par smoothstep ; module l'amplitude du relief. 1 si désactivée.
float heightFieldMassif(HeightParams params, StructuredBuffer<uint> permutations, float2 warpedPos) {
  if (params.massifMin >= 1.0) return 1.0;
  float2 noisePos = warpedPos * params.massifFrequency + MASSIF_OFFSET;
  float massifNoise = noiseValue(permutations, params.permutationStart, noisePos);
  return smoothstep(params.massifLow, params.massifHigh, massifNoise);
}

// fBm érodé, normalisé dans ~[-1, 1].
//
// Érosion (Inigo Quilez) : on accumule le gradient octave après octave, et chaque octave
// est atténuée par `1 / (1 + erosion·|gradient|)`. Là où la pente est déjà forte, le
// détail fin ne s'ajoute presque plus : vallées creusées, crêtes nettes.
//
// L'octave macro (i = 0) est évaluée en `warpedPos` (chaînes pliées) ; les suivantes en
// `columnPos` : warper les octaves fines les étirerait en stries parallèles.
float heightFieldFbm(HeightParams params, StructuredBuffer<uint> permutations, float2 columnPos,
                     float2 warpedPos, float massif) {
  float octaveFrequency = params.frequency;
  float octaveAmplitude = 1.0;
  float heightSum = 0.0;
  // Somme des amplitudes PLEINES (sans rugosité) pour renormaliser : atténuer une
  // octave réduit donc vraiment le relief, au lieu d'être compensé par la division.
  float amplitudeSum = 0.0;
  float2 accumulatedGradient = float2(0.0);
  // Rugosité des octaves après la première : pleine en altitude, réduite en vallée.
  float roughness = 1.0;
  // Altitude grossière ∈ [0, 1] tirée de l'octave macro : 0 en vallée, 1 en hauteur.
  // Pilote la rugosité et la part ridged des octaves suivantes.
  float altitudeFactor = 1.0;

  for (uint octave = 0; octave < params.octaves; octave++) {
    float offset = OCTAVE_OFFSETS[octave % 8u];
    float2 samplePos = octave == 0 ? warpedPos : columnPos;
    float2 noisePos = samplePos * octaveFrequency + float2(offset, offset * 1.7);
    float3 noiseAndGradient = superSimplex2(permutations, params.permutationStart, noisePos);
    float noise = noiseAndGradient.x;

    // Gradient dans l'espace du BRUIT (sans `× octaveFrequency`) : chaque octave pèse
    // O(1) quelle que soit l'échelle, donc `erosion` ne dépend pas de `frequency`.
    accumulatedGradient += noiseAndGradient.yz;
    float erosionFactor = 1.0 / (1.0 + params.erosion * length(accumulatedGradient));

    // Ridged : `1 − |n|` ∈ [0, 1], arête vive là où n s'annule → crêtes. Le `|n|` est
    // adouci (`√(n² + ε²) − ε`) pour arrondir l'arête sur ~ε en unités de bruit, donc
    // proportionnellement à la longueur d'onde de l'octave.
    float rounding = params.ridgeSmoothness;
    float ridged = 1.0 - (sqrt(noise * noise + rounding * rounding) - rounding);

    if (octave == 0) {
      // Altitude grossière, perturbée par un bruit décorrélé avant le seuil : sans lui,
      // la frontière lisse → rugueux suivrait une courbe de niveau de l'octave macro et
      // dessinerait une ligne nette dans le paysage. Calculée sur le mélange PLEIN : la
      // valeur modulée dépend d'`altitudeFactor`, on tournerait en rond.
      float2 controlPos = (columnPos + CONTROL_OFFSET) * octaveFrequency;
      float control = noiseValue(permutations, params.permutationStart, controlPos);
      float nominal = noise + (ridged - noise) * params.ridge;
      float macroAltitude = clamp(nominal * erosionFactor + control * CONTROL_JITTER, 0.0, 1.0);
      // × massif : en plaine, une colline ne doit pas se croire en haute montagne.
      altitudeFactor = smootherstep(0.25, 0.6, macroAltitude) * massif;
    }

    // Part ridged effective : pleine en altitude, réduite en vallée (vallées arrondies).
    float effectiveRidge =
        params.ridge * ((1.0 - params.ridgeAltitude) + params.ridgeAltitude * altitudeFactor);
    float mixed = noise + (ridged - noise) * effectiveRidge;
    // Renormalisation : `mixed` reprend la moyenne et l'écart-type qu'il aurait avec
    // `ridge` plein. La modulation change la FORME, pas l'amplitude (sinon arrondir les
    // vallées y augmenterait le relief : |n| varie deux fois moins que n).
    float octaveValue = (mixed - ridgedValueMean(effectiveRidge))
                            * (ridgedValueStd(params.ridge) / ridgedValueStd(effectiveRidge))
                      + ridgedValueMean(params.ridge);

    heightSum += octaveAmplitude * octaveValue * erosionFactor * roughness;
    amplitudeSum += octaveAmplitude;

    if (octave == 0) {
      roughness = (1.0 - params.lowlandFlatness) + params.lowlandFlatness * altitudeFactor;
    }
    octaveAmplitude *= params.gain;
    octaveFrequency *= params.lacunarity;
  }
  return amplitudeSum > 0.0 ? heightSum / amplitudeSum : 0.0;
}

// Altitude relative (voxels) à la colonne monde `columnPos` :
// `baseHeight + amplitude · fBm`, amplitude réduite en plaine par la carte de massifs.
float heightField(HeightParams params, StructuredBuffer<uint> permutations, float2 columnPos) {
  float2 warpedPos = heightFieldWarp(params, permutations, columnPos);
  float massif = heightFieldMassif(params, permutations, warpedPos);
  float amplitudeFactor = params.massifMin + (1.0 - params.massifMin) * massif;
  float fbm = heightFieldFbm(params, permutations, columnPos, warpedPos, massif);
  return params.baseHeight + fbm * params.amplitude * amplitudeFactor;
}
