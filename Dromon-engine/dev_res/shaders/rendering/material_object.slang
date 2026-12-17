// Shader des objets à matériaux par sommet (modèles d'objgen) : mélange et éclairage
// du terrain (lib/vertex_materials.slang, lib/lighting.slang), transform par objet. Pas d'eau, pas de
// couture, pas de brouillard (à ajouter avec le placement dans le monde).
#include "lib/shadow.slang"
#include "lib/materials.slang"
#include "lib/vertex_materials.slang"
#include "lib/lighting.slang"
#include "lib/tonemap.slang"

// ⚠ Disposition synchronisée avec le Rust (material_object_render_system.rs).
// Matrice normale en 3 lignes `float4` (disposition sans ambiguïté) plutôt qu'en
// float4x4 : 116 octets au total, sous les 128 que Vulkan garantit.
struct PushConstants {
  float4x4 model;
  float4 normalRows[3]; // inverse-transposée de la 3×3 de `model`, xyz par ligne
  float rain;           // précipitations au point de pose (teinte d'humidité)
};
[[vk::push_constant]]
ConstantBuffer<PushConstants> pc;

// `MaterialVertex` côté Rust (locations 0 à 3).
struct VSInput {
  float3 inPosition; // location 0 — repère objet
  float3 inNormal;   // location 1
  uint4 inMaterialIds; // location 2 — xyz : IDs dans la table ; w : ignoré (couture du terrain)
  uint4 inWeights;     // location 3 — entiers 0–255, somme 255 (w inutilisé)
}

struct VSOutput {
  float4 pos : SV_Position;
  float3 worldPos;
  float3 worldNormal;
  // Non interpolés, lus aux 3 sommets par le fragment (cf. terrain.slang).
  nointerpolation uint materialIds;
  nointerpolation uint materialWeights;
}

float3 toWorldNormal(float3 n) {
  return float3(dot(pc.normalRows[0].xyz, n), dot(pc.normalRows[1].xyz, n),
                dot(pc.normalRows[2].xyz, n));
}

[shader("vertex")]
VSOutput materialObjectVertMain(VSInput input) {
  VSOutput output;
  float4 worldPos = mul(pc.model, float4(input.inPosition, 1.0));
  output.pos = mul(ubo.proj, mul(ubo.view, worldPos));
  output.worldPos = worldPos.xyz;
  output.worldNormal = toWorldNormal(input.inNormal);
  output.materialIds = packBytes(input.inMaterialIds.xyz);
  output.materialWeights = packBytes(input.inWeights.xyz);
  return output;
}

// Passe d'ombre : position seule.
struct ShadowVSInput {
  float3 inPosition; // location 0
}
[shader("vertex")]
float4 materialObjectShadowVertMain(ShadowVSInput input) : SV_Position {
  return mul(ubo.lightViewProj, mul(pc.model, float4(input.inPosition, 1.0)));
}

[shader("fragment")]
float4 materialObjectFragMain(VSOutput vertIn, float3 bary : SV_Barycentrics) : SV_Target {
  float3 N = normalize(vertIn.worldNormal);
  float3 L = normalize(-ubo.lightDirection.xyz);
  float NdotL = max(dot(N, L), 0.0);
  float3 lightCol = ubo.lightColor.rgb * ubo.lightColor.w;

  // Triplanaire en espace monde : dérivées hors branche (cf. `SurfacePoint`).
  SurfacePoint s = surfacePoint(vertIn.worldPos, ddx(vertIn.worldPos), ddy(vertIn.worldPos));
  uint4 vIds[3];
  float4 vWeights[3];
  for (int v = 0; v < 3; v++)
    unpackVertexMaterials(GetAttributeAtVertex(vertIn.materialIds, v),
                          GetAttributeAtVertex(vertIn.materialWeights, v), vIds[v],
                          vWeights[v]);

  Surface surface = blendedSurface(vIds, vWeights, bary, pc.rain, s, N,
                                   triplanarWeights(N), true);
  float shadow = computeShadow(vertIn.worldPos, N, NdotL);
  float3 color = shadeSurface(surface, L, lightCol, shadow);
  return float4(tonemap(color), 1.0);
}
