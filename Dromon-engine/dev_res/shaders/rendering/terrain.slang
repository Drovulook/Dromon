// Shader du terrain volumétrique (géométrie issue de Surface Nets).

#include "lib/shadow.slang"
#include "lib/atmosphere.slang"
#include "lib/water.slang"
#include "lib/materials.slang"
#include "lib/vertex_materials.slang"
#include "lib/lighting.slang"
#include "lib/tonemap.slang"
#include "lib/chunk_seam.slang"
#include "common/octahedral.slang"

// Entrées vertex : `TerrainVertex` côté Rust (locations 0 à 3, par sommet), puis
// `ChunkSeam` (locations 4 à 6, par instance : celle que désigne `first_instance`).
struct VSInput {
  float3 inPosition;  // location 0 — coordonnées monde, avant couture
  uint inPackedNormal; // location 1 — normale lissée (gradient de densité), cf. `decodeOctahedral`
  uint inMaterialIdsAndSeamRole; // location 2 — 3 IDs de matériaux (format `packBytes`), puis rôle de couture (8 bits hauts)
  uint2 inWeights;    // location 3 — poids des 2 premiers matériaux, entiers 0–255
  int2 inSeamOrigin;  // location 4 — couture du chunk (cf. `ChunkSeam`)
  float inSeamLodStep; // location 5
  uint inSeamBits;    // location 6
}

// Humidité côtière ajoutée aux précipitations pour la **teinte** des matériaux (sable
// de plage beige, frange côtière plus verte) : pleine sur la côte, nulle à `range`
// voxels dans les terres (material_rules.ron → `coast_moisture`).
float coastMoisture(float2 xy) {
  float coast = 1.0 - smoothstep(0.0, ubo.materialTint.y, coastDistance(xy));
  return ubo.materialTint.x * coast;
}

struct VSOutput {
  float4 pos : SV_Position;
  float3 worldPos;
  // Normale monde compactée, **non interpolée** : décodée aux 3 sommets puis mélangée par
  // le fragment. 1 mot au lieu de 3 dans la TRAM (cf. `materialIds`).
  nointerpolation uint packedNormal;
  // Précipitations + humidité côtière, pour la teinte. Varient au km : une lecture
  // par sommet suffit (cf. vault, Generation-Monde).
  float rain;
  // Matériaux du sommet, **non interpolés** : le fragment lit ceux des 3 sommets de
  // son triangle (`GetAttributeAtVertex`) et les mélange lui-même. 3 × 8 bits chacun :
  // la mémoire des attributs (TRAM) limite le lancement des warps de pixels. Sans
  // perte : IDs < 256 (`MAX_MATERIALS`), poids déjà sur 8 bits dans le vertex buffer.
  nointerpolation uint materialIds;
  nointerpolation uint materialWeights;
}

[shader("vertex")]
VSOutput terrainVertMain(VSInput input) {
  VSOutput output;
  ChunkSeam seam;
  seam.origin = input.inSeamOrigin;
  seam.lodStep = input.inSeamLodStep;
  seam.bits = input.inSeamBits;
  uint seamRole = input.inMaterialIdsAndSeamRole >> 24;
  float3 worldPos = seamDisplace(seam, input.inPosition, seamRole);
  output.pos = mul(ubo.proj, mul(ubo.view, float4(worldPos, 1.0)));
  output.packedNormal = input.inPackedNormal;
  output.rain = precipitation(worldPos.xy) + coastMoisture(worldPos.xy);
  // Rôle de couture laissé dans l'octet haut : `unpackBytes` l'ignore.
  output.materialIds = input.inMaterialIdsAndSeamRole;
  // Troisième poids déduit : la somme vaut 255 (cf. `TerrainVertex::weights`).
  output.materialWeights =
      packBytes(uint3(input.inWeights, 255u - input.inWeights.x - input.inWeights.y));
  output.worldPos = worldPos;
  return output;
}

// Transmission de l'eau sous laquelle le fond marin n'est plus ombré : invisible en
// 8 bits (1/255 ≈ 4e-3), marge pour l'exposition du tone mapping.
static const float MIN_SEABED_VISIBILITY = 1e-3;
// Transmission sous laquelle le détail des textures du fond est indiscernable : couleur
// de table seule, sans lecture. Réglé à l'œil.
static const float MIN_SEABED_TEXTURE_VISIBILITY = 0.3;

// Vertex shader « depth-only » de la passe d'ombre. Position seule : elle ne dessine que
// le corps des chunks, sans couture (écart ≤ step/2, loin de la caméra).
struct ShadowVSInput {
  float3 inPosition; // location 0
}
[shader("vertex")]
float4 terrainShadowVertMain(ShadowVSInput input) : SV_Position {
  return mul(ubo.lightViewProj, float4(input.inPosition, 1.0));
}

[shader("fragment")]
float4 terrainFragMain(VSOutput vertIn, float3 bary : SV_Barycentrics) : SV_Target {
  // Normale lissée, mélangée depuis les 3 sommets (gradient de densité) : ombrage doux,
  // contrairement au flat shading. À renormaliser : le mélange raccourcit le vecteur.
  float3 blendedNormal = 0.0;
  for (int v = 0; v < 3; v++)
    blendedNormal += bary[v] * decodeOctahedral(GetAttributeAtVertex(vertIn.packedNormal, v));
  float3 N = normalize(blendedNormal);
  float3 L = normalize(-ubo.lightDirection.xyz);
  float NdotL = max(dot(N, L), 0.0);
  float3 lightCol = ubo.lightColor.rgb * ubo.lightColor.w;
  float3 skyAmbient = ubo.ambient.rgb; // varie avec l'heure (day_night.rs)

  // Hors branche : dérivées et attributs des sommets (cf. `SurfacePoint`).
  SurfacePoint s = surfacePoint(vertIn.worldPos, ddx(vertIn.worldPos), ddy(vertIn.worldPos));
  uint4 vIds[3];
  float4 vWeights[3];
  for (int v = 0; v < 3; v++)
    unpackVertexMaterials(GetAttributeAtVertex(vertIn.materialIds, v),
                          GetAttributeAtVertex(vertIn.materialWeights, v), vIds[v],
                          vWeights[v]);

  // Fond marin noyé (transmission sous MIN_SEABED_VISIBILITY) : sa couleur n'atteint
  // plus l'œil, ni matériaux ni éclairage ; `underwater` n'en garde que l'eau diffusée.
  float3 color = 0.0;
  float shadow = 1.0;
  bool shadowDone = false;
  // Une seule évaluation (2 lectures de texture), partagée par les fonctions de la mer.
  bool throughSea = seenThroughSea(vertIn.worldPos);
  float3 seabed = seabedTransmittance(vertIn.worldPos, throughSea);
  float seabedVisibility = max(seabed.r, max(seabed.g, seabed.b));
  if (seabedVisibility >= MIN_SEABED_VISIBILITY) {
    // Mélange de matériaux, texturé (triplanaire) ou couleur de table.
    bool allowTextures = seabedVisibility >= MIN_SEABED_TEXTURE_VISIBILITY;
    Surface surface = blendedSurface(vIds, vWeights, bary, vertIn.rain, s, N,
                                     triplanarWeights(N), allowTextures);
    // Ombre : normale géométrique (biais de pente) ; éclairage : normale de détail.
    shadow = computeShadow(vertIn.worldPos, N, NdotL);
    shadowDone = true;
    color = shadeSurface(surface, L, lightCol, shadow);
  }

  // Sous la mer : absorbé et noyé dans la couleur de l'eau.
  color = underwater(color, vertIn.worldPos, throughSea);

  // Écume du rivage : flotte à la surface, donc ni absorbée ni teintée par l'eau.
  // Éclairée comme une face horizontale (ombre du fond, proche en eau peu profonde).
  float foam = shoreFoam(vertIn.worldPos, throughSea);
  if (foam > 0.0) {
    if (!shadowDone)
      shadow = computeShadow(vertIn.worldPos, N, NdotL);
    float3 foamColor = foamAlbedo() * (skyAmbient + lightCol * max(L.z, 0.0) * shadow);
    color = lerp(color, foamColor, foam);
  }

  // Brouillard sur la partie aérienne du regard seulement. Caméra et fragment sous
  // l'eau : aucun air traversé.
  if (!(cameraUnderSea() && vertIn.worldPos.z < seaLevel()))
    color = applyFog(color, airPathEnd(vertIn.worldPos, throughSea), L, lightCol);

  return float4(tonemap(color), 1.0);
}
