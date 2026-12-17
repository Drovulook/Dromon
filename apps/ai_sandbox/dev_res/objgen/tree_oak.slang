// Feuillu (type chêne) : tronc évasé, charpentières arquées, houppier en touffes.
// Sol en z = −0.97. Le feuillage est une masse : les feuilles sont trop fines pour la grille.
// Matériaux : écorce (bois), feuilles (deux teintes, par touffe).
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

static const float GROUND = -0.97;
// Modèle conçu dans un repère réduit (houppier ±0.62, sommet ~0.3) puis agrandi de
// SCALE autour du pied : remplit le cube, donc plus de détail à résolution égale.
static const float SCALE = 1.5;

struct Oak {
  float wood;   // SDF du bois (tronc, branches, racines)
  float leaves; // SDF du feuillage
  float tone;   // teinte de la touffe la plus proche, [0, 1]
};

float3 trunkPoint(float t, uint seed) {
  float3 r = rnd3(seed, 0u);
  float3 lean = float3(r.xy - 0.5, 0.0) * 0.14;
  return float3(lean.xy * t * t, lerp(-1.02, -0.45, t));
}

Oak oak(float3 pIn, uint seed) {
  float3 p = float3(pIn.xy / SCALE, GROUND + (pIn.z - GROUND) / SCALE);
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
    // Sillons : là où le bruit étiré passe par 0 (largeur ≈ 0.3 / 16, ×SCALE en vrai).
    float3 u = float3(trunk.perp.xy * 16.0, q.z * 2.5);
    float n = gradientNoise3(u, seed + 2u);
    wood += 0.013 * (1.0 - smoothstep(0.0, 0.3, abs(n)));
    // Crevasses en travers : découpent les côtes en plaques.
    float3 v = float3(trunk.perp.xy * 10.0, q.z * 14.0);
    wood += 0.004 * (1.0 - smoothstep(0.0, 0.2, abs(gradientNoise3(v, seed + 3u))));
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

  // ── Charpentières, rameaux et touffes ──
  float leaves = 1e3;
  float tone = 0.5;
  float3 top = trunkPoint(1.0, seed);
  const int LIMBS = 7;
  float az0 = 6.2832 * rnd3(seed, 1u).x;
  for (int i = 0; i < LIMBS; i++) {
    float3 r = rnd3(seed, 10u + uint(i));
    bool leader = (i == 0);
    float az = az0 + 2.39996 * float(i) + 0.5 * (r.x - 0.5);
    float el = leader ? 1.2 : lerp(0.25, 0.65, r.y);
    float3 a = top - float3(0.0, 0.0, leader ? 0.0 : 0.04 + 0.04 * float(i));
    float3 dir = float3(cos(el) * cos(az), cos(el) * sin(az), sin(el));
    float L = (leader ? 0.42 : 0.52) * lerp(0.85, 1.05, r.z);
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

      // Deux rameaux latéraux opposés, une touffe au bout de chacun.
      float3 side0 = normalize(cross(dir, float3(0, 0, 1)) + 1e-4);
      for (int t = 0; t < 2; t++) {
        float3 rt = rnd3(seed, 300u + uint(i) * 16u + uint(k) * 2u + uint(t));
        float3 side = side0 * (t == 0 ? 1.0 : -1.0);
        float3 sd = normalize(dir + 0.9 * side + float3(0, 0, 0.35) + 0.6 * (rt - 0.5));
        float sl = lerp(0.14, 0.24, rt.x);
        float3 m = b + sd * sl * 0.5;
        float3 e = m + normalize(sd + float3(0, 0, 0.3)) * sl * 0.5;
        Chain twig = chainInit();
        chainAdd(twig, q, b, m, rb * 0.6, 0.010, 0.0);
        chainAdd(twig, q, m, e, 0.010, 0.006, sl * 0.5);
        wood = smin(wood, twig.d, 0.02);
        // Bouquets aplatis le long du rameau (dessous dégagé) : petits et distincts,
        // séparés par des vides, plutôt qu'une grosse touffe.
        for (int c = 0; c < 3; c++) {
          float3 rc = rnd3(seed, 700u + uint(i) * 64u + uint(k) * 8u + uint(t) * 3u + uint(c));
          float3 cpos = lerp(m, e, 0.5 * float(c)) + 0.10 * (rc - 0.5) + float3(0, 0, 0.04);
          float R = lerp(0.08, 0.115, rc.x) * (k == 0 ? 0.85 : 1.0);
          uint id = 700u + uint(i) * 64u + uint(k) * 8u + uint(t) * 3u + uint(c);
          float dl = leafDiscs(q, cpos, R, seed, id, 14);
          if (dl < leaves) tone = rt.z;
          leaves = smin(leaves, dl, 0.012);
        }
      }

      dir = normalize(dir + float3(0, 0, leader ? 0.2 : 0.1) + 0.45 * (rk.zxy - 0.5));
      a = b;
    }
    float lw = limb.d;
    if (abs(lw) < 0.04) lw += min(0.18 * limb.r, 0.008) * barkDisp(limb, limbDir, 20.0, seed + 3u);
    wood = smin(wood, lw, 0.04);
    float Rt = lerp(0.12, 0.15, r.x);
    float dt = leafDiscs(q, a + float3(0, 0, 0.04), Rt, seed, 600u + uint(i), 18);
    if (dt < leaves) tone = r.y;
    leaves = smin(leaves, dt, 0.015);
  }

  if (abs(leaves) < 0.15) {
    // Pas de bosses en dôme (effet chou-fleur) : la forme vient des plaques de
    // leafDiscs ; un léger bruit casse leur régularité. Pas de bruit de trouées : en
    // amincissant tout, il détachait des morceaux (feuillage flottant).
    leaves += 0.004 * gradientNoise3(p * 45.0, seed + 10u);
  }

  Oak o;
  o.wood = wood * SCALE;
  o.leaves = leaves * SCALE;
  o.tone = tone;
  return o;
}

float density(float3 p, uint seed) {
  Oak o = oak(p, seed);
  return -max(min(o.wood, o.leaves), GROUND - p.z);
}

MaterialMix materials(float3 p, uint seed) {
  Oak o = oak(p, seed);
  float leaf = smoothstep(-0.01, 0.01, o.wood - o.leaves);
  // Deux teintes de feuilles par touffe, mêlées par un bruit (pas de touffe uniforme).
  float light = saturate(o.tone + 0.6 * gradientNoise3(p * 6.0, seed + 20u));
  MaterialMix m = {};
  m.add(MAT_BARK, 1.0 - leaf);
  m.add(MAT_OAK_LEAVES, leaf * (1.0 - light));
  m.add(MAT_OAK_LEAVES_LIGHT, leaf * light);
  return m;
}
