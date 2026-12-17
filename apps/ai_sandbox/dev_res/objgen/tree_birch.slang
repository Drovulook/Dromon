// Bouleau : tronc blanc élancé, un peu sinueux, pied noir crevassé ; houppier ovale et
// léger, branches montantes puis retombantes, petits bouquets pendants. Sol en z = −0.97.
// Matériaux : écorce blanche, écorce sombre au pied, feuilles (deux teintes).
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

static const float GROUND = -0.97;
static const float TOP = 0.95;

struct Birch {
  float wood;   // SDF du tronc et des branches
  float leaves; // SDF du feuillage
  float tone;   // teinte du bouquet le plus proche, [0, 1]
};

// Axe du tronc, t ∈ [0, 1] du pied au sommet : penché et légèrement en S.
float3 trunkAt(float t, uint seed) {
  float3 r = rnd3(seed, 0u);
  float2 lean = 0.10 * (r.xy - 0.5) * t;
  float2 wave = 0.035 * float2(sin(5.0 * t + 6.28 * r.z), cos(4.0 * t + 6.28 * r.x)) * t;
  return float3(lean + wave, lerp(GROUND - 0.03, TOP - 0.04, t));
}

Birch birch(float3 p, uint seed) {
  float3 q = p + 0.008 * noiseVec(p * 5.0, seed + 1u);

  // ── Tronc ──
  Chain trunk = chainInit();
  const int SEG = 6;
  for (int i = 0; i < SEG; i++) {
    float t0 = float(i) / SEG, t1 = float(i + 1) / SEG;
    chainAdd(trunk, q, trunkAt(t0, seed), trunkAt(t1, seed),
             lerp(0.030, 0.007, t0), lerp(0.030, 0.007, t1), t0);
  }
  float wood = trunk.d;
  // Pied : évasé et crevassé (crevasses verticales, effacées vers le haut).
  float foot = exp(-(q.z - GROUND) / 0.12);
  wood -= 0.016 * exp(-(q.z - GROUND) / 0.05);
  if (abs(wood) < 0.03) {
    float3 u = float3(trunk.perp.xy * 60.0, q.z * 6.0);
    wood += 0.006 * foot * (1.0 - smoothstep(0.0, 0.35, abs(gradientNoise3(u, seed + 2u))));
  }

  // ── Branches et bouquets ──
  float leaves = 1e3;
  float tone = 0.5;
  const int BR = 26;
  for (int i = 0; i < BR; i++) {
    float3 r = rnd3(seed, 10u + uint(i));
    // Hauteurs tirées au hasard dans leur créneau : pas d'étages réguliers.
    float tn = saturate((float(i) + 1.6 * (r.x - 0.5)) / float(BR - 1));
    float t = lerp(0.36, 0.94, tn);
    float3 a = trunkAt(t, seed);
    // Longueur : houppier ovale, plus large au tiers inférieur.
    float L = lerp(0.18, 0.55, sin(3.1416 * lerp(0.2, 1.0, 1.0 - tn))) * lerp(0.75, 1.1, r.y);
    if (length(q - a) > L + 0.2) continue;

    float az = 2.39996 * float(i) + 0.6 * (r.z - 0.5);
    float el = lerp(0.55, 0.9, r.x); // départ montant
    float3 dir = float3(cos(el) * cos(az), cos(el) * sin(az), sin(el));
    Chain br = chainInit();
    const int K = 4;
    for (int k = 0; k < K; k++) {
      float3 rk = rnd3(seed, 100u + uint(i) * 8u + uint(k));
      float3 b = a + dir * (L / K);
      float ra = lerp(0.010, 0.006, float(k) / K);
      float rb = lerp(0.010, 0.006, float(k + 1) / K);
      chainAdd(br, q, a, b, ra, rb, 0.0);
      // Bouquets pendants le long de la branche, davantage vers le bout.
      // Centrés sous la branche (pas de bout nu qui dépasse), de plus en plus pendants.
      for (int c = 0; c < 3; c++) {
        float3 rc = rnd3(seed, 500u + uint(i) * 16u + uint(k) * 3u + uint(c));
        float3 cpos = lerp(a, b, (float(c) + 0.5) / 3.0) + 0.06 * (rc - 0.5)
                      - float3(0, 0, 0.02 + 0.025 * float(k));
        float R = lerp(0.04, 0.06, rc.x) * lerp(0.7, 1.0, float(k) / (K - 1));
        // Rideaux pendants : bouquets étirés vers le bas.
        float dl = sdEllipsoid(q - cpos, float3(R, R, R * 1.8));
        if (dl < leaves) tone = rc.y;
        leaves = smin(leaves, dl, 0.025);
      }
      // Arc : la branche monte puis retombe (port pleureur du bouleau).
      dir = normalize(dir + float3(0, 0, -0.32) + 0.35 * (rk - 0.5));
      a = b;
    }
    wood = smin(wood, br.d, 0.015);
  }
  // Cime : bouquet terminal.
  {
    float3 c = trunkAt(0.97, seed) - float3(0, 0, 0.03);
    float dl = sdEllipsoid(q - c, float3(0.06, 0.06, 0.09));
    leaves = smin(leaves, dl, 0.03);
  }

  if (abs(leaves) < 0.1) {
    leaves += foliageDisp(p, 0.05, seed + 7u);
    leaves += 0.008 * (cellF1Sq(p * 50.0, seed + 10u) - 0.25);
    leaves += 0.05 * smoothstep(0.1, 0.35, gradientNoise3(p * 4.0, seed + 8u));
  }

  Birch b;
  b.wood = wood;
  b.leaves = leaves;
  b.tone = tone;
  return b;
}

float density(float3 p, uint seed) {
  Birch b = birch(p, seed);
  return -max(min(b.wood, b.leaves), GROUND - p.z);
}

MaterialMix materials(float3 p, uint seed) {
  Birch b = birch(p, seed);
  float leaf = smoothstep(-0.008, 0.008, b.wood - b.leaves);
  // Pied noir : jusqu'à ~1 m (échelle 8), limite irrégulière qui remonte par langues.
  float dark = smoothstep(-0.82, -0.86, p.z + 0.06 * gradientNoise3(p * 12.0, seed + 21u));
  float light = saturate(b.tone + 0.6 * gradientNoise3(p * 7.0, seed + 20u));
  MaterialMix m = {};
  m.add(MAT_BIRCH_BARK, (1.0 - leaf) * (1.0 - dark));
  m.add(MAT_BARK, (1.0 - leaf) * dark);
  m.add(MAT_BIRCH_LEAVES, leaf * (1.0 - light));
  m.add(MAT_BIRCH_LEAVES_LIGHT, leaf * light);
  return m;
}
