// Shader des render objects (modèles 3D texturés).
// UBO caméra : lib/bindings.slang ; shadow map et computeShadow : lib/shadow.slang.
#include "lib/shadow.slang"
#include "lib/lighting.slang"
#include "lib/tonemap.slang"

// Push constant : matrice « model » + matrice normale (inverse-transposée de la 3x3 du
// model, calculée côté CPU), poussées par objet.
struct PushConstants {
  float4x4 model;
  float4x4 normalMatrix;
};
[[vk::push_constant]]
ConstantBuffer<PushConstants> pc;

struct VSInput {
  float3 inPosition;
  float3 inColor;
  float2 inTexCoord;
  float3 inNormal;
}

struct VSOutput {
  float4 pos : SV_Position;
  float3 color;
  float2 fragTexCoord;
  float3 normal;
  // Position monde : sert à échantillonner la shadow map (avec normal offset).
  float3 worldPos;
}

// set 1, binding 0 : la texture du matériau (un descriptor set par texture).
// Propre aux objets → reste hors de lib/.
[[vk::binding(0, 1)]]
Sampler2D texture;

[shader("vertex")]
VSOutput vertMain(VSInput input) {
  VSOutput output;
  float4 worldPos = mul(pc.model, float4(input.inPosition, 1.0));
  output.pos = mul(ubo.proj, mul(ubo.view, worldPos));
  output.color = input.inColor;
  output.fragTexCoord = input.inTexCoord;

  output.normal = mul((float3x3)pc.normalMatrix, input.inNormal);
  output.worldPos = worldPos.xyz;
  return output;
}

// Vertex shader « depth-only » de la passe d'ombre : on ne produit que la
// position projetée dans l'espace de la lumière. Aucun fragment shader associé.
[shader("vertex")]
float4 shadowVertMain(VSInput input) : SV_Position {
  float4 worldPos = mul(pc.model, float4(input.inPosition, 1.0));
  return mul(ubo.lightViewProj, worldPos);
}

[shader("fragment")]
float4 fragMain(VSOutput vertIn) : SV_Target {
  float3 baseColor = texture.Sample(vertIn.fragTexCoord).rgb;

  float3 N = normalize(vertIn.normal);
  float3 L = normalize(-ubo.lightDirection.xyz);

  // Loi de Lambert : éclairement proportionnel au cosinus de l'angle (N·L).
  float NdotL = max(dot(N, L), 0.0);

  // Facteur d'ombre : la lumière directe est atténuée là où un objet occulte.
  float shadow = computeShadow(vertIn.worldPos, N, NdotL);

  float3 lightCol = ubo.lightColor.rgb * ubo.lightColor.w;
  // Ambiant du ciel, multiplié par la couleur : les zones d'ombre gardent leur teinte.
  float3 color = baseColor * (hemisphereAmbient(N) + lightCol * NdotL * shadow);

  return float4(tonemap(color), 1.0);
}
