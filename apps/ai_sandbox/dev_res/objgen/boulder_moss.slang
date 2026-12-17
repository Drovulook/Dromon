// Rocher moussu : forme de `rock` (lib/rock.slang), mousse sur les faces tournées vers
// le haut, en plaques au bord irrégulier ; roche nue sur les flancs raides.
// Matériaux : stone (roche des objets), mousse. Base en z ≈ −0.35.
#include "procgen/objgen.slang"
#include "lib/rock.slang"

float density(float3 p, uint seed) {
  return -rockSdf(p, seed);
}

// Normale par différences finies (tétraèdre : 4 évaluations). Aux sommets seulement.
float3 rockNormal(float3 p, uint seed) {
  const float e = 0.01;
  const float2 k = float2(1.0, -1.0);
  return normalize(k.xyy * rockSdf(p + k.xyy * e, seed) + k.yyx * rockSdf(p + k.yyx * e, seed)
                 + k.yxy * rockSdf(p + k.yxy * e, seed) + k.xxx * rockSdf(p + k.xxx * e, seed));
}

MaterialMix materials(float3 p, uint seed) {
  float3 n = rockNormal(p, seed);
  // Plaques : le seuil de pente varie (mousse qui déborde sur les flancs par endroits).
  float patchN = gradientNoise3(p * 3.0, seed + 200u) + 0.5 * gradientNoise3(p * 9.0, seed + 201u);
  float moss = smoothstep(0.45, 0.65, n.z + 0.35 * patchN);
  // Moins de mousse sur le haut des arêtes exposées, plus au pied (humidité).
  moss = max(moss, smoothstep(-0.2, -0.3, p.z) * smoothstep(-0.1, 0.3, n.z + 0.4 * patchN));
  MaterialMix m = {};
  m.add(MAT_STONE, 1.0 - moss);
  m.add(MAT_MOSS, moss);
  return m;
}
