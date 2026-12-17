// Conifère (type épicéa) : tronc droit effilé, verticilles de branches tombantes en
// silhouette conique. Chaque branche porte un plateau d'aiguilles aplati. Sol en z = −0.97.
// Matériaux : écorce d'épicéa (bois), aiguilles.
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

static const float GROUND = -0.97;
static const float TOP = 0.97;

float2 trunkXY(float z, uint seed) {
  float3 r = rnd3(seed, 0u);
  float t = (z - GROUND) / (TOP - GROUND);
  return 0.05 * (r.xy - 0.5) * t * t;
}

struct Spruce {
  float wood;    // SDF du tronc et des branches
  float needles; // SDF des plateaux d'aiguilles
};

Spruce spruce(float3 p, uint seed) {
  float3 q = p + 0.012 * noiseVec(p * 4.0, seed + 1u);

  // ── Tronc ──
  Chain trunk = chainInit();
  for (int i = 0; i < 6; i++) {
    float z0 = lerp(GROUND - 0.05, TOP, float(i) / 6.0);
    float z1 = lerp(GROUND - 0.05, TOP, float(i + 1) / 6.0);
    chainAdd(trunk, q, float3(trunkXY(z0, seed), z0), float3(trunkXY(z1, seed), z1),
             lerp(0.06, 0.006, float(i) / 6.0), lerp(0.06, 0.006, float(i + 1) / 6.0), z0);
  }
  float wood = trunk.d;
  if (abs(wood) < 0.05) {
    wood += 0.006 * barkDisp(trunk, float3(0, 0, 1), 24.0, seed + 3u);
    // Écailles : plaques bombées, plus hautes que larges (F1² ∈ [0, ~0.8]).
    wood += 0.016 * (cellF1Sq(float3(trunk.perp.xy * 24.0, q.z * 16.0), seed + 4u) - 0.25);
  }
  wood -= 0.04 * exp(-(q.z - GROUND) / 0.06);

  // ── Verticilles ──
  float needles = 1e3;
  const int TIERS = 15;
  for (int k = 0; k < TIERS; k++) {
    float h = float(k) / float(TIERS - 1);
    float3 rk = rnd3(seed, 20u + uint(k));
    float z = lerp(-0.66, 0.88, pow(h, 0.9)) + 0.03 * (rk.x - 0.5);
    // Rayon du cône, un peu irrégulier d'un étage à l'autre.
    float L = lerp(0.68, 0.07, pow(h, 0.8)) * lerp(0.88, 1.08, rk.y);
    // Une branche monte d'au plus ~0.1 et tombe d'au plus ~0.4 : hors de là, rien.
    if (q.z > z + 0.15 || q.z < z - 0.45) continue;
    float2 c = trunkXY(z, seed);
    float2 v = q.xy - c;
    if (length(v) > L + 0.15) continue;

    const int M = 7; // ≤ 8 : indices d'aléa 100 + 8k + j
    for (int j = 0; j < M; j++) {
      float3 r = rnd3(seed, 100u + uint(k) * 8u + uint(j));
      float az = 6.2832 * (float(j) + 0.5 * r.x) / float(M) + 2.39996 * float(k);
      float2 d = float2(cos(az), sin(az));
      // Branche de l'autre côté du tronc : trop loin pour compter.
      if (dot(v, d) < -0.12) continue;
      float bl = L * lerp(0.8, 1.05, r.y);
      // Profil : départ un peu montant, puis tombant, bout relevé.
      float3 a = float3(c, z);
      float3 b1 = a + float3(d * bl * 0.35, 0.03);
      float3 b2 = b1 + float3(d * bl * 0.35, -0.10 - 0.08 * r.z);
      float3 b3 = b2 + float3(d * bl * 0.30, -0.06 + 0.04 * r.x);

      Chain br = chainInit();
      float rw = lerp(0.016, 0.008, h);
      chainAdd(br, q, a, b1, rw, rw * 0.7, 0.0);
      chainAdd(br, q, b1, b2, rw * 0.7, rw * 0.45, 0.0);
      chainAdd(br, q, b2, b3, rw * 0.45, 0.004, 0.0);
      wood = smin(wood, br.d, 0.02);

      // Plateau d'aiguilles : même axe, plus épais vers le milieu, aplati en z.
      Chain pad = chainInit();
      // Plateaux minces vers la cime : sinon le haut fait une colonne.
      float th = min(lerp(0.10, 0.05, h), 0.25 * bl + 0.012);
      chainAdd(pad, q, a, b1, th * 0.4, th, 0.0);
      chainAdd(pad, q, b1, b2, th, th * 0.9, 0.0);
      chainAdd(pad, q, b2, b3, th * 0.9, th * 0.4, 0.0);
      // Facteur ≥ 1 en z : la distance reste un minorant (pas de faux trous).
      float3 f = pad.perp * float3(1.0, 1.0, 2.6);
      needles = smin(needles, length(f) - pad.r, 0.05);
    }
  }
  // Flèche : pousse terminale garnie.
  {
    float3 a = float3(trunkXY(0.78, seed), 0.78);
    float3 b = float3(trunkXY(TOP, seed), TOP - 0.01);
    float3 ab = b - a;
    float t = saturate(dot(q - a, ab) / dot(ab, ab));
    needles = smin(needles, length(q - a - ab * t) - lerp(0.032, 0.006, t), 0.04);
  }

  if (abs(needles) < 0.1) {
    needles += foliageDisp(p, 0.06, seed + 7u);
    // Rameaux secondaires (~15 cm à l'échelle 8) : bosses nettes sur les plateaux.
    needles += 0.008 * (cellF1Sq(p * 50.0, seed + 10u) - 0.25);
    // Aiguilles pendantes : stries verticales fines sous les plateaux.
    needles += 0.012 * abs(gradientNoise3(p * float3(48.0, 48.0, 6.0), seed + 9u));
  }

  Spruce s;
  s.wood = wood;
  s.needles = needles;
  return s;
}

float density(float3 p, uint seed) {
  Spruce s = spruce(p, seed);
  return -max(min(s.wood, s.needles), GROUND - p.z);
}

MaterialMix materials(float3 p, uint seed) {
  Spruce s = spruce(p, seed);
  float green = smoothstep(-0.008, 0.008, s.wood - s.needles);
  MaterialMix m = {};
  m.add(MAT_SPRUCE_BARK, 1.0 - green);
  m.add(MAT_NEEDLES, green);
  return m;
}
