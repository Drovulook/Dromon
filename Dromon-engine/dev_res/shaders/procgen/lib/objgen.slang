// Bibliothèque des recettes d'objets (objgen) : contrat d'une recette, bruits 3D non
// périodiques, SDF de base. Harnais qui appelle la recette : procgen/objgen.slang.
#pragma once
#include "common/noise.slang"
// Constantes MAT_<NOM> (IDs de materials.ron), écrites par le moteur avant chaque
// compilation dans work/objgen/include/ (cf. objgen/materials.rs).
#include "objgen_materials.slang"

// Contrat d'une recette : inclure le harnais (`#include "procgen/objgen.slang"`, qui
// inclut cette bibliothèque), puis définir, pour p ∈ [-1, 1]³ (repère moteur, z en haut) :
//   float density(float3 p, uint seed)
// > 0 = matière, < 0 = vide. Raisonner en SDF (négative dedans) et rendre `-sdf`.
// Hors du cube [-1, 1]³, le harnais force le vide : le mesh est toujours fermé.
//
// Facultatif : matériaux aux sommets du mesh (≠ grille, appelée après le maillage) :
//   MaterialMix materials(float3 p, uint seed)
// IDs : constantes `MAT_<NOM>` de materials.ron. Écrire la forme dans une fonction commune
// appelée par density() et materials() : le recalcul aux sommets est négligeable.

// Matériaux d'un point : 4 entrées au plus, ID 0 = libre. Poids bruts (≥ 0), normalisés
// par le moteur, qui ne garde que les 3 plus forts. Initialiser par `MaterialMix m = {};`.
struct MaterialMix {
  uint4 ids;
  float4 weights;

  // Ajoute `w` à `id` (cumulé s'il est présent). Plein : remplace le plus faible si `w`
  // le dépasse. Une entrée libre (poids 0) est toujours la plus faible.
  [mutating]
  void add(uint id, float w) {
    if (id == 0 || !(w > 0.0)) return; // `!(w > 0)` écarte aussi NaN
    for (int i = 0; i < 4; i++) {
      if (ids[i] == id) {
        weights[i] += w;
        return;
      }
    }
    int weakest = 0;
    for (int i = 1; i < 4; i++) {
      if (weights[i] < weights[weakest]) weakest = i;
    }
    if (w > weights[weakest]) {
      ids[weakest] = id;
      weights[weakest] = w;
    }
  }
};

// Décalage du réseau propre à la graine : bruits indépendants d'une graine à l'autre.
uint3 seedOffset(uint seed) {
  return uint3(seed * 0x9E3779B9u, seed * 0x85EBCA6Bu, seed * 0xC2B2AE35u);
}

// Gradient unitaire aléatoire, uniforme sur la sphère, attaché au nœud `cell`.
float3 latticeGradient3(int3 cell, uint seed) {
  float3 h = hash33(uint3(cell) + seedOffset(seed));
  float z = 2.0 * h.x - 1.0;
  float a = 6.2831853 * h.y;
  float r = sqrt(max(0.0, 1.0 - z * z));
  return float3(r * cos(a), r * sin(a), z);
}

// Bruit de gradient (Perlin) 3D, ≈ [−1, 1], moyenne 0, motifs de taille ~1. Fondu
// quintique (C²) → normales sans arêtes.
float gradientNoise3(float3 p, uint seed) {
  int3 i = int3(floor(p));
  float3 f = p - floor(p);
  float3 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  float n[8];
  for (int c = 0; c < 8; c++) {
    int3 o = int3(c & 1, (c >> 1) & 1, (c >> 2) & 1);
    n[c] = dot(latticeGradient3(i + o, seed), f - float3(o));
  }
  float x00 = lerp(n[0], n[1], u.x);
  float x10 = lerp(n[2], n[3], u.x);
  float x01 = lerp(n[4], n[5], u.x);
  float x11 = lerp(n[6], n[7], u.x);
  return lerp(lerp(x00, x10, u.y), lerp(x01, x11, u.y), u.z);
}

// fBm : `octaves` couches, fréquence ×2 et amplitude ÷2 à chaque couche, graine
// différente par couche. Normalisé : ≈ [−1, 1], en pratique ±0,5.
float fbm3(float3 p, int octaves, uint seed) {
  float sum = 0.0;
  float amp = 1.0;
  float norm = 0.0;
  for (int o = 0; o < octaves; o++) {
    sum += amp * gradientNoise3(p, seed + uint(o) * 101u);
    norm += amp;
    p *= 2.0;
    amp *= 0.5;
  }
  return sum / norm;
}

// ─── SDF (négatives dedans), d'après Inigo Quilez ────────────────────────────

float sdSphere(float3 p, float r) {
  return length(p) - r;
}

// Boîte centrée de demi-côtés `b`.
float sdBox(float3 p, float3 b) {
  float3 q = abs(p) - b;
  return length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0);
}

// Ellipsoïde centré de rayons `r`. Approchée : f / |∇f| avec f = |p/r| − 1, juste au
// premier ordre près de la surface.
float sdEllipsoid(float3 p, float3 r) {
  float k0 = length(p / r);
  float k1 = length(p / (r * r));
  // Centre : 0/0 → NaN ; la limite vaut ~−rayon.
  if (k1 < 1e-6) return -min(r.x, min(r.y, r.z));
  return k0 * (k0 - 1.0) / k1;
}

// Demi-espace de normale unitaire `n` (vers le vide), plan à `h` de l'origine.
float sdPlane(float3 p, float3 n, float h) {
  return dot(p, n) - h;
}

// Union adoucie : jonction arrondie sur une largeur ~`k` au lieu d'une arête vive.
float smin(float a, float b, float k) {
  float h = max(k - abs(a - b), 0.0) / k;
  return min(a, b) - h * h * k * 0.25;
}

// Intersection adoucie.
float smax(float a, float b, float k) {
  return -smin(-a, -b, k);
}
