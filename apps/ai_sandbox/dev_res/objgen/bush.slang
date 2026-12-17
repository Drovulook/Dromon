// Buisson à baies (type aubépine) : tiges arquées depuis le pied, bouquets de feuilles en
// dôme, grappes de baies rouges en surface. Sol en z = GROUND. ~2 m de large à l'échelle 1.
// Matériaux : écorce, feuilles (deux teintes), baies.
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

static const float GROUND = -0.95;

struct Bush {
  float wood;
  float leaves;
  float berries;
  float tone;
};

Bush bush(float3 p, uint seed) {
  float3 q = p + 0.02 * noiseVec(p * 3.0, seed + 1u);
  float wood = 1e3, leaves = 1e3, berries = 1e3;
  float tone = 0.5;

  const int STEMS = 7;
  for (int i = 0; i < STEMS; i++) {
    float3 r = rnd3(seed, 10u + uint(i));
    float az = 6.2832 * (float(i) + 0.6 * r.x) / float(STEMS);
    float2 d = float2(cos(az), sin(az));
    // Tige : part presque verticale, s'arque vers l'extérieur.
    float3 a = float3(d * 0.05 * r.y, GROUND - 0.02);
    float3 dir = normalize(float3(d * lerp(0.12, 0.3, r.z), 1.0));
    float L = lerp(1.0, 1.35, r.y);
    if (length(q - a - dir * L * 0.4) > L * 0.6 + 0.45) continue;
    Chain st = chainInit();
    for (int k = 0; k < 4; k++) {
      float3 rk = rnd3(seed, 100u + uint(i) * 8u + uint(k));
      float3 b = a + dir * (L / 4.0);
      float ra = lerp(0.028, 0.012, float(k) / 4.0);
      float rb = lerp(0.028, 0.012, float(k + 1) / 4.0);
      chainAdd(st, q, a, b, ra, rb, 0.0);
      // Bouquets le long de la tige, à partir du 2ᵉ segment (pied dégarni).
      if (k >= 1) {
        for (int c = 0; c < 3; c++) {
          float3 rc = rnd3(seed, 400u + uint(i) * 32u + uint(k) * 4u + uint(c));
          float3 off = normalize(rc - 0.5 + float3(d * 0.6, 0.3)) * lerp(0.08, 0.2, rc.x);
          float3 cpos = lerp(a, b, rc.z) + off;
          float R = lerp(0.12, 0.19, rc.y);
          uint id = 400u + uint(i) * 32u + uint(k) * 4u + uint(c);
          float dl = leafCluster(q, cpos, R, seed, id, 12);
          if (dl < leaves) tone = rc.x;
          leaves = smin(leaves, dl, 0.02);
          // Grappe de baies posée à la surface du bouquet, côté extérieur (1 fois sur 2).
          if (rc.y > 0.35) {
            float3 out = normalize(off);
            float3 bc = cpos + out * R * 1.0;
            for (int j = 0; j < 4; j++) {
              float3 rj = rnd3(seed, 900u + uint(i) * 64u + uint(k) * 16u + uint(c) * 4u + uint(j));
              berries = min(berries, length(q - bc - 0.05 * (rj - 0.5)) - 0.018);
            }
          }
        }
      }
      dir = normalize(dir + float3(d * 0.14, -0.04) + 0.3 * (rk - 0.5));
      a = b;
    }
    wood = smin(wood, st.d, 0.03);
  }
  // Cœur plein, caché sous les bouquets (pas de trou au centre du buisson).
  float3 rd = rnd3(seed, 3u);
  float dome = sdEllipsoid(q - float3(0.1 * (rd.xy - 0.5), -0.4),
                           float3(0.42, 0.42, 0.38) * lerp(0.85, 1.05, rd.z));
  leaves = smin(leaves, dome, 0.04);
  // Pas de bosses en dôme (chou-fleur) : la forme vient des rameaux de leafCluster.
  if (abs(leaves) < 0.05) leaves += 0.006 * gradientNoise3(p * 40.0, seed + 8u);

  Bush b;
  b.wood = wood;
  b.leaves = leaves;
  b.berries = berries;
  b.tone = tone;
  return b;
}

float density(float3 p, uint seed) {
  Bush b = bush(p, seed);
  return -max(min(b.wood, min(b.leaves, b.berries)), GROUND - p.z);
}

MaterialMix materials(float3 p, uint seed) {
  Bush b = bush(p, seed);
  float green = min(b.wood, b.berries);
  float leaf = smoothstep(-0.006, 0.006, green - b.leaves);
  float berry = (1.0 - leaf) * smoothstep(-0.006, 0.006, b.wood - b.berries);
  float light = saturate(b.tone + 0.5 * gradientNoise3(p * 6.0, seed + 20u));
  MaterialMix m = {};
  m.add(MAT_BARK, (1.0 - leaf) * (1.0 - berry));
  m.add(MAT_BERRIES, berry);
  m.add(MAT_OAK_LEAVES, leaf * (1.0 - light));
  m.add(MAT_OAK_LEAVES_LIGHT, leaf * light);
  return m;
}
