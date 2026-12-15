// Matériaux par sommet et éclairage d'une `Surface`, partagés par le terrain et les
// objets générés (`MaterialVertex` côté Rust).
#pragma once
#include "bindings.slang"
#include "materials.slang"

// Trois octets → un `uint` (x dans l'octet de poids faible).
uint packBytes(uint3 b) {
  return b.x | (b.y << 8) | (b.z << 16);
}

uint3 unpackBytes(uint p) {
  return uint3(p & 0xFFu, (p >> 8) & 0xFFu, (p >> 16) & 0xFFu);
}

// Matériaux d'un sommet, empaquetés par le vertex shader (`packBytes`), au format de
// `blendedSurface`. Les valeurs viennent de `GetAttributeAtVertex`, appelé dans le
// point d'entrée (Slang ne l'accepte que sur ses entrées directes).
void unpackVertexMaterials(uint packedIds, uint packedWeights, out uint4 ids,
                           out float4 weights) {
  ids = uint4(unpackBytes(packedIds), 0);
  float3 w = float3(unpackBytes(packedWeights));
  weights = float4(w * (1.0 / 255.0), 0.0);
}

// Couleur éclairée de `surface` : ambiant du ciel + soleil atténué par `shadow`.
// `lightCol` = couleur × intensité du soleil.
float3 shadeSurface(Surface surface, float3 L, float3 lightCol, float shadow) {
  float3 skyAmbient = ubo.ambient.rgb; // varie avec l'heure (day_night.rs)
  float3 Nd = surface.normal;
  // Ambiant = lumière indirecte du ciel, légèrement bleutée. MULTIPLIÉ par la
  // couleur du matériau (et non ajouté) : les zones à l'ombre gardent leur teinte
  // (vert foncé naturel) au lieu d'être délavées vers un gris blanchâtre.
  // Ambiant hémisphérique : une face voit d'autant plus de ciel qu'elle est tournée
  // vers le haut ; le reste de son hémisphère voit le sol, plus sombre.
  float skyFactor = saturate(Nd.z); // 1 = face au ciel, 0 = face au sol
  float3 ambient = lerp(skyAmbient * ubo.ambient.w, skyAmbient, skyFactor);
  // AO des textures : sur l'ambiant seul (ciel caché au fond des creux) ; le direct
  // est déjà modulé par la normale de détail et l'ombre.
  ambient *= lerp(1.0, surface.ao, textureAoStrength());
  return surface.albedo * (ambient + lightCol * max(dot(Nd, L), 0.0) * shadow);
}
