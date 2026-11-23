#version 450
// SPDX-License-Identifier: LicenseRef-SRSL-1.1
layout(set = 0, binding = 0, std430) readonly buffer Pixels { uint words[]; } pixels;
layout(push_constant) uniform Image {
    ivec2 origin;
    uvec2 size;
    vec4 unused_color;
    ivec2 source_origin;
    uvec2 source_size;
    uint stride_words;
    uint swap_red_blue;
} image;
layout(location = 0) out vec4 out_color;
void main() {
    ivec2 p = ivec2(gl_FragCoord.xy) - image.origin;
    if (p.x < 0 || p.y < 0 || p.x >= int(image.size.x) || p.y >= int(image.size.y)) discard;
    uint x = uint(image.source_origin.x) + uint(p.x) * image.source_size.x / image.size.x;
    uint y = uint(image.source_origin.y) + uint(p.y) * image.source_size.y / image.size.y;
    uint value = pixels.words[y * image.stride_words + x];
    vec4 color = vec4(float(value & 255u), float((value >> 8) & 255u),
                      float((value >> 16) & 255u), float(value >> 24)) / 255.0;
    out_color = image.swap_red_blue != 0u ? color.bgra : color;
}
