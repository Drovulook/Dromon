// Feuillu (type chêne) : tronc évasé, charpentières arquées, houppier en touffes.
// Sol en z = −0.97. Le feuillage est une masse : les feuilles sont trop fines pour la grille.
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

static const float GROUND = -0.97;

float3 trunkPoint(float t, uint seed) {
  float3 r = rnd3(seed, 0u);
  float3 lean = float3(r.xy - 0.5, 0.0) * 0.14;
  return float3(lean.xy * t * t, lerp(-1.02, -0.45, t));
}

float density(float3 p, uint seed) {
  float3 q = p + 0.025 * noiseVec(p * 3.0, seed + 1u);

  // ── Tronc ──
  Chain trunk = chainInit();
  for (int i = 0; i < 4; i++) {
    float t0 = float(i) / 4.0, t1 = float(i + 1) / 4.0;
    chainAdd(trunk, q, trunkPoint(t0, seed), trunkPoint(t1, seed),
             lerp(0.085, 0.058, t0), lerp(0.085, 0.058, t1), 0.64 * t0);
  }
  float wood = trunk.d;
  if (abs(wood) < 0.06) {
    // Sillons : là où le bruit étiré passe par 0. Largeur ≈ 0.3 / 16 ≈ 0.019 (3 cellules
    // à res 320) ; plus étroits, la grille ne les voit pas.
    float3 u = float3(trunk.perp.xy * 16.0, q.z * 2.5);
    float n = gradientNoise3(u, seed + 2u);
    wood += 0.013 * (1.0 - smoothstep(0.0, 0.3, abs(n)));
    // Crevasses en travers : découpent les côtes en plaques.
    float3 v = float3(trunk.perp.xy * 10.0, q.z * 14.0);
    wood += 0.004 * (1.0 - smoothstep(0.0, 0.2, abs(gradientNoise3(v, seed + 3u))));
    wood += 0.0025 * gradientNoise3(q * 90.0, seed + 4u);
  }
  // Empattement + racines affleurantes.
  wood -= 0.035 * exp(-(q.z - GROUND) / 0.06);
  for (int i = 0; i < 5; i++) {
    float a = 6.2832 * (float(i) + 0.7 * rnd3(seed, 5u + uint(i)).x) / 5.0;
    float2 d = float2(cos(a), sin(a));
    Chain root = chainInit();
    // Le bout plonge sous le sol : pas de pointe posée à plat.
    float3 m = float3(d * 0.16, GROUND + 0.015);
    chainAdd(root, q, float3(d * 0.04, GROUND + 0.09), m, 0.045, 0.026, 0.0);
    chainAdd(root, q, m, float3(d * 0.28, GROUND - 0.08), 0.026, 0.018, 0.0);
    wood = smin(wood, root.d, 0.04);
  }
  if (abs(wood) < 0.04) wood += 0.004 * gradientNoise3(q * float3(50.0, 50.0, 20.0), seed + 6u);

  // ── Charpentières, rameaux et touffes ──
  float leaves = 1e3;
  float3 top = trunkPoint(1.0, seed);
  const int LIMBS = 5;
  float az0 = 6.2832 * rnd3(seed, 1u).x;
  for (int i = 0; i < LIMBS; i++) {
    float3 r = rnd3(seed, 10u + uint(i));
    bool leader = (i == 0);
    float az = az0 + 2.39996 * float(i) + 0.5 * (r.x - 0.5);
    float el = leader ? 1.2 : lerp(0.3, 0.7, r.y);
    float3 a = top - float3(0.0, 0.0, leader ? 0.0 : 0.05 + 0.05 * float(i));
    float3 dir = float3(cos(el) * cos(az), cos(el) * sin(az), sin(el));
    float L = (leader ? 0.45 : 0.55) * lerp(0.85, 1.05, r.z);
    // Englobante grossière (rameau + touffes) : rien à faire au loin.
    if (length(q - a - dir * L * 0.5) > L * 0.5 + 0.6) continue;

    Chain limb = chainInit();
    float3 limbDir = dir;
    for (int k = 0; k < 3; k++) {
      float3 rk = rnd3(seed, 100u + uint(i) * 8u + uint(k));
      float3 b = a + dir * (L / 3.0);
      float ra = lerp(0.05, 0.018, float(k) / 3.0);
      float rb = lerp(0.05, 0.018, float(k + 1) / 3.0);
      chainAdd(limb, q, a, b, ra, rb, L * float(k) / 3.0);

      // Rameau latéral, puis touffe au bout.
      float3 side = normalize(cross(dir, float3(0, 0, 1)) + 1e-4) * (((i + k) & 1) == 0 ? 1.0 : -1.0);
      float3 sd = normalize(dir + 0.9 * side + float3(0, 0, 0.35) + 0.5 * (rk - 0.5));
      float sl = lerp(0.18, 0.28, rk.x);
      float3 m = b + sd * sl * 0.5;
      float3 e = m + normalize(sd + float3(0, 0, 0.3)) * sl * 0.5;
      Chain twig = chainInit();
      chainAdd(twig, q, b, m, rb * 0.6, 0.011, 0.0);
      chainAdd(twig, q, m, e, 0.011, 0.007, sl * 0.5);
      wood = smin(wood, twig.d, 0.02);
      // Touffes aplaties, posées sur le rameau (dessous dégagé).
      float R = lerp(0.13, 0.2, rk.y) * (k == 0 ? 0.75 : 1.0);
      leaves = smin(leaves, sdEllipsoid(q - e - float3(0, 0, 0.05), float3(R, R, R * 0.7)), 0.06);

      dir = normalize(dir + float3(0, 0, 0.22) + 0.45 * (rk.zxy - 0.5));
      a = b;
    }
    float lw = limb.d;
    if (abs(lw) < 0.04) lw += min(0.18 * limb.r, 0.008) * barkDisp(limb, limbDir, 20.0, seed + 3u);
    wood = smin(wood, lw, 0.04);
    float Rt = lerp(0.18, 0.24, r.x);
    leaves = smin(leaves, sdEllipsoid(q - a - float3(0, 0, 0.05), float3(Rt, Rt, Rt * 0.75)), 0.06);
  }

  if (abs(leaves) < 0.15) {
    leaves += foliageDisp(p, 0.11, seed + 7u);
    // 3e échelle de bosses (~2,5 cellules à res 320 : invisible en dessous).
    leaves += 0.008 * (cellF1Sq(p * 60.0, seed + 10u) - 0.25);
    // Trouées : un bruit grossier creuse des fenêtres entre les touffes.
    leaves += 0.09 * smoothstep(0.05, 0.35, gradientNoise3(p * 3.2, seed + 8u));
  }

  float sdf = min(wood, leaves);
  return -max(sdf, GROUND - p.z);
}
