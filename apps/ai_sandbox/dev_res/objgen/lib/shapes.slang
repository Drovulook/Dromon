// Fonctions communes aux recettes. À inclure APRÈS le harnais (`procgen/objgen.slang`).
#pragma once

// Aléa d'indice `i` propre à la graine, dans [0, 1]³.
float3 rnd3(uint seed, uint i) {
  return hash33(uint3(seed, i, 77u));
}

float3 noiseVec(float3 p, uint seed) {
  return float3(gradientNoise3(p, seed), gradientNoise3(p, seed + 17u),
                gradientNoise3(p, seed + 31u));
}

// Carré de la distance au point le plus proche (un point par cellule unité). `c − F1²`
// donne des écailles concaves séparées par des arêtes vives.
float cellF1Sq(float3 p, uint seed) {
  int3 i = int3(floor(p));
  float3 f = p - floor(p);
  float best = 8.0;
  for (int z = -1; z <= 1; z++)
    for (int y = -1; y <= 1; y++)
      for (int x = -1; x <= 1; x++) {
        int3 o = int3(x, y, z);
        float3 v = float3(o) + hash33(uint3(i + o) + seedOffset(seed)) - f;
        best = min(best, dot(v, v));
      }
  return best;
}

// Suite de capsules à rayon variable. Garde, pour le segment le plus proche, de quoi
// texturer le long de l'axe.
struct Chain {
  float d;     // distance signée
  float3 perp; // du point de l'axe le plus proche vers p
  float s;     // abscisse curviligne
  float r;     // rayon local
};

Chain chainInit() {
  Chain c;
  c.d = 1e3; c.perp = float3(0.0); c.s = 0.0; c.r = 0.0;
  return c;
}

// Écorce, dans [−0.6, 1.6] env. : sillons alignés sur `axis` (direction du rameau).
// Un sillon suit les zéros du bruit ; sa largeur ≈ 0.45 / `freq`, qui doit rester
// au-dessus de ~2 cellules (4 / res) pour que la grille le voie.
float barkDisp(Chain c, float3 axis, float freq, uint seed) {
  float3 u = c.perp * freq + axis * c.s * 2.5;
  float groove = 1.0 - smoothstep(0.0, 0.3, abs(gradientNoise3(u, seed)));
  return groove + 0.6 * gradientNoise3(u * 1.7, seed + 2u);
}

// Masse de feuillage : bosses (F1² − moyenne = dômes convexes) à deux échelles, plus un
// grain fin étiré vers le bas (feuilles et aiguilles pendent). `s` : taille des grosses
// touffes.
float foliageDisp(float3 p, float s, uint seed) {
  float d = 0.45 * s * (cellF1Sq(p / s, seed) - 0.25);
  d += 0.18 * s * (cellF1Sq(p * (2.6 / s), seed + 3u) - 0.25);
  d += 0.012 * gradientNoise3(p * float3(32.0, 32.0, 10.0), seed + 5u);
  return d;
}

void chainAdd(inout Chain c, float3 p, float3 a, float3 b, float ra, float rb, float s0) {
  float3 ab = b - a;
  float t = saturate(dot(p - a, ab) / dot(ab, ab));
  float3 v = p - (a + ab * t);
  float r = lerp(ra, rb, t);
  float d = length(v) - r;
  if (d < c.d) {
    c.d = d; c.perp = v; c.s = s0 + t * length(ab); c.r = r;
  }
}
