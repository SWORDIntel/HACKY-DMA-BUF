#version 450
// SPDX-License-Identifier: LicenseRef-SRSL-1.1
layout(set = 0, binding = 0, std430) readonly buffer Mask { uint words[]; } mask;
layout(push_constant) uniform Glyph {
    ivec2 origin;
    uvec2 size;
    vec4 color;
} glyph;
layout(location = 0) out vec4 out_color;
void main() {
    ivec2 pixel = ivec2(gl_FragCoord.xy) - glyph.origin;
    if (pixel.x < 0 || pixel.y < 0 || pixel.x >= int(glyph.size.x) || pixel.y >= int(glyph.size.y)) discard;
    uint index = uint(pixel.y) * glyph.size.x + uint(pixel.x);
    uint coverage = (mask.words[index >> 2] >> ((index & 3) * 8)) & 255;
    if (coverage == 0) discard;
    float alpha = glyph.color.a * (float(coverage) / 255.0);
    out_color = vec4(glyph.color.rgb * alpha, alpha);
}
