// Souche d'arbre abattu : racines, écorce crevassée, coupe à deux niveaux (entaille
// d'abattage et charnière arrachée), cernes et fentes. Sol en z = −0.5.
// Matériaux : écorce sur le corps, bois sur la face de coupe.
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

// Grandeurs partagées par density() et materials() : la forme n'est écrite qu'une fois.
struct Stump {
  float body; // SDF du tronc et des racines, écorce comprise
  float cut;  // champ de la coupe : > 0 au-dessus de la face de coupe
  float depth; // ≈ body, bruitée : < 0 dedans (écorce, puis aubier, cœur au fond)
};

Stump stump(float3 p, uint seed) {
  float3 q = p + 0.05 * noiseVec(p * 2.2, seed + 1u);
  // Léger gauchissement en hauteur : le fil du bois n'est pas vertical.
  q.xy += 0.03 * noiseVec(float3(0.0, 0.0, p.z * 2.0), seed + 13u).xy;
  float rho = max(length(q.xy), 1e-4);
  float2 dir = q.xy / rho;

  // Tronc : contour lobé, évasé au pied.
  float lobes = 0.06 * gradientNoise3(float3(dir * 1.8, q.z * 0.8), seed + 2u);
  float flare = 0.16 * exp(-(q.z + 0.5) / 0.16);
  float R = 0.40 + lobes + min(flare, 0.2);
  float sdf = 0.85 * (rho - R);

  // Racines : plongent sous le sol en s'éloignant.
  const int ROOTS = 7;
  for (int i = 0; i < ROOTS; i++) {
    float3 r = rnd3(seed, 20u + uint(i));
    float3 r2 = rnd3(seed, 40u + uint(i));
    float a = 6.2832 * (float(i) + 0.6 * (r.x - 0.5)) / float(ROOTS);
    float reach = lerp(0.72, 0.95, r.y);
    float size = lerp(0.75, 1.1, r.z);
    Chain c = chainInit();
    float3 prev = float3(cos(a) * 0.22, sin(a) * 0.22, -0.16);
    float rPrev = 0.15 * size;
    for (int k = 1; k <= 4; k++) {
      float t = float(k) / 4.0;
      float ang = a + 0.5 * (r2.x - 0.5) * t + 0.35 * (r2.y - 0.5) * sin(5.0 * t);
      float l = lerp(0.22, reach, t);
      float3 cur = float3(cos(ang) * l, sin(ang) * l, -0.16 - 0.37 * pow(t, 0.6));
      float rCur = size * lerp(0.15, 0.045, t);
      chainAdd(c, q, prev, cur, rPrev, rCur, 0.0);
      prev = cur; rPrev = rCur;
    }
    sdf = smin(sdf, c.d, 0.10);
  }

  // Loin de la surface du bois : inutile de calculer l'écorce.
  float bark = 0.0;
  if (abs(sdf) < 0.15) {
    // Sillons constants le long du rayon (racines) et lents en z (tronc).
    float3 u = float3(dir * 7.0, q.z * 2.4);
    float g1 = 1.0 - min(1.0, 4.0 * abs(gradientNoise3(u, seed + 5u)));
    float g2 = 1.0 - min(1.0, 4.0 * abs(gradientNoise3(u * 1.9 + 3.7, seed + 6u)));
    // Plaques : coupures horizontales irrégulières.
    float g3 = 1.0 - min(1.0, 6.0 * abs(gradientNoise3(float3(dir * 4.0, q.z * 9.0), seed + 7u)));
    // Écorce plus fine sur les racines (lissée au loin, où elles s'amincissent).
    float thin = lerp(1.0, 0.4, smoothstep(0.5, 0.8, rho));
    bark = thin * (0.030 * g1 + 0.014 * g2 + 0.005 * g3 + 0.010 * fbm3(p * 14.0, 2, seed + 8u));
  }
  float body = sdf + bark;

  // ── Coupe ──
  float3 rc = rnd3(seed, 90u);
  float2 pith = 0.08 * (rc.xy - 0.5);
  float2 v = p.xy - pith;
  float rr = length(v) + 0.05 * gradientNoise3(float3(v * 3.0, 0.5), seed + 9u);
  float cutA = 6.2832 * rc.z;
  float side = dot(p.xy, float2(cos(cutA), sin(cutA))) - 0.13
             + 0.03 * gradientNoise3(float3(p.xy * 7.0, 0.0), seed + 10u);
  float top = 0.30 - 0.09 * smoothstep(-0.015, 0.015, side);
  // Charnière : échardes verticales entre les deux niveaux.
  // Hauteurs variées : quelques grandes échardes, beaucoup de petites, des trous.
  float sn = gradientNoise3(float3(p.xy * 17.0, 1.5), seed + 11u)
           + 0.5 * gradientNoise3(float3(p.xy * 6.0, 4.5), seed + 15u);
  float splinter = max(0.0, 0.2 + 1.3 * sn);
  top += 0.10 * splinter * splinter * exp(-side * side / (0.03 * 0.03));
  // Cernes : largeurs inégales (phase bruitée), bois d'été en sillon étroit. Effacés
  // au centre (trop serrés pour la grille).
  float ph = rr * 110.0 + 2.5 * gradientNoise3(float3(rr * 9.0, 0.0, 7.5), seed + 16u);
  float late = pow(0.5 + 0.5 * cos(ph), 6.0);
  top -= 0.004 * late * smoothstep(0.03, 0.08, rr);
  // Fentes de séchage : partent de l'écorce vers le cœur, nombre et longueurs variables.
  int nChecks = 3 + int(4.0 * rc.x);
  for (int i = 0; i < 6; i++) {
    if (i >= nChecks) break;
    float3 r = rnd3(seed, 100u + uint(i));
    float a = 6.2832 * (float(i) + 0.8 * r.x) / float(nChecks);
    float2 d = float2(cos(a), sin(a));
    float along = dot(v, d);
    float across = v.x * d.y - v.y * d.x + 0.025 * gradientNoise3(float3(v * 7.0, 2.5 + float(i)), seed + 12u);
    float w = 0.004 + 0.025 * max(along - 0.1, 0.0);
    // Début de la fente : du cœur (rare) à mi-rayon.
    float start = lerp(0.0, 0.25, r.y * r.y);
    float on = smoothstep(start, start + 0.06, along);
    top -= lerp(0.03, 0.08, r.z) * on * exp(-across * across / (w * w));
  }
  // Liseré : sillon entre le bois et l'écorce.
  float rim = sdf + 0.06;
  top -= 0.02 * exp(-rim * rim / (0.012 * 0.012));

  Stump s;
  s.body = body;
  s.cut = 0.8 * (p.z - top);
  // Limite cœur/aubier irrégulière (le cœur n'est jamais tout à fait rond).
  s.depth = body + 0.02 * gradientNoise3(float3(v * 5.0, 3.5), seed + 14u);
  return s;
}

float density(float3 p, uint seed) {
  Stump s = stump(p, seed);
  float res = smax(s.body, s.cut, 0.012);
  return -max(res, -p.z - 0.5);
}

MaterialMix materials(float3 p, uint seed) {
  Stump s = stump(p, seed);
  // Terme du smax qui l'emporte : la coupe → bois, le corps → écorce. ±0.01 ≈ arrondi
  // du smax et écart entre sommets : arête nette.
  float wood = smoothstep(-0.01, 0.01, s.cut - s.body);
  // Aubier : couronne de ~0,08 sous l'écorce (≈ 20 % du rayon).
  float heart = smoothstep(-0.12, -0.14, s.depth);
  // Épaisseur de l'écorce (~3 cm à l'échelle 1), liseré sombre sur la coupe.
  wood *= smoothstep(-0.025, -0.04, s.depth);
  MaterialMix m = {};
  m.add(MAT_BARK, 1.0 - wood);
  m.add(MAT_HEARTWOOD, wood * heart);
  m.add(MAT_SAPWOOD, wood * (1.0 - heart));
  return m;
}
