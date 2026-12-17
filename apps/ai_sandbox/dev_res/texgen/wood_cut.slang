// Recette : bois de bout (face de coupe d'une souche). Les cernes et les grandes fentes
// sont dans le mesh (centrés sur la moelle, impossible en projection monde) ; ici : pores,
// traces de scie, micro-fentes, grisaillement. Isotrope. Tailles en cm : lib/scale.slang.
#include "procgen/texgen.slang"
#include "lib/detail.slang"
#include "lib/scale.slang"

Surface surface(float2 p, uint seed) {
  // Pores : points sombres serrés (grain du bois de bout).
  float pores = smoothstep(0.35, 0.6, gradientNoiseP(p, periodFor(0.5), seed + 1u));
  float fiber = fbmR(p, periodFor(2.5), 4, 0.6, seed + 2u);
  // Arrachements de la scie : bosses basses, irrégulières.
  float tear = billowR(p, periodFor(6.0), 3, 0.5, seed + 3u);
  // Micro-fentes : lignes de niveau courtes, rares.
  float2 w = cm(3.0) * float2(fbmR(p, periodFor(15.0), 2, 0.5, seed + 4u),
                              fbmR(p, periodFor(15.0), 2, 0.5, seed + 5u));
  float n = fbmR(p + w, periodFor(9.0), 3, 0.5, seed + 6u);
  float gate = smoothstep(0.15, 0.3, fbmR(p, periodFor(25.0), 2, 0.5, seed + 7u));
  float check = (1.0 - smoothstep(0.0, 0.04, abs(n))) * gate;

  float height = cm(0.12) * fiber + cm(0.10) * tear - cm(0.05) * pores - cm(0.5) * check;

  float3 albedo = float3(0.50, 0.36, 0.22) * (0.92 + 0.25 * fiber);
  albedo *= 1.0 - 0.08 * pores;
  albedo = lerp(albedo, float3(0.28, 0.18, 0.10), 0.8 * check);
  // Grisaillement et taches d'humidité, à bord flou.
  float grey = smoothstep(0.0, 0.3, fbmR(p, periodFor(18.0), 4, 0.55, seed + 8u));
  albedo = lerp(albedo, float3(0.36, 0.33, 0.30), 0.45 * grey);

  Surface s = { height, saturate(albedo) };
  return s;
}
