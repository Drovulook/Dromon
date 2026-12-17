// Matériaux par sommet (`MaterialVertex` côté Rust) : empaquetage dans le vertex shader,
// lecture aux 3 sommets dans le fragment. Partagé par le terrain et les objets générés.
#pragma once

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
