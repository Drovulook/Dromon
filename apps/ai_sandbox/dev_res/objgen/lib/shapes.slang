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
