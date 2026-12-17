// Recette : écorce sombre (chêne, épicéa). Le mesh porte les grands sillons (> ~5 cm) ;
// la texture, les crevasses fines, les écailles, le grain et le lichen.
// Isotrope : la projection triplanaire ne suit pas l'axe des branches.
// Tailles en cm : lib/scale.slang (texture_size 10).
#include "procgen/texgen.slang"
#include "lib/detail.slang"
#include "lib/scale.slang"

// Crevasse le long des zéros d'un bruit : 1 au fond, 0 à `w` (fraction de l'amplitude).
float crease(float n, float w) {
  return 1.0 - smoothstep(0.0, w, abs(n));
}

Surface surface(float2 p, uint seed) {
  float2 w = cm(4.0) * float2(fbmR(p, periodFor(20.0), 3, 0.5, seed + 1u),
                              fbmR(p, periodFor(20.0), 3, 0.5, seed + 2u));
  float2 wp = p + w;

  // Réseau de crevasses : deux échelles, la fine moins profonde.
  float c1 = crease(fbmR(wp, periodFor(14.0), 3, 0.5, seed + 3u), 0.10);
  float c2 = crease(fbmR(wp, periodFor(5.0), 3, 0.55, seed + 4u), 0.12);
  // Écailles : gradins irréguliers entre les crevasses.
  float flakes = ledges(5.0 * fbmR(wp, periodFor(8.0), 4, 0.55, seed + 5u) + 9.0, 0.2);
  float rough = ridgedR(p, periodFor(3.0), 4, 0.55, seed + 6u);
  float grit = gradientNoiseP(p, periodFor(0.8), seed + 7u);

  float height = -cm(0.9) * c1 - cm(0.35) * c2 * (1.0 - c1) + cm(0.25) * flakes
                 + cm(0.25) * rough + cm(0.04) * grit;

  // --- Couleur ---
  // Surface grisée par les intempéries, fond des crevasses un peu plus brun.
  float3 outer = float3(0.30, 0.275, 0.24);
  // Proche de `outer` et mélange partiel : sinon marbrures sombres très visibles.
  float3 inner = float3(0.22, 0.175, 0.135);
  float3 albedo = outer * (0.85 + 0.3 * rough) * (1.0 + 0.10 * grit);
  albedo *= 0.9 + 0.2 * frac(flakes); // écailles de teintes un peu différentes
  albedo = lerp(albedo, inner, 0.6 * saturate(c1 + 0.5 * c2));

  // Lichen : taches gris-vert à bord net, sur les reliefs.
  float lichen = fbmR(wp, periodFor(12.0), 5, 0.6, seed + 8u) + 0.25 * (rough - 0.7);
  float lm = smoothstep(0.22, 0.27, lichen) * (1.0 - c1);
  albedo = lerp(albedo, float3(0.36, 0.38, 0.30) * (0.9 + 0.2 * grit), 0.8 * lm);
  height += cm(0.15) * lm;

  Surface s = { height, saturate(albedo) };
  return s;
}
